use super::{Keys, MACROS, Rate, bank};
use crate::rate::Output;
use autosynth::Live;
use plugframe::{Message, PluginError, ProcessMode, Worker};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

struct Instrument {
    index: usize,
    live: Live,
    knobs: Vec<(String, f64)>,
    output: Output,
}

impl Instrument {
    fn new(index: usize, rate: Rate, frames: usize) -> Result<Box<Self>, PluginError> {
        let patch = bank::preset(index).patch()?;
        let live = Live::prepare(&patch, rate.engine, frames)?;
        let output = rate
            .output(live.latency())
            .ok_or("preset exceeds the host latency")?;
        let knobs = patch
            .instrument
            .macros
            .into_iter()
            .map(|m| {
                let at = patch
                    .performance
                    .macros
                    .get(&m.name)
                    .copied()
                    .unwrap_or(m.default);
                (m.name, at)
            })
            .collect::<Vec<_>>();
        if knobs.len() > MACROS {
            return Err("too many macros for this plugin".into());
        }
        Ok(Box::new(Self {
            index,
            live,
            knobs,
            output,
        }))
    }

    fn set(&mut self, values: [f64; MACROS]) {
        for ((name, home), x) in self.knobs.iter().zip(values) {
            let scale = if x < 0.0 { *home } else { 1.0 - home };
            self.live.set_macro(name, home + scale * x);
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.output.render(&mut self.live, left, right);
    }
}

pub struct Loader {
    active: Box<Instrument>,
    old: Option<Box<Instrument>>,
    buffered: [Vec<f32>; 2],
    fade: usize,
    left: usize,
    latency: usize,
    started: bool,
    last: [f32; 2],
    carry: [f32; 2],
    remaining: usize,
    requested: usize,
    wanted: Arc<AtomicUsize>,
    ready: Consumer<Result<Box<Instrument>, usize>>,
    retired: Producer<Box<Instrument>>,
    running: Arc<AtomicBool>,
    _worker: Worker,
}

impl Loader {
    pub fn new(index: usize, rate: Rate, frames: usize) -> Result<Self, PluginError> {
        let make = move |i| Instrument::new(i, rate, frames);
        let active = make(index)?;
        // COUNT means there is no outstanding build request.
        let wanted = Arc::new(AtomicUsize::new(bank::COUNT));
        let target = wanted.clone();
        let (mut send, ready) = RingBuffer::new(1);
        let (retired, mut recycle) = RingBuffer::new(1);
        let interval = Duration::from_millis(2);
        let worker = Worker::spawn("autosynth", interval, interval, move || {
            drop(recycle.pop());
            if !send.is_full() {
                let i = target.swap(bank::COUNT, Ordering::Relaxed);
                if i == bank::COUNT {
                    return false;
                }
                let _ = send.push(make(i).map_err(|_| i));
            }
            false
        })?;
        Ok(Self {
            active,
            old: None,
            buffered: Default::default(),
            fade: (rate.host * 0.005).ceil() as usize,
            left: 0,
            latency: rate.latency(),
            wanted,
            ready,
            retired,
            started: false,
            last: [0.; 2],
            carry: [0.; 2],
            remaining: 0,
            requested: index,
            running: worker.running(),
            _worker: worker,
        })
    }

    pub fn reset(&mut self) {
        self.active.live.reset();
        self.active.output.reset();
        self.started = false;
        self.left = 0;
        self.last = [0.; 2];
        self.remaining = 0;
    }

