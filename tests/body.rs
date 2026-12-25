//! The body of an instrument, by its impulse response and its spectrum.
mod common;
use autosynth::dsp::{fft, random_at};
use autosynth::registry::{Io, Module, ModuleDef, ParamDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::{at_hz, cents, pitch, rms_db};
use serde_json::{json, Value};
use std::f64::consts::TAU;

/// One impulse, white noise or a sine for `seconds`, then exact silence; at
/// the right alone if `right`.
fn source() -> ModuleDef {
    struct Source {
        kind: usize,
        rate: f64,
        random: u64,
        right: bool,
    }
    impl Module for Source {
        fn run(&mut self, io: &mut Io) {
            let [hz, level, seconds] = [1, 2, 3].map(|p| io.params[p].at(0));
            for i in 0..io.n {
                let t = io.age + i as u64;
                let s = t as f64 / self.rate;
                let x = match self.kind {
                    0 => f64::from(u8::from(t == 0)),
                    1 => random_at(self.random, t as i64),
                    _ => (TAU * hz * s).sin(),
                };
                let x = if s < seconds { x * level } else { 0.0 };
                io.out.l[i] = if self.right { 0.0 } else { x };
                if self.right {
                    io.out.r[i] = x;
                }
            }
        }
    }
    ModuleDef {
        id: "source",
        scope: Scope::Voice,
        params: vec![
            ParamDef::choice("kind", &["impulse", "noise", "sine"], "impulse", ""),
            ParamDef::linear("hz", (0.0, 50_000.0), 110.0, "Hz", "").fixed(),
            ParamDef::linear("level", (0.0, 1e6), 1.0, "", "").fixed(),
            ParamDef::linear("seconds", (0.0, 100.0), 100.0, "s", "").fixed(),
            ParamDef::switch("right", false, ""),
        ],
        channels: |r| if r.switch("right") { 2 } else { 1 },
        make: |s| {
            Box::new(Source {
                kind: s.choice("kind"),
                rate: s.rate,
                random: s.song_random,
                right: s.switch("right"),
            })
        },
        ..ModuleDef::blank()
    }
}

/// The source for so many seconds through a body in the shared graph.
fn patch(source: Value, body: Value, seconds: u32) -> Value {
    json!({
        "instrument": {
            "voice_nodes": [{"id": "src", "type": "source", "params": source}],
            "voice_out": "src", "guard": "off", "oversample": 1, "tail": "cut",
            "shared_nodes": [{"id": "x", "type": "body", "inputs": {"in": "voices"}, "params": body}],
            "out": "x"
        },
        "performance": {"beats": 2 * seconds, "bpm": 120,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 2 * seconds, "note": "A3"}]}
    })
}

fn render(p: &Value, o: &Options) -> Rendered {
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    let p = Patch::from_json(p).unwrap();
    let plan = p.plan(&r).unwrap_or_else(|e| panic!("{e}"));
    plan.render(o).unwrap_or_else(|e| panic!("{e}"))
}

fn sound(p: &Value) -> Rendered {
    render(p, &Options::default())
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0, |a, x| a.max(f64::from(x.abs())))
}

/// The response of a body to an impulse, as real and imaginary parts at the
/// multiples of the first number.
fn response(body: Value, rate: u32) -> (f64, Vec<(f64, f64)>) {
    let o = Options {
        rate,
        ..Options::default()
    };
    spectrum(&render(&patch(json!({}), body, 3), &o).left, rate)
}

fn spectrum(x: &[f32], rate: u32) -> (f64, Vec<(f64, f64)>) {
    let n = 1usize << x.len().ilog2();
    let mut re: Vec<f64> = x[..n].iter().map(|x| f64::from(*x)).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    re.truncate(n / 2);
    (f64::from(rate) / n as f64, re.into_iter().zip(im).collect())
}

fn power((re, im): (f64, f64)) -> f64 {
    re * re + im * im
}

/// The level of pink noise between two frequencies, in dB.
fn pink((step, h): &(f64, Vec<(f64, f64)>), from: f64, to: f64) -> f64 {
    let bins = (from / step) as usize..(to / step) as usize;
    let (mut sum, mut of) = (0.0, 0.0);
    for k in bins {
        sum += power(h[k]) / k as f64;
        of += 1.0 / k as f64;
    }
    10.0 * (sum / of).log10()
}

