//! Instruments that come with the crate. Each is a JSON file of `presets/`:
//! a patch a program could have sent, with a phrase to try it on beside it.

use crate::issue::Rejected;
use crate::variant::Patch;
use serde_json::{json, Value};

/// One instrument.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    /// Its name in lower case, as `acid`.
    pub id: &'static str,
    /// The file: `about`, `instrument`, `example`.
    pub json: &'static str,
}

macro_rules! presets {
    ($($id:literal),* $(,)?) => {
        /// Every instrument.
        pub const PRESETS: &[Preset] = &[
            $(Preset { id: $id, json: include_str!(concat!("../presets/", $id, ".json")) }),*
        ];
    };
}

presets!(
    "dry_sub",
    "acid",
    "filterless_acid",
    "pulse_bass",
    "fm_bass",
    "singing_bass",
    "tearing_bass",
    "growling_bass",
    "churning_bass",
    "booming_bass",
    "dub_stab",
    "sinking_chord",
    "unfolding_chord",
    "blooming_saws",
    "string_pluck",
    "steel_guitar",
    "reopening_pluck",
    "heavy_pluck",
    "muted_riff",
    "sequence",
    "electric_piano",
    "waking_keys",
    "hollow_keys",
    "rotor_organ",
    "melting_bell",
    "settling_metal",
    "glass",
    "rubbed_glass",
    "kalimba",
    "evolving_pad",
    "breathing_pad",
    "tidal_pad",
    "string_machine",
    "opening_choir",
    "fold_drone",
    "grain_texture",
    "drifting_tones",
    "lead",
    "vowel_lead",
    "peeling_lead",
    "skin_percussion",
    "metal_percussion",
    "deep_kick",
    "handclap_snare",
    "closed_hat",
    "open_hat",
    "ride_cymbal",
    "shaker",
    "side_stick",
    "hand_claps",
    "noise_snare",
    "round_tom",
    "talking_drum",
    "cowbell",
    "riser",
);

/// The instrument of that name.
pub fn get(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl Preset {
    /// The file as a value.
    pub fn value(&self) -> Value {
        serde_json::from_str(self.json).expect("a preset is JSON")
    }

    /// The instrument with its example phrase.
    pub fn patch(&self) -> Result<Patch, Rejected> {
        let v = self.value();
        Patch::from_json(&json!({"instrument": v["instrument"], "performance": v["example"]}))
    }

    /// Its name, what it is for, and its macros: a line for a list.
    pub fn line(&self) -> Value {
        let v = self.value();
        let macros: Vec<&Value> = v["instrument"]["macros"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| &m["name"])
            .collect();
        json!({"id": self.id, "about": v["about"], "macros": macros})
    }
}
