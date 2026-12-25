//! The delay with a time for each side.
use autosynth::dsp::random_at;
use autosynth::registry::{Ends, Io, Module, ModuleDef, ParamDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use serde_json::{json, Value};

/// A click on the left, or noise on both sides.
struct Test {
    noise: bool,
}

impl Module for Test {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            let t = io.age + i as u64;
            (io.out.l[i], io.out.r[i]) = if self.noise {
                let x = |key| 0.05 * random_at(key, t as i64).signum();
                (x(1), x(2))
            } else {
                (f64::from(u8::from(t == 0)), 0.0)
            };
        }
    }
}

/// Both sides, at 60 beats a minute.
fn play(noise: bool, params: &Value, beats: u32, window: Option<(f64, f64)>) -> [Vec<f64>; 2] {
    let mut r = Registry::standard();
    r.register(ModuleDef {
        id: "test",
        scope: Scope::Voice,
        params: vec![ParamDef::switch("noise", false, "")],
        channels: |_| 2,
        ends: Ends::At(|_, held| held),
        make: |s| {
            Box::new(Test {
                noise: s.switch("noise"),
            })
        },
        ..ModuleDef::blank()
    })
    .unwrap();
    let mut all = json!({"mix": 1, "lowcut_hz": 10, "highcut_hz": 20000});
    for (k, v) in params.as_object().unwrap() {
        all[k] = v.clone();
    }
    let p = json!({
        "instrument": {
            "voice_nodes": [{"id": "t", "type": "test", "params": {"noise": noise}}],
            "voice_out": "t",
            "shared_nodes": [{"id": "e", "type": "delay", "inputs": {"in": "voices"}, "params": all}],
            "out": "e", "guard": "off", "oversample": 1
        },
        "performance": {"beats": beats, "bpm": 60,
            "notes": [{"bar": 0, "beat": 0, "length_beats": beats, "note": "A4"}]}
    });
    let p = Patch::from_json(&p).unwrap_or_else(|e| panic!("{e}"));
    let o = Options {
        window,
        ..Options::default()
    };
    let o = p.plan(&r).unwrap().render(&o).unwrap();
    [o.left, o.right].map(|x| x.into_iter().map(f64::from).collect())
}

/// The frames on which echoes come.
fn echoes(x: &[f64]) -> Vec<usize> {
    let mut all = Vec::new();
    for (i, x) in x.iter().enumerate() {
        // What follows within 100 frames is the ringing of the filters.
        let ringing = all.last().is_some_and(|last| i < last + 100);
        if !ringing && *x > 0.01 {
            all.push(i);
        }
    }
    all
}

#[test]
fn each_side_has_its_time() {
    // The right in ms, in beats, and as the left.
    for (right, late) in [
        (json!({"right_ms": 150}), 7200),
        (json!({"right_beats": 0.25, "right_ms": 150}), 12_000),
        (json!({}), 4800),
    ] {
        // All of it changes sides, so that the right is heard.
        let mut p = json!({"time_beats": 0.1, "feedback": 0.5, "cross": 1});
        p.as_object_mut()
            .unwrap()
            .extend(right.as_object().unwrap().clone());
        let [l, r] = play(false, &p, 1, None).map(|x| echoes(&x));
        let lap = 4800 + late;
        assert_eq!(l[..2], [4800, 4800 + lap], "{p}");
        assert_eq!(r[..2], [lap, 2 * lap], "{p}");
        // From side to side with the same two times.
        p["cross"] = json!(0);
        p["ping_pong"] = json!(true);
        let [l, r] = play(false, &p, 1, None).map(|x| echoes(&x));
        assert_eq!(l[..2], [4800, 4800 + lap], "{p}");
        assert_eq!(r[..2], [lap, 2 * lap], "{p}");
    }
}

