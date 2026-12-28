use super::{Document, Keys, MACROS, Rate, bank};
use crate::rate::Output;
use autosynth::Live;
use plugframe::{Message, PluginError, ProcessMode, Worker};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub(super) struct Instrument {
    index: usize,
    live: Live,
    bpm: f64,
    knobs: Vec<(String, f64)>,
    output: Output,
}

impl Instrument {
    fn new(index: usize, rate: Rate) -> Result<Box<Self>, PluginError> {
        Self::from_patch(index, rate, bank::preset(index).patch()?)
    }

    pub(super) fn from_patch(
        index: usize,
        rate: Rate,
        mut patch: autosynth::variant::Patch,
    ) -> Result<Box<Self>, PluginError> {
        // A live host has no offline peak report for unguarded files.
        if index > bank::COUNT {
            patch.instrument.guard = autosynth::patch::Guard::Soft;
        }
        let live = Live::prepare(&autosynth::Registry::standard(), &patch, rate.engine)?;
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
            bpm: patch.performance.bpm,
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

#[derive(Default)]
struct Wheels {
    bend: f64,
    modulation: f64,
}

impl Wheels {
    fn apply(&self, instrument: &mut Instrument, mut knobs: [f64; MACROS]) {
        knobs[0] += (1.0 - knobs[0]) * self.modulation;
        instrument.set(knobs);
        instrument.live.set_pitch_bend(self.bend);
    }
}

pub struct Loader {
    pub document: Arc<Document>,
    tempo: Option<f64>,
    wheels: Wheels,
    offsets: [f64; MACROS],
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
    failed: bool,
    wanted: Arc<AtomicUsize>,
    ready: Consumer<Result<Box<Instrument>, usize>>,
    retired: Producer<Box<Instrument>>,
    running: Arc<AtomicBool>,
    worker: Worker,
}

impl Loader {
    pub fn with_document(
        index: usize,
        rate: Rate,
        document: Arc<Document>,
    ) -> Result<Self, PluginError> {
        let shared = document.clone();
        Self::with_builder(index, rate, document, move |i| {
            if i < bank::COUNT {
                Instrument::new(i, rate)
            } else {
                Instrument::from_patch(i, rate, shared.patch(i)?)
            }
        })
    }

    #[cfg(test)]
    pub fn new(index: usize, rate: Rate) -> Result<Self, PluginError> {
        Self::with_document(index, rate, Arc::default())
    }

    fn with_builder(
        index: usize,
        rate: Rate,
        document: Arc<Document>,
        make: impl Fn(usize) -> Result<Box<Instrument>, PluginError> + Send + 'static,
    ) -> Result<Self, PluginError> {
        let active = make(index)?;
        // COUNT means there is no outstanding build request.
        let wanted = Arc::new(AtomicUsize::new(bank::COUNT));
        let target = wanted.clone();
        let (mut send, ready) = RingBuffer::new(1);
        // An offline switch can retire both sides of an unfinished fade.
        let (retired, mut recycle) = RingBuffer::new(2);
        // A request, a freed result slot, retirement and shutdown wake the
        // worker. The limit is for a shutdown while the build waits for a table
        // that another instance fills: on macOS that wait parks the thread too
        // and can take the only wake, so an endless park would never join.
        let limit = Duration::from_millis(500);
        let worker = Worker::spawn("autosynth", limit, limit, move || {
            while let Ok(old) = recycle.pop() {
                drop(old);
            }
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
            document,
            tempo: None,
            wheels: Wheels::default(),
            offsets: [0.; MACROS],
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
            failed: false,
            running: worker.running(),
            worker,
        })
    }

    pub fn tempo(&mut self, bpm: Option<f64>) {
        if let Some(bpm) = bpm
            && Some(bpm) != self.tempo
            && self.active.live.set_tempo(bpm)
        {
            self.tempo = Some(bpm);
        }
    }

    pub fn reset(&mut self) {
        self.tempo = None;
        self.active.live.set_tempo(self.active.bpm);
        self.wheels = Wheels::default();
        self.clear_audio();
    }

    fn clear_audio(&mut self) {
        self.active.live.reset();
        self.wheels.apply(&mut self.active, self.offsets);
        self.active.output.reset();
        self.started = false;
        self.left = 0;
        self.last = [0.; 2];
        self.remaining = 0;
    }

    fn retire(&mut self, instrument: Box<Instrument>) {
        // Only this thread pushes. The caller has reserved a free slot.
        let _ = self.retired.push(instrument);
        self.worker.wake();
    }

    pub fn get(&mut self, index: usize, knobs: [f64; MACROS], held: &Keys, mode: ProcessMode) {
        if self.requested != index {
            self.requested = index;
            self.failed = false;
            if self.active.index != index {
                self.wanted.store(index, Ordering::Relaxed);
                self.worker.wake();
            }
        }
        let offline = mode == ProcessMode::Offline;
        loop {
            if self.left == 0
                && !self.retired.is_full()
                && let Some(old) = self.old.take()
            {
                self.retire(old);
            }
            if self.active.index == index {
                self.offsets = knobs;
                self.wheels.apply(&mut self.active, knobs);
                return;
            }
            // A failed change must not consume this block's MIDI or advance
            // either side of a fade. Retry a failed build on reselection.
            if self.failed || !self.running.load(Ordering::Acquire) {
                return;
            }
            if (offline || self.left == 0)
                && self.retired.slots() > usize::from(self.old.is_some())
                && let Ok(next) = self.ready.pop()
            {
                // A newer request may be waiting for the result slot.
                self.worker.wake();
                match next {
                    Ok(mut next) if next.index == index => {
                        self.offsets = knobs;
                        self.wheels.apply(&mut next, knobs);
                        if let Some(bpm) = self.tempo {
                            next.live.set_tempo(bpm);
                        }
                        held.replay(&mut next.live);
                        self.switch(next, held);
                        return;
                    }
                    Ok(stale) => self.retire(stale),
                    Err(failed) if failed == index => {
                        self.failed = true;
                        return;
                    }
                    Err(_) => {}
                }
            }
            if !offline {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn switch(&mut self, next: Box<Instrument>, held: &Keys) {
        let interrupted = self.left > 0;
        if interrupted {
            // Only now is it safe to finish the previous fade.
            // Waiting for another host block would deadlock.
            self.active.live.all_notes_off();
            let n = self.latency + self.fade;
            let (mut l, mut r) = (vec![0.; n], vec![0.; n]);
            self.active.render(&mut l, &mut r);
            self.mix(&mut l, &mut r);
            self.buffered = [l, r];
            if let Some(old) = self.old.take() {
                self.retire(old);
            }
        }
        let mut old = std::mem::replace(&mut self.active, next);
        if interrupted || self.started {
            self.left = self.latency + self.fade;
        }
        if self.started && !interrupted {
            old.live.all_notes_off();
            self.old = Some(old);
        } else {
            self.retire(old);
        }
        self.started = held.any();
    }

    pub fn event(&mut self, held: &mut Keys, message: Message<'_>) {
        match message {
            Message::PitchBend { value, .. } if (-1.0..=1.0).contains(&value) => {
                self.wheels.bend = value.into();
                self.active.live.set_pitch_bend(self.wheels.bend);
                return;
            }
            Message::ControlChange {
                controller: 1,
                value,
                ..
            } if (0.0..=1.0).contains(&value) => {
                self.wheels.modulation = value.into();
                self.wheels.apply(&mut self.active, self.offsets);
                return;
            }
            _ => {}
        }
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
                // All Sound Off stops the sound, but leaves controllers alone.
                self.clear_audio();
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
    pub fn failing(panic: bool) -> Self {
        let rate = Rate::new(48000.);
        Self::with_builder(0, rate, Arc::default(), move |i| {
            if i == 2 {
                assert!(!panic, "worker panic");
                return Err("build failed".into());
            }
            Instrument::new(i, rate)
        })
        .unwrap()
    }

    /// Building program 2 calls `wait` first.
    pub fn waiting(wait: impl Fn() + Send + 'static) -> Self {
        let rate = Rate::new(48000.);
        Self::with_builder(0, rate, Arc::default(), move |i| {
            if i == 2 {
                wait();
            }
            Instrument::new(i, rate)
        })
        .unwrap()
    }

    pub fn worker_responded(&self) -> bool {
        self.failed || !self.running.load(Ordering::Acquire) || !self.ready.is_empty()
    }

    pub fn settled(&self, index: usize) -> bool {
        self.active.index == index && self.left == 0
    }
}

#[test]
fn the_whole_bank_fits_and_renders() {
    use plugframe::audit::allocator_calls;
    let mut ids = std::collections::HashSet::new();
    for (index, (id, _)) in bank::PROGRAMS.iter().enumerate() {
        assert!(ids.insert(id));
        for hz in [22_050., 44_100., 48_000., 96_000., 192_000.] {
            let rate = Rate::new(hz);
            let mut s =
                Instrument::new(index, rate).unwrap_or_else(|e| panic!("{id} at {hz} Hz: {e}"));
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
