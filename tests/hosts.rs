//! What a server can set beside the one on stdio: limits, rates, a page.

use autosynth::mcp::{ask, Asked, Host, Limits, Output, Tools, View};
use autosynth::{Registry, Rejected, Rendered};
use serde_json::{json, Value};

/// Counts what it is given.
#[derive(Default)]
struct Kept(Vec<usize>);

impl Output for Kept {
    fn begin(&mut self, _: &str) -> Result<(), Rejected> {
        Ok(())
    }

    fn end(&mut self, sound: &Rendered) -> Result<Value, Rejected> {
        self.0.push(sound.left.len());
        Ok(json!({"kept": self.0.len()}))
    }
}

fn host() -> Host {
    Host {
        file: "a name",
        render: "gives a sound",
        rates: &[],
        limits: Limits::ENGINE,
        view: None,
    }
}

fn answer(host: &Host, method: &str, params: Value) -> Value {
    let m = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    match ask(m.to_string().as_bytes(), &mut true, host) {
        Asked::Answer(a) => a,
        _ => panic!("{method} is answered at once"),
    }
}

/// The estimated work, the result, and what came out.
fn call(host: &Host, name: &str, args: Value) -> (f64, Value, Vec<usize>) {
    let m = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args}});
    let Asked::Call(call) = ask(m.to_string().as_bytes(), &mut true, host) else {
        panic!("{name} is a call");
    };
    let mut kept = Kept::default();
    let mut tools = Tools {
        registry: Registry::standard(),
        host,
        output: &mut kept,
        samples: None,
    };
    let work = call.work(&mut tools);
    let a = call.run(&mut tools, &|| false).unwrap();
    (work, a["result"]["structuredContent"].clone(), kept.0)
}

fn render(host: &Host, more: Value) -> (f64, Value, Vec<usize>) {
    let mut args = json!({"preset": "dry_sub", "file": "a.wav"});
    args.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    call(host, "render_patch", args)
}

#[test]
fn a_render_goes_to_the_output_and_its_work_is_known() {
    let (work, told, kept) = render(&host(), json!({}));
    assert_eq!((told["kept"].as_u64(), kept.len()), (Some(1), 1));
    assert_eq!(told["report"]["cost"]["estimated_seconds"], json!(work));
    assert!(told["measures"].is_object());
    assert_eq!(call(&host(), "list_modules", json!({})).0, 0.0);
    assert!(call(&host(), "audit_patch", json!({"preset": "dry_sub"})).0 > 1.0);
}

#[test]
fn a_server_can_allow_less_than_the_engine() {
    let of = |limits| Host { limits, ..host() };
    let engine = Limits::ENGINE;
    for (limits, says) in [
        (
            Limits {
                work: 1e-6,
                ..engine
            },
            "too heavy",
        ),
        (
            Limits {
                memory_bytes: 1000,
                ..engine
            },
            "of this server",
        ),
        (
            Limits {
                seconds: 0.5,
                ..engine
            },
            "too long for this server",
        ),
    ] {
        let host = of(limits);
        let (work, told, kept) = render(&host, json!({}));
        assert_eq!(work, 0.0, "{says}");
        assert!(told.to_string().contains(says), "{told}");
        assert!(kept.is_empty());
        let (_, checked, _) = call(&host, "check_patch", json!({"preset": "dry_sub"}));
        assert_eq!(checked["ok"], false, "{says}");
    }
    let small = of(Limits {
        memory_bytes: 1000,
        ..engine
    });
    let (_, told, _) = call(&small, "audit_patch", json!({"preset": "dry_sub"}));
    assert!(told["issues"].is_array(), "{told}");
    let short = of(Limits {
        seconds: 0.5,
        ..engine
    });
    let part = json!({"part": {"from_beat": 0, "beats": 0.5}});
    assert_eq!(render(&short, part).2.len(), 1, "a part is short enough");
}

#[test]
fn the_audit_checks_each_probe_against_the_hosts_memory() {
    let args = json!({"patch": {
        "instrument": {"voice_nodes": [{"id":"o", "type":"osc"}], "voice_out":"o"},
        "performance": {"beats":1, "bpm":120,
            "notes":[{"bar":0, "beat":0, "length_beats":0.25, "note":"A4"}]}
    }});
    let (_, check, _) = call(&host(), "check_patch", args.clone());
    let mut small = host();
    small.limits.memory_bytes = check["cost"]["memory_bytes"].as_u64().unwrap();
    let (_, full, _) = call(&host(), "audit_patch", args.clone());
    let (_, limited, _) = call(&small, "audit_patch", args);
    assert!(!limited["skipped"].as_array().unwrap().is_empty());
    assert!(limited["probes"].as_u64().unwrap() < full["probes"].as_u64().unwrap());
}

#[test]
fn a_server_can_name_its_rates() {
    let host = Host {
        rates: &[44_100, 48_000],
        ..host()
    };
    let list = answer(&host, "tools/list", json!({}));
    let rate = &list["result"]["tools"][4]["inputSchema"]["properties"]["rate"];
    assert_eq!(rate["enum"], json!([44_100, 48_000]));
    let (_, told, _) = render(&host, json!({"rate": 96_000}));
    assert_eq!(told["issues"][0]["path"], "rate");
    assert_eq!(render(&host, json!({"rate": 44_100})).2.len(), 1);
}

#[test]
fn a_page_is_listed_and_read() {
    let host = Host {
        view: Some(View {
            uri: "ui://test/page",
            html: "<!doctype html>",
            origins: vec!["https://example.com".into()],
        }),
        ..host()
    };
    let list = answer(&host, "tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    for t in tools {
        let uri = &t["_meta"]["ui"]["resourceUri"];
        assert_eq!(uri == "ui://test/page", t["name"] == "render_patch");
    }
    let hello = answer(
        &host,
        "initialize",
        json!({"protocolVersion": "2025-11-25"}),
    );
    assert!(hello["result"]["capabilities"]["resources"].is_object());
    let all = answer(&host, "resources/list", json!({}));
    assert_eq!(all["result"]["resources"][0]["uri"], "ui://test/page");
    let page = answer(&host, "resources/read", json!({"uri": "ui://test/page"}));
    let page = &page["result"]["contents"][0];
    assert_eq!(page["text"], "<!doctype html>");
    assert_eq!(
        page["_meta"]["ui"]["csp"]["resourceDomains"][0],
        "https://example.com"
    );
    let none = answer(&host, "resources/read", json!({"uri": "ui://test/other"}));
    assert_eq!(none["error"]["code"], -32602);
    let without = Host { view: None, ..host };
    let none = answer(&without, "resources/list", json!({}));
    assert_eq!(none["error"]["code"], -32601);
}
