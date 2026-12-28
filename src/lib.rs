//! Modular synthesizer for offline rendering and live input.
//! An instrument is a JSON graph of modules: a
//! [`Patch`](variant::Patch) is checked against a [`Registry`] into a [`Plan`],
//! which renders to samples. A wrong patch is [`Rejected`] with the path of the
//! field.
//!
//! ```
//! use autosynth::{presets, wav, Options, Registry};
//!
//! let patch = presets::get("dry_sub").unwrap().patch()?;
//! let sound = patch.plan(&Registry::standard())?.render(&Options::default())?;
//! let file: Vec<u8> = wav::to_bytes(sound.rate, &sound.left, &sound.right);
//! # Ok::<(), autosynth::Rejected>(())
//! ```
//!
//! [`FORMAT`] says how a patch is written, [`PRESETS`](presets::PRESETS) are
//! instruments to start from, [`audit`] finds what is likely wrong with a sound.

#![warn(missing_docs)]
#![deny(unsafe_code)]

pub mod audit;
mod bank;
mod compile;
// Open to the tests of this crate only; not part of its interface.
#[doc(hidden)]
pub mod convolve;
#[doc(hidden)]
pub mod dsp;
mod issue;
// Shared by the servers of this repository. Not part of the interface: it can
// change in any version.
#[doc(hidden)]
pub mod mcp;
pub mod measure;
mod modules;
mod overridden;
pub mod patch;
pub mod presets;
pub mod registry;
mod render;
pub mod sample;
mod schedule;
pub mod variant;
pub mod wav;

pub use bank::Bank;
pub use compile::Plan;
pub use issue::{Issue, Rejected};
pub use patch::{Instrument, Performance};
pub use registry::Registry;
pub use render::{Cost, Live, Options, Rendered, Report, MOST_HELD, MOST_WORK};

/// The form of a patch in words, for a person or a program that writes one.
pub const FORMAT: &str = include_str!("../docs/format.md");

/// Runs the example of the README as a test.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
