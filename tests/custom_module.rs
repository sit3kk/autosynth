//! A module type from outside the crate: one definition gives the
//! description, the checks, the variants and the sound. Nothing in the crate
//! knows it.
mod common;
use autosynth::registry::{Buf, Ends, Io, Module, ModuleDef, ParamDef, PortDef, Scope, Setup};
use autosynth::variant::{Explore, Patch};
use autosynth::{Options, Registry};
use common::*;
use serde_json::{json, Value};
use std::sync::Mutex;

/// Holds every few samples: a crude sampler.
struct Crush {
    every: usize,
    held: f64,
    left: f64,
}

impl Module for Crush {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            self.left -= 1.0;
            if self.left <= 0.0 {
                self.held = io.ports[0].l[i];
                self.left += io.params[self.every].at(i);
            }
            io.out.l[i] = self.held;
        }
    }
}

fn crush() -> ModuleDef {
    ModuleDef {
        id: "crush",
        group: "colour",
        scope: Scope::Voice,
        summary: "holds samples",
        inputs: vec![PortDef::audio("in", "what is crushed").one_channel()],
        params: vec![ParamDef::log(
            "every",
            (1.0, 200.0),
            8.0,
            "samples",
            "how long each is held",
        )],
        ends: Ends::After(|_| 0.0),
        cost: |_| 3.0,
        make: |s: &Setup| {
            Box::new(Crush {
                every: s.param("every"),
                held: 0.0,
                left: 0.0,
            })
        },
        ..ModuleDef::blank()
    }
}

#[test]
fn a_new_module_is_described_checked_varied_and_heard() {
    let mut r = Registry::standard();
    r.register(crush()).unwrap();
    assert!(r.register(crush()).is_err(), "an id is taken once");
    assert!(r.catalog().to_string().contains("holds samples"));
    assert_eq!(
        r.get("crush").unwrap().describe()["params"][0]["max"],
        json!(200.0)
    );

    let mut v = tone(json!({"wave": "sine"}), a4());
    v["instrument"]["voice_nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "c", "type": "crush", "inputs": {"in": "vca"}}));
    v["instrument"]["voice_out"] = json!("c");
    v["instrument"]["modulation"] = json!([{"from": "env", "to": "c.every", "amount": 2}]);
    let p = Patch::from_json(&v).unwrap();
    let o = p.plan(&r).unwrap().render(&Options::default()).unwrap();
    assert!(rms_db(&o.left) > -40.0);
    let e = Explore {
        count: 2,
        vary: vec!["c.every".into()],
        amount: 1.0,
        seed: 0,
    };
    assert_eq!(p.explore(&r, &e, &[]).unwrap().len(), 2);

    v["instrument"]["voice_nodes"][3]["params"] = json!({"every": 500});
    let e = Patch::from_json(&v)
        .unwrap()
        .plan(&r)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.issues[0].path, "instrument.voice_nodes[3].params.every");
    // The standard set does not know it, and says what it has.
    let e = Patch::from_json(&v)
        .unwrap()
        .plan(&Registry::standard())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.issues[0].path, "instrument.voice_nodes[3].type");
    let _ = Buf::ZERO;
}

#[test]
fn audio_rate_is_for_a_number_that_moves_in_a_voice() {
    let with = |scope: Scope, p: ParamDef| {
        let d = ModuleDef {
            scope,
            params: vec![p.audio_rate()],
            ..crush()
        };
        Registry::standard().register(d)
    };
    let every = || crush().params[0].clone();
    for scope in [Scope::Voice, Scope::Both] {
        with(scope, every()).unwrap();
    }
    for (scope, p, why) in [
        (Scope::Shared, every(), "after the voices"),
        (Scope::Voice, every().fixed(), "does not always move"),
        (Scope::Voice, every().per_note(), "does not always move"),
    ] {
        let e = with(scope, p).unwrap_err();
        assert!(e.contains("every") && e.contains(why), "{e}");
    }
}

/// Blocks run, those in which the velocity and the key varied, and those that
/// had a wrong value.
static SEEN: Mutex<[usize; 4]> = Mutex::new([0; 4]);

struct Watch([usize; 2]);

impl Module for Watch {
    fn run(&mut self, io: &mut Io) {
        let end = io.n - 1;
        let key = (io.note.hz[end] / 261.625_565_300_598_6).log2();
        let mut seen = SEEN.lock().unwrap();
        seen[0] += 1;
        for (k, want) in [io.note.velocity, key].into_iter().enumerate() {
            let t = &io.params[self.0[k]];
            seen[1 + k] += usize::from(t.varies());
            let flat = (0..io.n).all(|i| t.at(i) == t.at(0));
            let wrong = (t.at(end) - want).abs() > 1e-9 || !t.varies() && !flat;
            seen[3] += usize::from(wrong);
        }
        io.out.l[..io.n].copy_from_slice(&io.ports[0].l[..io.n]);
    }
}

#[test]
fn a_route_from_the_note_varies_only_where_the_note_does() {
    let number = |id| ParamDef::linear(id, (-8.0, 8.0), 0.0, "", "what the note says");
    let mut r = Registry::standard();
    r.register(ModuleDef {
        id: "watch",
        params: vec![number("velocity"), number("key")],
        make: |s: &Setup| Box::new(Watch([s.param("velocity"), s.param("key")])),
        ..crush()
    })
    .unwrap();
    let seen = |voice: Value, notes: Value| {
        let mut v = tone(json!({"wave": "sine"}), notes);
        let i = &mut v["instrument"];
        i["voice"] = voice;
        let nodes = i["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "w", "type": "watch", "inputs": {"in": "vca"}}));
        i["voice_out"] = json!("w");
        i["modulation"] = json!([
            {"from": "note.velocity", "to": "w.velocity", "amount": 1},
            {"from": "note.key", "to": "w.key", "amount": 1}
        ]);
        *SEEN.lock().unwrap() = [0; 4];
        let p = Patch::from_json(&v).unwrap();
        p.plan(&r).unwrap().render(&Options::default()).unwrap();
        let [blocks, velocity, key, wrong] = *SEEN.lock().unwrap();
        assert!(blocks > 1000, "{blocks}");
        assert_eq!(wrong, 0, "of {blocks}");
        (blocks, velocity, key)
    };
    let two = |slide: bool| {
        json!([
            {"bar": 0, "beat": 0, "length_beats": 1.9, "note": "A3", "velocity": 0.4, "slide": slide},
            {"bar": 0, "beat": 1.5, "length_beats": 2, "note": "E4", "velocity": 0.9}
        ])
    };
    // Two blocks where a note starts, is tied to the next or ends.
    let (_, velocity, key) = seen(json!({"mode": "poly"}), two(false));
    assert!(velocity <= 8 && key <= 8, "{velocity} {key}");
    let (_, velocity, key) = seen(json!({"mode": "mono"}), two(true));
    assert!(
        (2..=10).contains(&velocity) && key <= 10,
        "{velocity} {key}"
    );
    // A glide moves the key as long as it lasts, a bend up to its last point.
    let glide = json!({"mode": "mono", "glide_ms": 200, "glide": "always"});
    let (_, velocity, key) = seen(glide, two(true));
    assert!(velocity <= 10 && key > 500, "{velocity} {key}");
    let mut bent = a4();
    bent[0]["bend"] = json!([{"beat": 0, "value": 0}, {"beat": 3, "value": 2}]);
    let (blocks, velocity, key) = seen(json!({"mode": "poly"}), bent);
    assert!(velocity <= 8 && key > blocks / 2, "{velocity} {key}");
}
