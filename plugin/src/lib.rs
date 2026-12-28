use bank::{COUNT, NAMES, PROGRAMS};
use plugframe::{
    Automation, Block, Buses, HostNotifier, Layout, Notice, Parameter, Parameters, Plugin,
    PluginError, Preset, Processor, Range, Setup, Smoothed, StateKind, Tail,
};
use std::sync::{Arc, OnceLock};

mod bank;
mod document;
#[cfg(target_os = "macos")]
mod editor;
mod keys;
mod loader;
mod rate;
use document::Document;
use keys::Keys;
use loader::Loader;
use rate::Rate;

const MACROS: usize = 6;
const SOURCE: usize = MACROS + 2;
const VALUES: [[(&str, f64); 1]; COUNT] = {
    let mut values = [[("preset", 0.0)]; COUNT];
    let mut i = 0;
    while i < COUNT {
        values[i][0].1 = i as f64;
        i += 1;
    }
    values
};

const fn knob(id: &'static str, name: &'static str) -> Parameter {
    Parameter::new(
        id,
        name,
        Range::Linear {
            min: -1.0,
            max: 1.0,
        },
        0.0,
    )
}

struct AutoSynth {
    document: Arc<Document>,
    notifier: OnceLock<HostNotifier>,
}

impl Plugin for AutoSynth {
    const NAME: &'static str = "AutoSynth";
    const VENDOR: &'static str = "sit3kk";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const BUSES: &'static [Buses] = &[Buses::instrument(Layout::Stereo)];
    const MIDI_INPUT: bool = true;
    const PARAMETERS: &'static [Parameter] = &[
        Parameter::new("preset", "Preset", Range::Choice(&NAMES), 0.0)
            .with_automation(Automation::NotAutomatable),
        knob("macro1", "Macro 1"),
        knob("macro2", "Macro 2"),
        knob("macro3", "Macro 3"),
        knob("macro4", "Macro 4"),
        knob("macro5", "Macro 5"),
        knob("macro6", "Macro 6"),
        Parameter::new("level", "Output", Range::Linear { min: 0.0, max: 1.0 }, 0.8)
            .excluded_from_presets(),
        Parameter::new("source", "Source", Range::Choice(&["Factory", "JSON"]), 0.0)
            .with_automation(Automation::NotAutomatable),
    ];
    const PRESETS: &'static [Preset] = &{
        let mut presets = [Preset::new("", "", &[]); COUNT];
        let mut i = 0;
        while i < COUNT {
            presets[i] = Preset::new(PROGRAMS[i].0, NAMES[i], &VALUES[i]);
            i += 1;
        }
        presets
    };
    type Processor = Synth;

    fn new() -> Self {
        Self {
            notifier: OnceLock::new(),
            document: Arc::default(),
        }
    }

    #[cfg(target_os = "macos")]
    fn editor(&self) -> Option<Box<dyn plugframe::Editor>> {
        Some(Box::new(editor::Panel {
            document: self.document.clone(),
            notifier: self.notifier.get().cloned().unwrap_or_default(),
        }))
    }

    fn set_host_notifier(&self, notifier: HostNotifier) {
        let _ = self.notifier.set(notifier);
    }

    fn parameter_name(&self, index: usize, parameters: &Parameters) -> Option<String> {
        if !(1..=MACROS).contains(&index) {
            return None;
        }
        let selected = self
            .document
            .select(parameters.plain(0usize), parameters.plain(SOURCE));
        let patch = self.document.patch(selected).ok()?;
        let name = patch
            .instrument
            .macros
            .get(index - 1)
            .map_or("Unused", |m| &m.name);
        Some(format!("{index} · {name}"))
    }

    fn processor(&self, setup: &Setup, parameters: &Parameters) -> Result<Synth, PluginError> {
        let preset = self
            .document
            .select(parameters.plain(0usize), parameters.plain(SOURCE));
        let rate = setup.sample_rate;
        if !(1000.0..=1_536_000.0).contains(&rate) {
            return Err("AutoSynth supports host rates from 1000 to 1536000 Hz".into());
        }
        let loader = Loader::with_document(preset, Rate::new(rate), self.document.clone())?;
        Ok(Synth {
            loader,
            notifier: self.notifier.get().cloned().unwrap_or_default(),
            selected: None,
            held: Keys::new(),
            level: Smoothed::new(parameters.plain(MACROS + 1) as f32, 0.005, rate),
        })
    }

    fn latency(&self, setup: &Setup, _: &Parameters) -> u32 {
        Rate::new(setup.sample_rate.clamp(1000.0, 1_536_000.0)).latency() as u32
    }

    fn save(&self, _: StateKind) -> Vec<u8> {
        self.document.bytes()
    }

    fn adopt_state(&self, bytes: &[u8], _: StateKind) -> Option<plugframe::state::Saved> {
        // The web editor writes a UTF-8 component chunk. The same
        // check_state as for host projects validates it before any edit.
        if bytes.len() > document::LIMIT || !bytes.trim_ascii_start().starts_with(b"{") {
            return None;
        }
        Some(plugframe::state::Saved::new(
            vec![("source".into(), 1.)],
            bytes.to_vec(),
        ))
    }

    fn check_state(&self, bytes: &[u8], _: StateKind) -> Result<(), PluginError> {
        if !bytes.is_empty() {
            self.document.check(bytes)?;
        }
        Ok(())
    }

    fn restore(&self, bytes: &[u8], _: StateKind) -> Result<(), PluginError> {
        self.document.replace(bytes);
        if let Some(host) = self.notifier.get() {
            host.notify(Notice::ParameterNames);
        }
        Ok(())
    }

    fn preset_state(&self, _: usize) -> Option<Vec<u8>> {
        Some(Vec::new())
    }

    fn tail(&self, _: &Setup, _: &Parameters) -> Tail {
        Tail::Infinite
    }
}