/// The highest point of a response within 6 % of a frequency.
fn top((step, h): &(f64, Vec<(f64, f64)>), near: f64) -> f64 {
    let bins = (near * 0.94 / step) as usize..(near * 1.06 / step) as usize;
    let k = bins.max_by(|a, b| power(h[*a]).total_cmp(&power(h[*b])));
    k.unwrap() as f64 * step
}

/// Partials of a steel-string guitar against those of plucked strings without a
/// body, in dB with the median taken off: at 47 frequencies from 87 Hz to
/// 3.35 kHz, each the same step above the last.
///
/// Measured on 39 notes, E2 to G5: the levels of up to 30 partials in the
/// 186 ms that start 46 ms after the attack, against the same notes rendered,
/// as the median weighted over 0.07 octaves.
/// `guitar` was fitted to these numbers, so the test shows what the fit leaves.
const STEEL: [f64; 47] = [
    2.9, 8.7, 11.5, 8.9, 8.9, 8.9, 14.1, 14.1, 14.1, 11.0, 6.7, 10.9, 10.9, 4.2, 4.2, 4.5, 3.9,
    1.9, 1.2, 2.6, -2.6, -2.4, -0.4, -3.0, -3.0, -4.2, -3.7, -0.9, -0.6, -3.1, -2.5, 0.0, 0.0,
    -4.7, -4.8, -3.1, -3.9, -2.5, 0.4, -2.4, -5.2, -5.3, -3.5, -3.4, -1.0, 0.2, 2.8,
];

#[test]
fn the_guitar_follows_the_measured_one() {
    let (step, h) = response(json!({}), 48_000);
    let off: Vec<f64> = STEEL
        .iter()
        .enumerate()
        .map(|(i, want)| (75.0 * (8000.0f64 / 75.0).powf((i + 2) as f64 / 59.0), want))
        .filter(|(hz, _)| *hz > 90.0)
        .map(|(hz, want)| 10.0 * power(h[(hz / step).round() as usize]).log10() - want)
        .collect();
    let mean = off.iter().sum::<f64>() / off.len() as f64;
    let rms = (off.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / off.len() as f64).sqrt();
    println!("rms {rms:.2} dB over {}", off.len());
    assert!(rms < 0.7, "{rms:.2} dB");
}

/// The level at the centre of each mode, in dB, worked out apart from the
/// engine from the resonances as analog filters.
const LEVELS: [(&str, &[(f64, f64)]); 4] = [
    (
        "guitar",
        &[
            (106.0, 3.6),
            (156.0, 9.5),
            (212.0, 5.1),
            (280.0, -1.6),
            (303.0, -2.1),
            (386.0, -3.9),
            (419.0, -7.6),
            (472.0, -8.3),
            (478.0, -7.7),
            (542.0, -9.2),
            (623.0, -10.4),
            (679.0, -10.1),
            (777.0, -6.7),
            (883.0, -9.4),
            (1026.0, -6.3),
            (1090.0, -6.2),
            (1204.0, -11.0),
            (1320.0, -10.7),
            (1552.0, -10.0),
            (1790.0, -6.1),
            (2084.0, -11.4),
            (2295.0, -11.4),
            (2566.0, -9.8),
            (2780.0, -8.3),
            (3160.0, -5.5),
            (3431.0, -2.2),
            (4073.0, 0.9),
            (5165.0, 0.8),
            (6519.0, 0.8),
            (8448.0, 0.8),
        ],
    ),
    (
        "classical",
        &[
            (96.0, 11.9),
            (196.0, 12.8),
            (294.0, 7.0),
            (395.0, 3.1),
            (427.0, -13.4),
            (483.0, 2.0),
            (563.0, 2.0),
            (580.0, 3.4),
            (620.0, -12.0),
            (669.0, 1.4),
            (767.0, -20.3),
            (862.0, 0.9),
            (941.0, -14.1),
            (1099.0, -11.8),
            (1174.0, 1.2),
            (1341.0, 1.0),
            (1515.0, -18.1),
            (1684.0, 3.1),
            (1906.0, -23.7),
            (2156.0, 0.8),
            (2453.0, -0.7),
            (2609.0, -15.3),
            (3000.0, 0.2),
            (3368.0, 1.4),
            (3656.0, 1.1),
            (4002.0, 0.3),
            (4816.0, -5.8),
            (5122.0, -1.3),
        ],
    ),
    (
        "violin",
        &[
            (280.0, 9.2),
            (400.0, 3.5),
            (455.0, 8.8),
            (470.0, -4.1),
            (545.0, 10.8),
            (694.0, -17.1),
            (770.0, 0.9),
            (836.0, 0.9),
            (912.0, -14.6),
            (994.0, 0.8),
            (1127.0, -0.8),
            (1251.0, -12.1),
            (1352.0, 0.5),
            (1498.0, -7.1),
            (1772.0, 6.5),
            (1917.0, 4.3),
            (2064.0, 2.8),
            (2319.0, 8.7),
            (2667.0, 10.3),
            (2939.0, 8.3),
            (3245.0, 5.4),
            (3486.0, 3.5),
            (3889.0, -1.6),
            (4364.0, 1.2),
            (4636.0, -13.3),
            (5314.0, -6.7),
            (5775.0, -3.2),
            (6672.0, -2.7),
        ],
    ),
    (
        "drum_box",
        &[
            (77.0, 12.0),
            (87.0, 9.6),
            (142.0, 0.3),
            (244.0, 1.3),
            (251.0, 2.3),
            (309.0, -14.9),
            (357.0, -1.2),
            (403.0, -9.6),
            (418.0, -11.6),
            (522.0, 4.2),
            (570.0, 6.2),
            (572.0, 6.0),
            (587.0, 5.5),
            (598.0, 5.6),
            (674.0, 3.8),
            (696.0, 5.0),
            (765.0, 0.2),
            (837.0, 1.4),
            (848.0, 2.0),
            (911.0, -1.9),
            (976.0, -0.8),
            (1004.0, 0.4),
            (1043.0, -1.1),
            (1085.0, -4.2),
            (1120.0, -0.4),
            (1237.0, -7.4),
        ],
    ),
];

