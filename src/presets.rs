//! Instruments that come with the crate. Each is a JSON file in the folder of
//! its kind in `presets/`: a patch a program could have sent, with a phrase to
//! try it on beside it.

use crate::issue::Rejected;
use crate::variant::Patch;
use serde_json::{json, Value};

/// One instrument.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    /// Its name in lower case, as `acid`.
    pub id: &'static str,
    /// Its folder in `presets/`, one of [`KINDS`].
    pub kind: &'static str,
    /// The file: `about`, `instrument`, `example`.
    pub json: &'static str,
}

macro_rules! presets {
    ($($kind:literal: [$($id:literal),* $(,)?]),* $(,)?) => {
        /// The kinds, in the order of [`PRESETS`].
        pub const KINDS: &[&str] = &[$($kind),*];

        /// Every instrument, by kind.
        pub const PRESETS: &[Preset] = &[$($(Preset {
            id: $id,
            kind: $kind,
            json: include_str!(concat!("../presets/", $kind, "/", $id, ".json")),
        }),*),*];
    };
}

presets! {
    "bass": [
        "acid",
        "filterless_acid",
        "pulse_bass",
        "singing_bass",
        "growling_bass",
        "tearing_bass",
        "churning_bass",
        "fm_bass",
        "booming_bass",
        "dry_sub",
        "rolling_bass",
        "upright_bass",
        "picked_bass",
        "grinding_bass",
        "prowling_bass",
        "heaving_bass",
        "smouldering_bass",
        "gnashing_bass",
        "babbling_bass",
        "fretless_bass",
        "muted_bass",
        "patchbay_bass",
        "acoustic_bass_guitar",
        "night_pulse",
        "three_saw_bass",
    ],
    "lead": [
        "lead",
        "peeling_lead",
        "vowel_lead",
        "screech",
        "whistle_lead",
        "chip_lead",
        "diving_saws",
        "slow_flute",
        "yowling_lead",
        "bowed_cello",
        "gulping_lead",
        "faded_lead",
        "hollow_lead",
        "muted_trumpet",
        "singing_guitar",
        "solo_violin",
        "brass_section",
        "lonely_lead",
        "modular_lead",
        "creamy_brass",
    ],
    "keys": [
        "electric_piano",
        "waking_keys",
        "hollow_keys",
        "rotor_organ",
        "melting_bell",
        "glass",
        "harpsichord",
        "vibraphone",
        "tubular_bell",
        "knocking_organ",
        "pulse_horns",
        "silver_pins",
        "swaying_keys",
        "grand_piano",
        "celesta",
        "chapel_organ",
        "cold_glass_bells",
        "combo_organ",
        "crotales",
        "glockenspiel",
        "harmonium",
        "music_box",
        "singing_bowl",
        "tape_flutes",
        "upright_piano",
        "worn_tape_keys",
    ],
    "plucked": [
        "kalimba",
        "string_pluck",
        "heavy_pluck",
        "reopening_pluck",
        "sequence",
        "steel_guitar",
        "muted_riff",
        "harp",
        "bleep",
        "amber_bar",
        "nylon_guitar",
        "sunny_bowls",
        "swarming_pluck",
        "tossed_pluck",
        "clean_guitar",
        "bouzouki",
        "winding_blip",
        "tunnel_pulse",
        "short_strings",
        "distorted_guitar",
        "guitar_harmonics",
        "guzheng",
        "jazz_guitar",
        "pizzicato_strings",
        "slow_opening_arp",
        "twelve_string_guitar",
    ],
    "chords": [
        "blooming_saws",
        "dub_stab",
        "sinking_chord",
        "unfolding_chord",
        "settling_metal",
        "dusk_chords",
        "rave_stab",
        "grainy_chord",
        "flint_stab",
        "clashing_stab",
    ],
    "pads": [
        "breathing_pad",
        "evolving_pad",
        "tidal_pad",
        "string_machine",
        "opening_choir",
        "rubbed_glass",
        "warm_brass_pad",
        "frozen_pad",
        "warehouse",
        "trembling_voices",
        "rising_skyline",
        "aurora",
        "city_fog_pad",
        "string_orchestra",
        "wavetable_choir",
        "silken_ensemble",
    ],
    "drums": [
        "deep_kick",
        "handclap_snare",
        "noise_snare",
        "hand_claps",
        "side_stick",
        "closed_hat",
        "open_hat",
        "ride_cymbal",
        "round_tom",
        "shaker",
        "cowbell",
        "skin_percussion",
        "talking_drum",
        "metal_percussion",
        "hard_kick",
        "rumble_kick",
        "finger_snap",
        "crash_cymbal",
        "tambourine",
        "clang",
        "gate_bongos",
    ],
    "textures": [
        "drifting_tones",
        "fold_drone",
        "grain_texture",
        "riser",
        "downlifter",
        "reverse_swell",
        "siren",
        "night_wind",
        "looming_drone",
        "didgeridoo",
    ],
}

/// The instrument of that name.
pub fn get(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// The instruments of a kind; none for a word that is not in [`KINDS`].
pub fn of_kind(kind: &str) -> impl Iterator<Item = &'static Preset> + '_ {
    PRESETS.iter().filter(move |p| p.kind == kind)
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

    /// Its name, its kind, what it is for, and its macros: a line for a list.
    pub fn line(&self) -> Value {
        let v = self.value();
        let macros: Vec<&Value> = v["instrument"]["macros"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| &m["name"])
            .collect();
        json!({"id": self.id, "kind": self.kind, "about": v["about"], "macros": macros})
    }
}