    pub fn get(
        &mut self,
        index: usize,
        knobs: [f64; MACROS],
        held: &Keys,
        mode: ProcessMode,
    ) -> Result<(), ()> {
        if self.requested != index {
            self.requested = index;
            self.wanted.store(index, Ordering::Relaxed);
        }
        let offline = mode == ProcessMode::Offline;
        // An offline change can interrupt a fade. Render its remaining
        // contribution now, before we retire either instrument. Waiting
        // for the host to advance the fade would deadlock this block.
        let interrupted = offline && self.active.index != index && self.left > 0;
        if interrupted {
            self.active.live.all_notes_off();
            let n = self.latency + self.fade;
            let (mut l, mut r) = (vec![0.; n], vec![0.; n]);
            self.active.render(&mut l, &mut r);
            self.mix(&mut l, &mut r);
            self.buffered = [l, r];
        }
        loop {
            if !self.running.load(Ordering::Acquire) {
                return Err(());
            }
            if self.left == 0
                && !self.retired.is_full()
                && let Some(old) = self.old.take()
            {
                let _ = self.retired.push(old);
            }
            if self.active.index == index {
                self.active.set(knobs);
                return Ok(());
            }
            // Only this thread pushes. Reserve room before taking ownership.
            if self.left == 0
                && self.old.is_none()
                && !self.retired.is_full()
                && let Ok(next) = self.ready.pop()
            {
                match next {
                    Ok(mut next) if next.index == index => {
                        next.set(knobs);
                        held.replay(&mut next.live);
                        let mut old = std::mem::replace(&mut self.active, next);
                        if interrupted || self.started {
                            self.left = self.latency + self.fade;
                        }
                        if self.started && !interrupted {
                            old.live.all_notes_off();
                            self.old = Some(old);
                        } else {
                            let _ = self.retired.push(old);
                        }
                        self.started = held.any();
                        return Ok(());
                    }
                    Ok(stale) => {
                        let _ = self.retired.push(stale);
                    }
                    Err(failed) if failed == index => {
                        // Allow another request if the host retries the block.
                        self.requested = bank::COUNT;
                        return Err(());
                    }
                    Err(_) => {}
                }
            }
            if !offline {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn event(&mut self, held: &mut Keys, message: Message<'_>) {
        if matches!(
            message,
            Message::ControlChange {
                controller: 120,
                ..
            }
        ) {
            held.clear();
            // The last mixed frame includes any preset fade. Ramp it down
            // separately so even a simultaneous new note gets a clean start.
            if self.started || self.left > 0 {
                self.carry = self.last;
                self.reset();
                self.remaining = self.fade;
            }
        } else {
            held.event(message, &mut self.active.live);
            self.started |= held.any();
        }
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.started {
            self.active.render(left, right);
        } else {
            // Keep the converter phase at the first note too.
            left.fill(0.);
            right.fill(0.);
        }
        self.mix(left, right);
        for (l, r) in left.iter_mut().zip(right.iter_mut()).take(self.remaining) {
            let w = self.remaining as f32 / self.fade as f32;
            *l += w * self.carry[0];
            *r += w * self.carry[1];
            self.remaining -= 1;
        }
        if let (Some(&l), Some(&r)) = (left.last(), right.last()) {
            self.last = [l, r];
        }
    }

    fn mix(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.left == 0 {
            return;
        }
        let (mut a, mut b) = ([0.0; 128], [0.0; 128]);
        for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
            if self.left == 0 {
                break;
            }
            let n = self.left.min(l.len());
            if let Some(old) = &mut self.old {
                old.render(&mut a[..n], &mut b[..n]);
            } else {
                let start = self.buffered[0].len() - self.left;
                a[..n].copy_from_slice(&self.buffered[0][start..start + n]);
                b[..n].copy_from_slice(&self.buffered[1][start..start + n]);
            }
            for i in 0..n {
                if self.left > self.fade {
                    l[i] = a[i];
                    r[i] = b[i];
                } else {
                    let w = self.left as f32 / self.fade as f32;
                    l[i] += w * (a[i] - l[i]);
                    r[i] += w * (b[i] - r[i]);
                }
                self.left -= 1;
            }
        }
    }
}

#[cfg(test)]
impl Loader {
    pub fn settled(&self, index: usize) -> bool {
        self.active.index == index && self.left == 0
    }
}

#[test]
fn the_whole_bank_fits_and_renders() {
    use plugframe::audit::allocator_calls;
    let mut ids = std::collections::HashSet::new();
    for (index, id) in bank::IDS.iter().enumerate() {
        assert!(ids.insert(id));
        for hz in [22_050., 44_100., 48_000., 96_000., 192_000.] {
            let rate = Rate::new(hz);
            let mut s = Instrument::new(index, rate, 128)
                .unwrap_or_else(|e| panic!("{id} at {hz} Hz: {e}"));
            let (mut l, mut r) = ([0.; 128], [0.; 128]);
            let calls = allocator_calls(|| {
                s.live.note_on(48, 0.8);
                for i in 0..(rate.latency() / 128 + 6) {
                    if i == 2 {
                        s.set([1.; MACROS]);
                    }
                    if i == 4 {
                        s.live.note_off(48);
                    }
                    s.render(&mut l, &mut r);
                    assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{id}");
                }
            });
            assert_eq!(calls, 0, "{id}");
        }
    }
    assert_eq!(ids.len(), autosynth::presets::PRESETS.len());
}
