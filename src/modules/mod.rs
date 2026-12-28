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

/// Shorter lines and temporary buffers that matter at a host's lower ceiling.
/// The engine already counts delay, convolution, warp and custom banks.
pub(crate) fn buffers(n: &crate::compile::NodePlan, beat: f64, rate: f64, over: usize) -> u64 {
    use crate::dsp::Delay;
    let mut r = n.reach(beat);
    r.rate = rate;
    let bytes = match n.def.id {
        "chorus" => 2.0 * Delay::memory((0.06 * rate) as usize),
        "reverb" => space::reverb_buffers(&r),
        "room" => room::buffers(&r),
        "comb" => analogue::comb_buffers(&r),
        "pluck" => struck::pluck_buffers(&r),
        "body" => body::buffers(&r),
        "limiter" => dynamics::limiter_buffers(n.latency(beat, rate) as usize, over),
        _ => 0.0,
    };
    bytes as u64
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
