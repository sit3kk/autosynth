use super::{Keys, MACROS, Rate, bank};
use crate::rate::Output;
use autosynth::Live;
use plugframe::{PluginError, Worker};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub struct Instrument {
    index: usize,
    pub live: Live,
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

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.output.render(&mut self.live, left, right);
    }
}

pub struct Loader {
    active: Box<Instrument>,
    old: Option<Box<Instrument>>,
    fade: usize,
    left: usize,
    latency: usize,
    dirty: bool,
    reset: bool,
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
        let wanted = Arc::new(AtomicUsize::new(index));
        let target = wanted.clone();
        let (mut send, ready) = RingBuffer::new(1);
        let (retired, mut recycle) = RingBuffer::new(1);
        // Keep one fresh instrument for a transport reset.
        let _ = send.push(Ok(make(index)?));
        let interval = Duration::from_millis(2);
        let worker = Worker::spawn("autosynth", interval, interval, move || {
            drop(recycle.pop());
            if !send.is_full() {
                let i = target.load(Ordering::Relaxed);
                let _ = send.push(make(i).map_err(|_| i));
            }
            false
        })?;
        Ok(Self {
            active,
            old: None,
            fade: (rate.host * 0.005).ceil() as usize,
            left: 0,
            latency: rate.latency(),
            wanted,
            ready,
            retired,
            dirty: false,
            reset: false,
            running: worker.running(),
            _worker: worker,
        })
    }

    pub fn reset(&mut self) {
        self.reset = self.dirty;
        self.left = 0;
    }

    pub fn get(
        &mut self,
        index: usize,
        knobs: [f64; MACROS],
        held: &Keys,
    ) -> Result<Option<&mut Instrument>, ()> {
        if !self.running.load(Ordering::Acquire) {
            return Err(());
        }
        self.wanted.store(index, Ordering::Relaxed);
        if self.left == 0
            && !self.retired.is_full()
            && let Some(old) = self.old.take()
        {
            let _ = self.retired.push(old);
        }
        // Only this thread pushes. Reserve room before taking ownership.
        if (self.reset || self.active.index != index)
            && self.old.is_none()
            && !self.retired.is_full()
            && let Ok(next) = self.ready.pop()
        {
            match next {
                Ok(next) if next.index == index => {
                    let mut old = std::mem::replace(&mut self.active, next);
                    if !self.reset && self.dirty {
                        old.live.all_notes_off();
                        self.old = Some(old);
                        self.left = self.latency + self.fade;
                    } else {
                        let _ = self.retired.push(old);
                    }
                    self.reset = false;
                    self.dirty = false;
                }
                Ok(stale) => {
                    let _ = self.retired.push(stale);
                }
                Err(failed) if failed == index => return Err(()),
                Err(_) => {}
            }
        }
        if self.reset {
            return Ok(None);
        }
        if self.active.index == index {
            self.active.set(knobs);
        }
        if !self.dirty {
            held.replay(&mut self.active.live);
        }
        self.dirty = true;
        Ok(Some(&mut self.active))
    }

    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(old) = &mut self.old else { return };
        let (mut a, mut b) = ([0.0; 128], [0.0; 128]);
        for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
            if self.left == 0 {
                break;
            }
            let n = self.left.min(l.len());
            old.render(&mut a[..n], &mut b[..n]);
            for i in 0..n {
                let w = self.left.min(self.fade) as f32 / self.fade as f32;
                l[i] += w * (a[i] - l[i]);
                r[i] += w * (b[i] - r[i]);
                self.left -= 1;
            }
        }
    }
}

#[cfg(test)]
impl Loader {
    pub fn settled(&self, index: usize) -> bool {
        self.active.index == index && self.left == 0 && !self.reset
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