struct Synth {
    loader: Loader,
    notifier: HostNotifier,
    selected: Option<usize>,
    held: Keys,
    level: Smoothed,
}

impl Processor for Synth {
    fn process(&mut self, block: &mut Block<'_, '_>) {
        let index = self
            .loader
            .document
            .select(block.plain(0usize), block.plain(SOURCE));
        if self.selected != Some(index) {
            self.selected = Some(index);
            self.notifier.notify(Notice::ParameterNames);
        }
        let knobs = std::array::from_fn(|i| block.plain(i + 1));
        self.level.set_target(block.plain(MACROS + 1) as f32);
        self.loader.tempo(block.transport().tempo());
        self.loader.get(index, knobs, &self.held, block.mode());
        let events = block.events();
        let [left, right] = block.channels() else {
            block.fail();
            return;
        };
        let mut at = 0;
        for event in events {
            let end = event.offset.clamp(at, left.len());
            self.loader.render(&mut left[at..end], &mut right[at..end]);
            at = end;
            self.loader.event(&mut self.held, event.message);
        }
        self.loader.render(&mut left[at..], &mut right[at..]);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let level = self.level.advance();
            *l *= level;
            *r *= level;
        }
    }

    fn reset(&mut self) {
        self.held.clear();
        self.loader.reset();
    }
}

impl plugframe_vst3::Vst3Plugin for AutoSynth {
    const CLASS_ID: [u32; 4] = [0xc2b03002, 0x93604645, 0xb783195e, 0xe361e8a8];
    const SUBCATEGORIES: &'static str = "Instrument|Synth";
}

impl plugframe_clap::ClapPlugin for AutoSynth {
    const ID: &'static str = "io.github.sit3kk.autosynth";
    const DESCRIPTION: &'static str = "A modular synthesizer with factory instruments.";
    const FEATURES: &'static [&'static std::ffi::CStr] = &[c"synthesizer"];
}

plugframe_vst3::export!(AutoSynth);
plugframe_clap::export!(AutoSynth);

#[cfg(test)]
mod tests;