#[test]
fn cross_is_the_part_that_changes_sides() {
    for cross in [0.0, 0.2, 0.5, 0.9, 1.0] {
        let p = json!({"time_beats": 0.1, "right_beats": 0.17, "feedback": 0.8, "cross": cross});
        let [l, r] = play(false, &p, 1, None);
        // Two passes of the filters each.
        let (stays, goes) = (l[9600], r[12_960]);
        let all = stays + goes;
        assert!(all > 0.3, "{cross}: {all}");
        assert!((goes / all - cross).abs() < 1e-5, "{cross}: {}", goes / all);
    }
}

#[test]
fn it_never_builds_up() {
    // The highest feedback, over noise that goes on.
    for ping_pong in [false, true] {
        for cross in [0.0, 0.3, 0.5, 1.0] {
            let p = json!({"time_ms": 7, "time_beats": 0, "right_ms": 11, "feedback": 0.95,
                "cross": cross, "ping_pong": ping_pong});
            let [l, r] = play(true, &p, 12, None);
            let top = |x: &[f64]| x.iter().fold(0.0, |a: f64, x| a.max(x.abs()));
            let [early, late] = [48_000..240_000, 384_000..576_000]
                .map(|s: std::ops::Range<usize>| top(&l[s.clone()]).max(top(&r[s])));
            println!("{ping_pong} {cross}: {early:.3} {late:.3}");
            assert!(late < 1.3 * early && late < 1.0, "{early} {late}");
        }
    }
}

#[test]
fn a_part_is_the_same_as_in_the_whole() {
    for (ping_pong, left, right) in [(false, 0.05, 0.4), (false, 0.4, 0.05), (true, 0.05, 0.3)] {
        let p = json!({"time_beats": left, "right_beats": right, "feedback": 0.7,
            "cross": 0.5, "ping_pong": ping_pong});
        let whole = play(true, &p, 16, None);
        let part = play(true, &p, 16, Some((14.0, 1.0)));
        for (whole, part) in whole.iter().zip(&part) {
            let off = part.iter().zip(&whole[14 * 48_000..]);
            let off = off.fold(0.0, |a: f64, (x, y)| a.max((x - y).abs()));
            println!("{ping_pong} {left} {right}: {off:.1e}");
            assert!(off < 1e-4, "{off}");
        }
    }
}

#[test]
fn what_the_lines_hold_is_counted() {
    let cost = |delays: usize, params: Value, rate: u32| {
        let nodes = (0..delays).map(|k| {
            let from = match k {
                0 => "voices".into(),
                _ => format!("e{}", k - 1),
            };
            json!({"id": format!("e{k}"), "type": "delay", "inputs": {"in": from}, "params": params})
        });
        let p = json!({
            "instrument": {
                "voice_nodes": [{"id": "t", "type": "noise"}],
                "voice_out": "t",
                "shared_nodes": nodes.collect::<Vec<_>>(),
                "out": format!("e{}", delays - 1), "oversample": 4
            },
            "performance": {"beats": 1, "bpm": 60,
                "notes": [{"bar": 0, "beat": 0, "length_beats": 1, "note": "A4"}]}
        });
        let o = Options {
            rate,
            ..Options::default()
        };
        let r = Registry::standard();
        let p = Patch::from_json(&p).unwrap();
        let cost = p.plan(&r).unwrap().cost(&o);
        cost.map(|c| c.memory_bytes).map_err(|e| e.to_string())
    };
    let long = json!({"time_beats": 0, "time_ms": 4000});
    let held = |n| cost(n, long.clone(), 48_000).unwrap();
    // 4 s of 64-bit samples at 192 kHz for each side.
    assert!(held(2) >= held(1) + 2 * 8 * 4 * 192_000);
    // The right may have a time of its own.
    let one = |right: f64| {
        cost(
            1,
            json!({"time_beats": 0, "time_ms": 100, "right_ms": right}),
            48_000,
        )
        .unwrap()
    };
    assert!(one(4000.0) > one(0.0) + 8 * 3 * 192_000);
    cost(16, long.clone(), 48_000).unwrap();
    let e = cost(16, long, 192_000).unwrap_err();
    assert!(
        e.contains("would hold") && e.contains("a long delay"),
        "{e}"
    );
}
