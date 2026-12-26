//! The modules of this crate. A new one is a file here and a line in
//! [`all`]; nothing else changes.

use crate::registry::ModuleDef;

mod additive;
mod analogue;
mod body;
mod dynamics;
mod filters;
mod formant;
mod mixing;
mod motion;
mod oscillators;
mod phaser;
mod room;
mod sallen_key;
mod sampler;
mod shapers;
mod space;
mod struck;
mod tables;
mod warp;

/// Every standard module.
pub(crate) fn all() -> Vec<ModuleDef> {
    vec![
        oscillators::osc(),
        oscillators::wavetable(),
        additive::additive(),
        oscillators::noise(),
        oscillators::grains(),
        sampler::sampler(),
        struck::pluck(),
        struck::resonator(),
        motion::adsr(),
        motion::points(),
        motion::lfo(),
        mixing::amp(),
        mixing::to_mono(),
        mixing::width(),
        filters::filter(),
        filters::ladder(),
        analogue::svf(),
        sallen_key::sallen_key(),
        analogue::comb(),
        formant::formant(),
        filters::eq(),
        body::body(),
        shapers::drive(),
        shapers::ring(),
        dynamics::compressor(),
        dynamics::multiband(),
        dynamics::limiter(),
        dynamics::duck(),
        space::chorus(),
        phaser::phaser(),
        space::delay(),
        space::reverb(),
        room::room(),
    ]
}

/// As many channels as the first input has.
pub(crate) fn like_input(r: &crate::registry::Reach) -> usize {
    r.inputs.first().copied().unwrap_or(1).max(1)
}

/// One block of a stereo effect: dry and wet by `mix`, equal power.
#[inline]
pub(crate) fn blend(dry: f64, wet: f64, mix: f64) -> f64 {
    let (s, c) = (mix * std::f64::consts::FRAC_PI_2).sin_cos();
    dry * c + wet * s
}
