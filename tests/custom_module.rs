//! A module type from outside the crate: one definition gives the
//! description, the checks, the variants and the sound. Nothing in the crate
//! knows it.
mod common;
use autosynth::registry::{Buf, Ends, Io, Module, ModuleDef, ParamDef, PortDef, Scope, Setup};
use autosynth::variant::{Explore, Patch};
use autosynth::{Options, Registry};
use common::*;
use serde_json::json;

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