#[test]
fn every_mode_has_its_place_level_and_sign() {
    for (model, modes) in LEVELS {
        let (step, h) = response(json!({"model": model}), 96_000);
        let mut most = 0.0f64;
        for (hz, want) in modes {
            let at = hz / step;
            let k = at as usize;
            let t = at - k as f64;
            let off = 10.0 * (power(h[k]) * (1.0 - t) + power(h[k + 1]) * t).log10() - want;
            most = most.max(off.abs());
            assert!(off.abs() < 0.2, "{model} at {hz} Hz: {off:+.2} dB");
        }
        println!("{model}: within {most:.2} dB at its modes");
    }
}

const TOPS: [(&str, &[f64]); 4] = [
    ("guitar", &[106.0, 156.0, 212.0]),
    ("classical", &[96.0, 196.0, 294.0, 1684.0]),
    ("violin", &[280.0, 455.0, 545.0, 2667.0]),
    ("drum_box", &[77.0, 251.0, 598.0]),
];

#[test]
fn modes_are_in_tune_at_every_rate_and_move_with_the_size() {
    for (model, tops) in TOPS {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            for size in [0.5, 1.0, 2.0] {
                let r = response(json!({"model": model, "size": size, "resonance": 1}), rate);
                for hz in tops {
                    let off = top(&r, hz / size) * size / hz - 1.0;
                    println!("{model} {hz} at {rate}, size {size}: {:.2} %", 100.0 * off);
                    assert!(
                        off.abs() < 0.01,
                        "{model} {hz} at {rate}, size {size}: {off}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_level_holds_whatever_the_settings() {
    for model in ["guitar", "classical", "violin", "drum_box"] {
        for resonance in [0.0, 0.3, 0.5, 1.0] {
            for brightness in [0.0, 0.5, 0.8, 1.0] {
                for mix in [0.0, 0.25, 0.5, 1.0] {
                    let set = json!({"model": model, "resonance": resonance, "brightness": brightness, "mix": mix});
                    let level = pink(&response(set.clone(), 48_000), 60.0, 8000.0);
                    assert!(level.abs() < 0.5, "{set}: {level:.2} dB");
                }
            }
        }
    }
}

/// Stops after a tenth of a second.
fn burst() -> Value {
    json!({"kind": "noise", "seconds": 0.1})
}

#[test]
fn resonance_brightness_and_spread_do_what_they_say() {
    let balance = |brightness: f64| {
        let r = response(json!({"brightness": brightness}), 48_000);
        pink(&r, 3000.0, 8000.0) - pink(&r, 60.0, 300.0)
    };
    let [dark, flat, bright] = [0.0, 0.5, 1.0].map(balance);
    println!("highs over lows: {dark:.1} {flat:.1} {bright:.1} dB");
    assert!((12.0..18.0).contains(&(flat - dark)) && (12.0..18.0).contains(&(bright - flat)));

    let tail = |resonance: f64| {
        let x = sound(&patch(json!({}), json!({"resonance": resonance}), 1)).left;
        rms_db(&x[9600..14_400]) - rms_db(&x[..4800])
    };
    let [dull, middle, long] = [0.0, 0.5, 1.0].map(tail);
    println!("0.2 s after a knock: {dull:.0} {middle:.0} {long:.0} dB");
    assert!(middle > dull + 20.0 && long > middle + 20.0);

    let [flat, wide] =
        [0.0, 1.0].map(|spread| sound(&patch(burst(), json!({"spread": spread}), 1)));
    assert!(flat.report.mono && flat.left == flat.right);
    let (mut lr, mut ll, mut rr) = (0.0, 0.0, 0.0);
    for ((l, r), one) in wide.left.iter().zip(&wide.right).zip(&flat.left) {
        assert!(
            (0.5 * (l + r) - one).abs() < 1e-5,
            "the sum is the mono one"
        );
        lr += f64::from(l * r);
        ll += f64::from(l * l);
        rr += f64::from(r * r);
    }
    let alike = lr / (ll * rr).sqrt();
    println!("the sides are {alike:.2} alike");
    assert!(alike < 0.9);

    for model in ["guitar", "classical", "violin", "drum_box"] {
        let x = sound(&patch(json!({}), json!({"model": model, "spread": 1}), 3));
        let [l, r] = [&x.left, &x.right].map(|x| pink(&spectrum(x, 48_000), 60.0, 8000.0));
        println!("{model} leans {:.2} dB to the right", r - l);
        assert!((r - l).abs() < 1.0, "{model}: {:.2} dB", r - l);
    }
}

#[test]
fn each_side_of_a_stereo_input_has_its_own_box() {
    let right = json!({"kind": "noise", "seconds": 0.1, "right": true});
    let mono = sound(&patch(burst(), json!({"model": "violin"}), 1));
    let one = sound(&patch(right, json!({"model": "violin"}), 1));
    assert!(peak(&mono.left) > 0.1 && one.right == mono.left);
    assert!(one.left.iter().all(|x| *x == 0.0));
}

#[test]
fn a_mix_of_0_is_the_input() {
    let x = sound(&patch(
        burst(),
        json!({"mix": 0, "strings": 1, "spread": 1}),
        1,
    ));
    let mut p = patch(burst(), json!({}), 1);
    p["instrument"]["shared_nodes"] = json!([]);
    p["instrument"]["out"] = json!("voices");
    let dry = sound(&p);
    assert!(peak(&dry.left) > 0.5 && x.left == dry.left && x.right == dry.left);
}

#[test]
fn a_size_that_flies_stays_bounded() {
    for model in ["guitar", "classical", "violin", "drum_box"] {
        for rate in [22_050, 48_000] {
            let o = Options {
                rate,
                ..Options::default()
            };
            let run = |rate_hz: Option<f64>, size: f64| {
                let mut p = patch(
                    json!({"kind": "noise"}),
                    json!({"model": model, "resonance": 1, "size": size}),
                    2,
                );
                if let Some(hz) = rate_hz {
                    let i = &mut p["instrument"];
                    i["shared_nodes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"id": "fly", "type": "lfo", "params": {"rate_hz": hz}}));
                    i["modulation"] = json!([{"from": "fly", "to": "x.size", "amount": 1}]);
                }
                peak(&render(&p, &o).left)
            };
            let still = [0.5, 1.0, 2.0]
                .map(|s| run(None, s))
                .into_iter()
                .fold(0.0, f64::max);
            for hz in [1.0, 7.0, 40.0] {
                let fast = run(Some(hz), 1.0);
                println!("{model} at {rate}, {hz} Hz: {fast:.2} against {still:.2}");
                assert!(
                    fast < 1.5 * still,
                    "{model}, {hz} Hz: {fast} against {still}"
                );
            }
        }
    }
}

#[test]
fn open_strings_ring_in_tune_and_die() {
    for (tuning, notes) in [
        (
            "guitar",
            &[82.407, 110.0, 146.832, 195.998, 246.942, 329.628][..],
        ),
        ("open_d", &[73.416, 110.0, 146.832, 184.997, 220.0, 293.665]),
        ("violin", &[195.998, 293.665, 440.0, 659.255]),
    ] {
        for rate in [22_050, 48_000, 96_000] {
            let set = json!({"strings": 1, "tuning": tuning});
            let o = Options {
                rate,
                ..Options::default()
            };
            let x = render(&patch(burst(), set, 4), &o).left;
            let s = rate as usize;
            // A partial of a lower string would hide the others.
            let alone = |hz: f64| {
                notes.iter().all(|low| {
                    let k = (hz / low).round();
                    k < 2.0 || (hz / (k * low) - 1.0).abs() > 0.01
                })
            };
            for hz in notes.iter().filter(|hz| alone(**hz)) {
                let off = cents(pitch(&x[s..3 * s], rate, *hz), *hz);
                assert!(off.abs() < 2.0, "{tuning} {hz} at {rate}: {off:.2} cents");
                let level = |from: usize| at_hz(&x[from * s..(from + 1) * s], rate, *hz);
                let fall = level(1) - level(3);
                assert!(
                    (fall - 30.0).abs() < 3.0,
                    "{tuning} {hz} at {rate}: {fall:.1} dB"
                );
            }
        }
    }
    let ring = |strings: f64| {
        let x = sound(&patch(burst(), json!({"strings": strings}), 2)).left;
        rms_db(&x[48_000..72_000]) - rms_db(&x[..4800])
    };
    println!(
        "a second later: {:.0} dB, {:.0} without",
        ring(1.0),
        ring(0.0)
    );
    assert!((-55.0..-40.0).contains(&ring(1.0)) && ring(0.0) < -100.0);
}

#[test]
fn a_string_is_never_louder_than_what_drives_it() {
    // Its own pitch, for longer than it takes to swing up.
    let level = |strings: f64| {
        let tone = json!({"kind": "sine", "hz": 110});
        let x = sound(&patch(tone, json!({"strings": strings}), 12)).left;
        rms_db(&x[480_000..])
    };
    let up = level(1.0) - level(0.0);
    println!("{up:.2} dB");
    assert!((5.0..6.5).contains(&up), "{up:.2} dB");
}

#[test]
fn silence_comes_to_exactly_0() {
    for resonance in [0.5, 1.0] {
        let set = json!({"strings": 1, "resonance": resonance, "model": "classical", "size": 2});
        let x = sound(&patch(burst(), set, 40)).left;
        let last = x.iter().rposition(|x| *x != 0.0).unwrap();
        println!("silent after {:.1} s", last as f64 / 48_000.0);
        assert!(last < 36 * 48_000);
    }
}

#[test]
fn a_part_is_the_same_part_of_the_whole() {
    let p = patch(burst(), json!({"strings": 1, "resonance": 0.8}), 4);
    let whole = sound(&p).left;
    let o = Options {
        window: Some((3.0, 1.0)),
        ..Options::default()
    };
    let part = render(&p, &o).left;
    let off = part
        .iter()
        .zip(&whole[72_000..])
        .map(|(a, b)| (a - b).abs());
    let off = f64::from(off.fold(0.0, f32::max));
    assert!(off < 1e-5 * peak(&whole), "{off}");
}

#[test]
fn a_tuning_without_strings_gives_a_notice() {
    let mut p = patch(burst(), json!({"tuning": "violin"}), 1);
    let said = sound(&p).report.notices;
    assert!(
        said.iter()
            .any(|n| n.contains("params.tuning") && n.contains("`strings` is 0")),
        "{said:?}"
    );
    for (tuning, strings) in [("guitar", 0.0), ("violin", 0.5)] {
        p["instrument"]["shared_nodes"][0]["params"] =
            json!({"tuning": tuning, "strings": strings});
        let said = sound(&p).report.notices;
        assert!(!said.iter().any(|n| n.contains("tuning")), "{said:?}");
    }
}

#[test]
fn a_body_in_a_voice_is_the_one_behind_it() {
    let set = json!({"strings": 0.5, "resonance": 0.7});
    let shared = patch(burst(), set, 2);
    let mut own = shared.clone();
    let i = &mut own["instrument"];
    let mut x = i["shared_nodes"][0].clone();
    x["inputs"]["in"] = json!("src");
    i["voice_nodes"].as_array_mut().unwrap().push(x);
    i["voice_out"] = json!("x");
    i["shared_nodes"] = json!([]);
    i["out"] = json!("voices");
    let (a, b) = (sound(&own).left, sound(&shared).left);
    let off = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
    assert!(f64::from(off.fold(0.0, f32::max)) < 1e-6 * peak(&b));
}
