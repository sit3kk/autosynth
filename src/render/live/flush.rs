//! Keep long, quiet tails out of the processor's slow path.

#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "x86", target_feature = "sse")
))]
mod control {
    use std::arch::asm;

    pub const FLUSH: u32 = 1 << 15;

    pub fn read() -> u32 {
        let mut word = 0;
        // SAFETY: SSE is available and the destination holds one MXCSR.
        unsafe { asm!("stmxcsr [{}]", in(reg) &mut word, options(nostack, preserves_flags)) }
        word
    }

    pub fn write(word: u32) {
        // SAFETY: only the flush bit of the saved word may differ.
        // Changing the floating-point environment is an accepted risk.
        // The compiler may assume default handling of subnormal values.
        unsafe { asm!("ldmxcsr [{}]", in(reg) &word, options(nostack, preserves_flags)) }
    }
}

#[cfg(target_arch = "aarch64")]
mod control {
    use std::arch::asm;

    pub const FLUSH: u32 = 1 << 24;

    pub fn read() -> u32 {
        let word: u64;
        // SAFETY: FPCR is the current thread's floating-point control register.
        unsafe { asm!("mrs {}, fpcr", out(reg) word, options(nostack, preserves_flags)) }
        word as u32
    }

    pub fn write(word: u32) {
        // SAFETY: write back the saved FPCR with only FZ possibly changed.
        // Changing the floating-point environment is an accepted risk.
        // The compiler may assume default handling of subnormal values.
        unsafe { asm!("msr fpcr, {}", in(reg) u64::from(word), options(nostack, preserves_flags)) }
    }
}

#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "x86", target_feature = "sse"),
    target_arch = "aarch64"
)))]
mod control {
    pub const FLUSH: u32 = 0;
    pub fn read() -> u32 {
        0
    }
    pub fn write(_: u32) {}
}

pub(super) struct Restore(u32);

pub(super) fn enter() -> Restore {
    let saved = control::read();
    control::write(saved | control::FLUSH);
    Restore(saved)
}

impl Drop for Restore {
    fn drop(&mut self) {
        control::write(self.0);
    }
}

#[test]
fn restores_the_host_after_processing_and_events() {
    let patch = crate::presets::get("acid").unwrap().patch().unwrap();
    let mut live = super::Live::prepare(&crate::Registry::standard(), &patch, 48000).unwrap();
    let saved = Restore(control::read());
    for word in [saved.0 & !control::FLUSH, saved.0 | control::FLUSH] {
        control::write(word);
        {
            let _guard = enter();
            assert_eq!(control::read(), word | control::FLUSH);
        }
        live.note_on(60, 0.8);
        assert_eq!(control::read(), word);
        live.process(&mut [0.; 173], &mut [0.; 173]);
        assert_eq!(control::read(), word);
        live.note_off(60);
        assert_eq!(control::read(), word);
        live.all_notes_off();
        assert_eq!(control::read(), word);
    }
}

#[test]
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    all(target_arch = "x86", target_feature = "sse")
))]
fn process_flushes_inside_module_run() {
    use crate::registry::{Io, Module};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    struct Probe(Arc<AtomicBool>);
    impl Module for Probe {
        fn run(&mut self, _: &mut Io) {
            assert_ne!(control::read() & control::FLUSH, 0);
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let patch = crate::presets::get("acid").unwrap().patch().unwrap();
    let mut live = super::Live::prepare(&crate::Registry::standard(), &patch, 48000).unwrap();
    live.note_on(60, 0.8);
    let ran = Arc::new(AtomicBool::new(false));
    live.slots[0].voice.graph.nodes[0].module = Box::new(Probe(ran.clone()));
    let saved = Restore(control::read());
    control::write(saved.0 & !control::FLUSH);
    live.process(&mut [0.; 173], &mut [0.; 173]);
    assert!(ran.load(Ordering::Relaxed));
}
