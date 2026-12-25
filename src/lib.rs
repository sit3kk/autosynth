#![doc = include_str!("../README.md")]
#![warn(missing_docs)]
#![forbid(unsafe_code)]

pub mod audit;
mod compile;
pub mod convolve;
pub mod dsp;
mod issue;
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

pub use compile::Plan;
pub use issue::{Issue, Rejected};
pub use patch::{Instrument, Performance};
pub use registry::Registry;
pub use render::{Cost, Options, Rendered, Report, MOST_HELD, MOST_WORK};

/// The form of a patch in words, for a person or a program that writes one.
pub const FORMAT: &str = include_str!("../docs/format.md");
