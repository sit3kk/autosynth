//! The room against its geometry, and the convolution under it.
mod common;
use autosynth::convolve::Convolver;
use autosynth::dsp::{fft, random_at};
use autosynth::registry::{Ends, Io, Module, ModuleDef, ParamDef, Scope, Setup, BLOCK};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};
use std::f64::consts::PI;

const SOUND: f64 = 343.0;

/// A click on the first frame, or noise.
struct Test {
    end: u64,
}

impl Module for Test {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            let t = io.age + i as u64;
            io.out.l[i] = match self.end {
                0 => f64::from(u8::from(t == 0)),
                end if t < end => 0.3 * random_at(3, t as i64),
                _ => 0.0,
            };
        }
    }
}

fn test_signal() -> ModuleDef {
    ModuleDef {
        id: "test",
        scope: Scope::Voice,
        params: vec![ParamDef::linear("noise_s", (0.0, 60.0), 0.0, "s", "").fixed()],
        ends: Ends::At(|_, held| held),
        make: |s: &Setup| {
            Box::new(Test {
                end: (s.number("noise_s") * s.rate) as u64,
            })
        },
        ..ModuleDef::blank()
    }
}

/// A click on both sides, the right one turned over and half as high.
struct Pair;

impl Module for Pair {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            let x = f64::from(u8::from(io.age + i as u64 == 0));
            (io.out.l[i], io.out.r[i]) = (x, -0.5 * x);
        }
    }
}

fn pair() -> ModuleDef {
    ModuleDef {
        id: "pair",
        scope: Scope::Voice,
        channels: |_| 2,
        ends: Ends::At(|_, held| held),
        make: |_| Box::new(Pair),
        ..ModuleDef::blank()
    }
}

/// `params` over a wet room, one beat a second.
fn patch(noise_s: f64, params: &Value, seconds: u32) -> Value {
    let mut all = json!({"mix": 1});
    for (k, v) in params.as_object().unwrap() {
        all[k] = v.clone();
    }
    json!({
        "instrument": {
            "voice_nodes": [{"id": "t", "type": "test", "params": {"noise_s": noise_s}}],
            "voice_out": "t",
            "shared_nodes": [{"id": "room", "type": "room", "inputs": {"in": "voices"}, "params": all}],
            "out": "room", "guard": "off", "oversample": 1
        },
        "performance": {"beats": seconds, "bpm": 60,
            "notes": [{"bar": 0, "beat": 0, "length_beats": f64::from(seconds) - 0.01, "note": "A4"}]}
    })
}

fn play(p: &Value, o: &Options) -> Rendered {
    let mut r = Registry::standard();
    r.register(test_signal()).unwrap();
    r.register(pair()).unwrap();
    let p = Patch::from_json(p).unwrap_or_else(|e| panic!("{e}"));
    p.plan(&r).unwrap().render(o).unwrap()
}

fn click(params: &Value, seconds: u32, rate: u32) -> [Vec<f64>; 2] {
    let o = Options {
        rate,
        ..Options::default()
    };
    let o = play(&patch(0.0, params, seconds), &o);
    [o.left, o.right].map(|x| x.iter().map(|x| f64::from(*x)).collect())
}

/// A room as the test sees it.
struct Room {
    size: [f64; 3],
    source: [f64; 3],
    ears: [[f64; 3]; 2],
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

impl Room {
    fn new(p: &Value) -> Room {
        let f = |k: &str| p[k].as_f64().unwrap();
        let size = ["width_m", "depth_m", "height_m"].map(f);
        let at = |x: f64, y: f64, z: f64| {
            let all = [x * size[0], y * size[1], z];
            [0, 1, 2].map(|k| all[k].max(0.1).min(size[k] - 0.1))
        };
        let apart = 0.5 * f("spacing_m") / size[0];
        Room {
            size,
            source: at(f("source_x"), f("source_y"), 1.5),
            ears: [-apart, apart].map(|x| at(f("listen_x") + x, f("listen_y"), 1.2)),
        }
    }

