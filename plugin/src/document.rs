//! The host owns the JSON. Only the editor, state callbacks and builder
//! touch the bytes. The processor sees a single integer, like a bank index.
use super::{COUNT, MACROS, Rate, bank, loader::Instrument};
use autosynth::variant::Patch;
use plugframe::PluginError;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const LIMIT: usize = 1 << 20;

#[derive(Default)]
pub struct Document {
    version: AtomicUsize,
    data: Mutex<(usize, Vec<u8>)>,
}

impl Document {
    pub fn select(&self, factory: f64, source: f64) -> usize {
        if source == 1. {
            let v = self.version.load(Ordering::Acquire);
            if v > COUNT {
                return v;
            }
        }
        factory as usize
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.data.lock().unwrap().1.clone()
    }

    pub fn patch(&self, index: usize) -> Result<Patch, PluginError> {
        if index < COUNT {
            return Ok(bank::preset(index).patch()?);
        }
        let bytes = {
            let data = self.data.lock().unwrap();
            if index != self.version.load(Ordering::Acquire) {
                return Err("JSON replaced while loading".into());
            }
            data.1.clone()
        };
        Ok(Patch::from_document(&bytes)?)
    }

    pub fn check(&self, bytes: &[u8]) -> Result<(), PluginError> {
        if bytes.len() > LIMIT {
            return Err("JSON exceeds 1 MiB".into());
        }
        let p = Patch::from_document(bytes)?;
        if p.instrument.macros.len() > MACROS {
            return Err("AutoSynth supports up to six macros".into());
        }
        // An empty score is valid for live input. Check any supplied
        // phrase as well, even though the host will play its own notes.
        if !p.performance.notes.is_empty() || !p.performance.automation.is_empty() {
            p.plan(&autosynth::Registry::standard())?;
        }
        // Each limiter rounds its lookahead up to a whole block. The
        // bank has room for that rounding once, at every engine rate.
        if p.instrument
            .shared_nodes
            .iter()
            .filter(|n| n.kind == "limiter")
            .count()
            > 1
        {
            return Err("Only one limiter fits the plugin latency at all rates".into());
        }
        // State can arrive before activation. Check the largest buffers,
        // independently of an earlier activation's device.
        Instrument::from_patch(COUNT + 1, Rate::new(192000.), p)?;
        Ok(())
    }

    // Only after validation. Zero selects the factory bank and COUNT
    // remains reserved for the loader's empty request.
    pub fn replace(&self, bytes: &[u8]) {
        let mut data = self.data.lock().unwrap();
        if data.1 == bytes {
            return;
        }
        data.0 = data.0.wrapping_add(1).max(COUNT + 1);
        data.1 = bytes.to_vec();
        self.version
            .store(if bytes.is_empty() { 0 } else { data.0 }, Ordering::Release);
    }
}