    /// Distances to an ear of the source and of its images in one wall.
    fn first(&self, ear: usize) -> Vec<f64> {
        let mut all = vec![distance(self.source, self.ears[ear])];
        for axis in 0..3 {
            for wall in [0.0, self.size[axis]] {
                let mut image = self.source;
                image[axis] = 2.0 * wall - image[axis];
                all.push(distance(image, self.ears[ear]));
            }
        }
        all
    }

    /// The same of every image nearer than `most`.
    fn all(&self, ear: usize, most: f64) -> Vec<f64> {
        self.images(ear, most).into_iter().map(|i| i.0).collect()
    }

    /// Every image nearer than `most`: its distance and its reflections.
    fn images(&self, ear: usize, most: f64) -> Vec<(f64, i32)> {
        let axis = |k: usize| {
            let turns = (most / self.size[k]) as i32 + 1;
            (-turns..=turns)
                .flat_map(|i| {
                    let room = 2.0 * f64::from(i) * self.size[k];
                    let [even, odd] = [room + self.source[k], room - self.source[k]];
                    [(even, (2 * i).abs()), (odd, (2 * i - 1).abs())]
                })
                .collect::<Vec<_>>()
        };
        let [xs, ys, zs] = [0, 1, 2].map(axis);
        let mut all = Vec::new();
        for x in &xs {
            for y in &ys {
                all.extend(zs.iter().map(|z| {
                    let at = [x.0, y.0, z.0];
                    (distance(at, self.ears[ear]), x.1 + y.1 + z.1)
                }));
            }
        }
        all.retain(|i| i.0 < most);
        all
    }

    /// Eyring's decay for what a reflection loses.
    fn decay(&self, absorb: f64) -> f64 {
        let [w, d, h] = self.size;
        let walls = 2.0 * (w * d + w * h + d * h);
        0.161 * w * d * h / (walls * -(1.0 - absorb).ln())
    }
}

/// A room of any shape, with everything anywhere in it.
fn any_room(k: u64) -> Value {
    let at = |i: i64| 0.5 + 0.5 * random_at(k, i);
    let between = |i: i64, a: f64, b: f64| a * (b / a).powf(at(i));
    let absorb = between(3, 0.02, 0.95);
    json!({
        "width_m": between(0, 1.2, 50.0), "depth_m": between(1, 1.2, 50.0), "height_m": between(2, 2.0, 20.0),
        "absorb_low": absorb, "absorb_mid": absorb, "absorb_high": absorb,
        "source_x": at(4), "source_y": at(5), "listen_x": at(6), "listen_y": at(7), "spacing_m": 3.0 * at(8)
    })
}

fn with(p: &Value, more: Value) -> Value {
    let mut p = p.clone();
    for (k, v) in more.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

/// The part of a sound between two frequencies, the edges a third of an
/// octave wide.
fn band(x: &[f64], (lo, hi): (f64, f64), rate: f64) -> Vec<f64> {
    let n = (2 * x.len()).next_power_of_two();
    let mut re = x.to_vec();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    for k in 0..n {
        let hz = k.min(n - k) as f64 * rate / n as f64;
        let edge = |octaves: f64| (1.5 * octaves + 0.5).clamp(0.0, 1.0);
        let g = edge((hz / lo).log2()).min(edge((hi / hz).log2()));
        let g = (0.5 * PI * g).sin().powi(2);
        re[k] *= g;
        im[k] *= g;
    }
    fft(&mut re, &mut im, true);
    re[..x.len()].iter().map(|x| x / n as f64).collect()
}

fn power(x: &[f64]) -> f64 {
    x.iter().map(|x| x * x).sum()
}

fn in_db(x: f64) -> f64 {
    10.0 * x.max(1e-30).log10()
}

/// Seconds to fall 60 dB, from the level of a dozen stretches.
fn fall(sides: &[Vec<f64>; 2], from: usize, to: usize, rate: f64) -> f64 {
    let n = (to - from) / 12;
    let level = |k: usize| {
        let part = from + k * n..from + (k + 1) * n;
        in_db(sides.iter().map(|x| power(&x[part.clone()])).sum())
    };
    let mean = (0..12).map(level).sum::<f64>() / 12.0;
    let slope: f64 = (0..12).map(|k| (k as f64 - 5.5) * (level(k) - mean)).sum();
    -60.0 / (slope / 143.0) * n as f64 / rate
}

#[test]
fn convolution_is_the_direct_sum() {
    for length in [1, 31, 33, 500, 5000, 40_000] {
        let h = [1, 2].map(|key| {
            let h = (0..length).map(|i| random_at(key, i as i64) / (length as f64).sqrt());
            h.collect::<Vec<f64>>()
        });
        let mut room = Convolver::new([&h[0], &h[1]]);
        // Clicks far apart and a stretch of noise, then silence.
        let heard = |i: usize| match i {
            0 | 777 | 9001 => 1.0,
            12_000..=12_999 => random_at(3, i as i64),
            _ => 0.0,
        };
        let n = (13_000usize + length).next_multiple_of(BLOCK) + BLOCK;
        let x: Vec<f64> = (0..n).map(heard).collect();
        let on: Vec<usize> = (0..n).filter(|i| x[*i] != 0.0).collect();
        let mut out = [vec![0.0; n], vec![0.0; n]];
        for at in (0..n).step_by(BLOCK) {
            let [l, r] = &mut out;
            room.run(
                &x[at..at + BLOCK],
                [&mut l[at..at + BLOCK], &mut r[at..at + BLOCK]],
            );
        }
        let mut off = 0.0f64;
        for (out, h) in out.iter().zip(&h) {
            for i in (0..n).step_by(7) {
                let near = on.iter().filter(|j| **j <= i && i - **j < length);
                let want: f64 = near.map(|j| x[*j] * h[i - j]).sum();
                off = off.max((out[i] - want).abs());
            }
            assert!(out[12_999 + length..].iter().all(|x| *x == 0.0), "{length}");
        }
        println!("{length}: {off:e}");
        assert!(off < 1e-6, "{length}: {off:e}");
    }
}

#[test]
fn first_reflections_come_when_and_as_loud_as_the_geometry_says() {
    let mut checked = 0;
    for (k, rate) in (0..90).zip([22_050, 48_000, 96_000].into_iter().cycle()) {
        let mut p = any_room(k);
        p["direct"] = json!(true);
        p["absorb_low"] = json!(0.05 + 0.01 * k as f64);
        p["absorb_mid"] = p["absorb_low"].clone();
        p["absorb_high"] = p["absorb_low"].clone();
        let gain = (1.0 - p["absorb_mid"].as_f64().unwrap()).sqrt();
        let room = Room::new(&p);
        let out = click(&p, 1, rate);
        let ways = [0, 1].map(|ear| (room.first(ear), room.all(ear, 105.0)));
        let near = ways[0].0[0].min(ways[1].0[0]);
        let at = |d: f64| (d - near) / SOUND * f64::from(rate);
        // Against the nearer ear's direct sound, which is the first sample.
        let nearer = usize::from(ways[1].0[0] < ways[0].0[0]);
        if ways[nearer].1.iter().filter(|d| at(**d) < 2.0).count() > 1 {
            continue;
        }
        for (ear, (first, all)) in ways.iter().enumerate() {
            for (i, d) in first.iter().enumerate() {
                let close = all.iter().filter(|o| (at(**o) - at(*d)).abs() < 4.0);
                if close.count() > 1 || at(*d) + 4.0 > f64::from(rate) || *d < 0.1 {
                    continue;
                }
                let place = at(*d).round() as usize;
                let from = place.saturating_sub(2);
                let peak = (from..place + 3)
                    .max_by(|a, b| out[ear][*a].abs().total_cmp(&out[ear][*b].abs()))
                    .unwrap();
                // What the reflections before it leave behind is not its own.
                let under = if peak == 0 { 0.0 } else { out[ear][peak - 1] };
                let got = (out[ear][peak] - under) / out[nearer][0];
                let want = near / d * if i == 0 { 1.0 } else { gain };
                let off = 2.0 * in_db((got / want).abs());
                assert!(
                    (peak as f64 - at(*d)).abs() <= 1.0 && got > 0.0 && off.abs() < 0.5,
                    "{rate} {p} ear {ear} way {i}: {peak} for {:.1}, {off:+.2} dB",
                    at(*d)
                );
                checked += 1;
            }
        }
    }
    println!("{checked} ways");
    assert!(checked > 300, "{checked}");
}

#[test]
fn a_wall_takes_from_each_band_what_it_is_told() {
    // Only the floor is near.
    let p = json!({"width_m": 50, "depth_m": 50, "height_m": 20, "source_x": 0.5, "source_y": 0.52,
        "listen_x": 0.5, "listen_y": 0.5, "spacing_m": 0, "direct": true});
    for bands in [[0.1, 0.5, 0.9], [0.9, 0.1, 0.5]] {
        let p = with(
            &p,
            json!({"absorb_low": bands[0], "absorb_mid": bands[1], "absorb_high": bands[2]}),
        );
        let [x, _] = click(&p, 1, 48_000);
        let room = Room {
            size: [50.0, 50.0, 20.0],
            source: [25.0, 26.0, 1.5],
            ears: [[25.0, 25.0, 1.2]; 2],
        };
        let ways = room.first(0);
        let at = |d: f64| ((d - ways[0]) / SOUND * 48_000.0).round() as usize;
        let mut echo = x[at(ways[5]) - 1..at(ways[6]) - 1].to_vec();
        echo.resize(1 << 14, 0.0);
        let mut im = vec![0.0; echo.len()];
        fft(&mut echo, &mut im, false);
        for (hz, absorb) in [(100.0, bands[0]), (1000.0, bands[1]), (12_000.0, bands[2])] {
            let k = (hz / 48_000.0 * im.len() as f64).round() as usize;
            let got = (echo[k].powi(2) + im[k].powi(2)) / (x[0] * ways[0] / ways[5]).powi(2);
            let off = in_db(got / (1.0 - absorb));
            println!("{hz} Hz, {absorb}: {off:+.2} dB");
            assert!(off.abs() < 0.5, "{hz} Hz, {absorb}: {off:+.2} dB");
        }
    }
}

#[test]
fn each_band_of_the_tail_decays_as_the_walls_say() {
    for (size, absorb) in [
        ([1.2, 1.5, 2.2], [0.03, 0.05, 0.08]),
        ([7.0, 9.0, 3.0], [0.15, 0.2, 0.35]),
        ([7.0, 9.0, 3.0], [0.05, 0.3, 0.05]),
        ([25.0, 45.0, 15.0], [0.1, 0.2, 0.4]),
        ([25.0, 45.0, 15.0], [0.6, 0.15, 0.5]),
        ([2.0, 30.0, 3.0], [0.05, 0.1, 0.2]),
    ] {
        for rate in [22_050, 48_000] {
            let p = json!({"width_m": size[0], "depth_m": size[1], "height_m": size[2],
                "absorb_low": absorb[0], "absorb_mid": absorb[1], "absorb_high": absorb[2],
                "source_x": 0.3, "source_y": 0.7, "listen_x": 0.5, "listen_y": 0.3, "spacing_m": 1});
            let room = Room::new(&p);
            let out = click(&p, 10, rate);
            let volume: f64 = size.iter().product();
            let far = room.first(0).into_iter().chain(room.first(1));
            let far = far.fold((75.0 * volume / PI).cbrt(), f64::max);
            let hz = f64::from(rate);
            let from = (1.5 * far / SOUND * hz) as usize;
            let bands = [(40.0, 110.0), (600.0, 1700.0), (8600.0, 10_800.0)];
            for (range, absorb) in bands.into_iter().zip(absorb) {
                let want = room.decay(absorb);
                let part = [&out[0], &out[1]].map(|x| band(x, range, hz));
                let to = from + (0.75 * want * hz) as usize;
                let off = 100.0 * (fall(&part, from, to, hz) / want - 1.0);
                println!("{size:?} at {rate}, {range:?}, {want:.2} s: {off:+.1} %");
                assert!(
                    off.abs() < 10.0,
                    "{size:?} at {rate}, {range:?}, {want:.2} s: {off:+.1} %"
                );
            }
        }
    }
}

#[test]
fn the_tail_repeats_nothing() {
    for size in [[1.2, 1.5, 2.2], [7.0, 9.0, 3.0], [1.5, 30.0, 2.5]] {
        let p = json!({"width_m": size[0], "depth_m": size[1], "height_m": size[2],
            "absorb_low": 0.03, "absorb_mid": 0.03, "absorb_high": 0.03});
        let room = Room {
            size,
            source: [0.0; 3],
            ears: [[0.0; 3]; 2],
        };
        let decay = room.decay(0.03);
        let from = (0.3 * decay * 48_000.0) as usize;
        let n = 1 << 14;
        for x in click(&p, 8, 48_000) {
            let mut re: Vec<f64> = (0..n)
                .map(|i| x[from + i] * 10f64.powf(3.0 * i as f64 / (decay * 48_000.0)))
                .collect();
            re.resize(2 * n, 0.0);
            let mut im = vec![0.0; 2 * n];
            fft(&mut re, &mut im, false);
            for (re, im) in re.iter_mut().zip(&mut im) {
                *re = *re * *re + *im * *im;
                *im = 0.0;
            }
            fft(&mut re, &mut im, true);
            // From 1 ms to 100 ms, the round trips between the walls among them.
            let most = (48..4800)
                .map(|k| (re[k] / re[0]).abs())
                .fold(0.0, f64::max);
            println!("{size:?}: {most:.3}");
            assert!(most < 0.06, "{size:?}: {most:.3}");
        }
    }
}

#[test]
fn two_receivers_hear_two_sounds_and_one_place_is_mono() {
    let loss = |p: &Value| {
        let [l, r] = click(p, 2, 48_000);
        let sum: Vec<f64> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect();
        in_db(0.5 * (power(&l) + power(&r)) / power(&sum))
    };
    let wide = loss(&json!({}));
    assert!((2.0..4.0).contains(&wide), "{wide:.2} dB");
    let one = loss(&json!({"spacing_m": 0}));
    assert!(one.abs() < 1e-6, "{one:.2} dB");
    // Low notes are alike at two near places.
    let [l, r] =
        click(&json!({"spacing_m": 0.3}), 2, 48_000).map(|x| band(&x, (50.0, 100.0), 48e3));
    let both: f64 = l.iter().zip(&r).map(|(l, r)| l * r).sum();
    let alike = both / (power(&l) * power(&r)).sqrt();
    assert!(alike > 0.8, "{alike:.2}");
}

#[test]
fn the_sides_of_the_tail_differ_as_two_places_do() {
    let p = json!({"spacing_m": 1, "absorb_low": 0.05, "absorb_mid": 0.05, "absorb_high": 0.05});
    let [l, r] = click(&p, 4, 48_000).map(|x| x[9600..72_000].to_vec());
    // The mean of sin(kd) / kd, where kd is 18 to 73, is near 0.
    let [l, r] = [l, r].map(|x| band(&x, (1000.0, 4000.0), 48e3));
    let both: f64 = l.iter().zip(&r).map(|(l, r)| l * r).sum();
    let alike = both / (power(&l) * power(&r)).sqrt();
    println!("{alike:+.3}");
    assert!(alike.abs() < 0.1, "{alike:+.3}");
}

#[test]
fn the_tail_goes_on_as_loud_as_the_images() {
    let absorb: f64 = 0.05;
    for size in [[7.0, 9.0, 3.0], [5.0, 6.0, 4.0], [20.0, 25.0, 12.0]] {
        let p = json!({"width_m": size[0], "depth_m": size[1], "height_m": size[2],
            "absorb_low": absorb, "absorb_mid": absorb, "absorb_high": absorb,
            "source_x": 0.3, "source_y": 0.7, "listen_x": 0.5, "listen_y": 0.35,
            "spacing_m": 0.5, "direct": true});
        let room = Room::new(&p);
        let ways = [0, 1].map(|ear| room.first(ear)[0]);
        let near = ways[0].min(ways[1]);
        let out = click(&p, 2, 48_000);
        // Past 1.5 times the distance of 100 images there is only the tail.
        let far = room.first(0).into_iter().chain(room.first(1));
        let volume: f64 = size.iter().product();
        let from = 1.5 * far.fold((75.0 * volume / PI).cbrt(), f64::max);
        let to = 1.5 * from;
        let at = |d: f64| ((d - near) / SOUND * 48_000.0).round() as usize;
        let (mut got, mut want) = (0.0, 0.0);
        for ear in 0..2 {
            // The direct sound gives the level of a click from 1 m.
            let one = out[ear][at(ways[ear])] * ways[ear];
            got += power(&out[ear][at(from)..at(to)]) / (one * one);
            want += room
                .images(ear, to)
                .iter()
                .filter(|(d, _)| *d >= from)
                .map(|(d, n)| (1.0 - absorb).powi(*n) / (d * d))
                .sum::<f64>();
        }
        let off = in_db(got / want);
        println!("{size:?}: {off:+.2} dB");
        assert!(off.abs() < 1.0, "{size:?}: {off:+.2} dB");
    }
}

#[test]
fn each_dry_side_stays_on_its_side() {
    let mut p = patch(0.0, &json!({"mix": 0}), 1);
    p["instrument"]["voice_nodes"] = json!([{"id": "t", "type": "pair"}]);
    let o = play(&p, &Options::default());
    assert!(o.left[0] != 0.0);
    for (l, r) in o.left.iter().zip(&o.right) {
        assert!((r + 0.5 * l).abs() < 1e-7, "{l} {r}");
    }
}

#[test]
fn rooms_that_hold_too_much_are_refused() {
    // The slowest decay of the largest room, on one after another.
    let try_rooms = |rooms: usize, rate: u32, over: u32| {
        let mut p = patch(0.0, &json!({}), 1);
        let nodes = (0..rooms).map(|k| {
            let from = if k == 0 {
                "voices".into()
            } else {
                format!("r{}", k - 1)
            };
            json!({"id": format!("r{k}"), "type": "room", "inputs": {"in": from}, "params": {
                "width_m": 50, "depth_m": 50, "height_m": 20,
                "absorb_low": 0.02, "absorb_mid": 0.02, "absorb_high": 0.02}})
        });
        p["instrument"]["shared_nodes"] = nodes.collect();
        p["instrument"]["out"] = json!(format!("r{}", rooms - 1));
        p["instrument"]["oversample"] = json!(over);
        let mut r = Registry::standard();
        r.register(test_signal()).unwrap();
        let o = Options {
            rate,
            ..Options::default()
        };
        let p = Patch::from_json(&p).unwrap();
        let cost = p.plan(&r).unwrap().cost(&o);
        cost.map_err(|e| e.to_string())
    };
    for (rooms, rate, over) in [(16, 192_000, 4), (16, 48_000, 4), (3, 192_000, 4)] {
        let e = try_rooms(rooms, rate, over).expect_err("too much");
        println!("{e}");
        assert!(e.contains("would hold") && e.contains("over 512 MB"), "{e}");
        assert!(e.contains("lower oversample"), "{e}");
    }
    for (rooms, rate, over) in [(2, 192_000, 4), (16, 48_000, 2)] {
        try_rooms(rooms, rate, over).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn noise_keeps_its_level_in_any_room() {
    for k in 0..24 {
        let [l, r] = click(&any_room(100 + k), 10, 48_000);
        let level = in_db(0.5 * (power(&l) + power(&r)));
        println!("{k}: {level:+.2} dB");
        assert!(level.abs() < 2.0, "{k}: {level:+.2} dB");
    }
}

#[test]
fn it_ends_in_silence_and_a_part_is_the_same_as_in_the_whole() {
    for rate in [22_050, 48_000, 96_000] {
        let o = Options {
            rate,
            ..Options::default()
        };
        let mut p = patch(0.2, &json!({"predelay_ms": 40}), 4);
        p["performance"]["loop"] = json!(false);
        let whole = play(&p, &o);
        let second = rate as usize;
        assert!(rms_db(&whole.left[second / 4..second / 2]) > -60.0);
        for x in [&whole.left, &whole.right] {
            assert!(x[2 * second..].iter().all(|x| *x == 0.0), "{rate}");
        }
        for round in [false, true] {
            p["performance"]["loop"] = json!(round);
            p["performance"]["notes"] =
                json!([{"bar": 0, "beat": 3.75, "length_beats": 0.24, "note": "A4"}]);
            let whole = play(&p, &o);
            // What comes round is in the first beat.
            let first = if round { 0 } else { 3 };
            let window = Some((f64::from(first), 1.0));
            let part = play(&p, &Options { window, ..o });
            let from = first as usize * second;
            assert!(rms_db(&part.left) > -70.0, "{rate}: silent");
            let pairs = part.left.iter().zip(&whole.left[from..]);
            let pairs = pairs.chain(part.right.iter().zip(&whole.right[from..]));
            let off = pairs.fold(0.0, |a: f32, (x, y)| a.max((x - y).abs()));
            println!("{rate}, loop {round}: {off:e}");
            assert!(off < 1e-6, "{rate}, loop {round}: {off:e}");
        }
    }
}

#[test]
fn the_pre_delay_and_the_level_are_what_they_say_and_move() {
    let [plain, _] = click(&json!({}), 1, 48_000);
    let [late, _] = click(&json!({"predelay_ms": 20, "level_db": -6}), 1, 48_000);
    let gain = 10f64.powf(-0.3);
    for i in 0..40_000 {
        assert!((late[i + 960] - gain * plain[i]).abs() < 1e-6, "{i}");
    }
    assert!(late[..960].iter().all(|x| x.abs() < 1e-12));

    // Held by an automation, it is the same room, a sample late at most.
    let mut p = patch(0.0, &json!({}), 1);
    p["performance"]["automation"] = json!([
        {"target": "room.predelay_ms", "points": [{"beat": 0, "value": 20}, {"beat": 1, "value": 20}]},
        {"target": "room.level_db", "points": [{"beat": 0, "value": -6}, {"beat": 1, "value": -6}]}
    ]);
    let moved = play(&p, &Options::default());
    for (i, x) in late.iter().enumerate().take(40_000) {
        assert!((f64::from(moved.left[i]) - x).abs() < 1e-6, "{i}");
    }
}

#[test]
fn a_small_room_does_not_pump() {
    let p = json!({"width_m": 1.2, "depth_m": 1.5, "height_m": 2.2,
        "absorb_low": 0.02, "absorb_mid": 0.02, "absorb_high": 0.02});
    let [x, _] = click(&p, 6, 48_000);
    // Power for each Hz, against the mids.
    let dense = |lo: f64, hi: f64| in_db(power(&band(&x, (lo, hi), 48e3)) / (hi - lo));
    let lows = dense(15.0, 30.0) - dense(500.0, 2000.0);
    println!("{lows:+.1} dB");
    assert!(lows < -6.0, "{lows:+.1} dB");
}

#[test]
fn a_long_decay_is_counted() {
    let cost = |absorb: f64, seconds: u32| {
        let absorb = json!({"absorb_low": absorb, "absorb_mid": absorb, "absorb_high": absorb});
        play(&patch(0.0, &absorb, seconds), &Options::default())
            .report
            .cost
    };
    let [short, long] = [0.9, 0.02].map(|a| [cost(a, 1), cost(a, 11)]);
    // To make it, and to run it.
    assert!(long[0].estimated_seconds > short[0].estimated_seconds + 0.05);
    let run = [short, long].map(|c| c[1].estimated_seconds - c[0].estimated_seconds);
    assert!(run[1] > 1.15 * run[0], "{run:?}");
    // The response and as much of the input, in 32-bit pairs.
    assert!(long[0].memory_bytes > short[0].memory_bytes + 32 * 4 * 48_000);
}
