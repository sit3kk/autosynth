//! The requests as the Worker passes them on.

use autosynth::{presets, Options, Registry};
use autosynth_remote::{ran, LIMITS};
use serde_json::{json, Value};

fn looked(request: &[u8]) -> Value {
    autosynth_remote::looked(request, true)
}

fn request(context: Value, message: &Value) -> Vec<u8> {
    let mut c =
        json!({"origin": "https://a.test", "folder": "https://a.test/s/0/", "expires": "later"});
    c.as_object_mut()
        .unwrap()
        .extend(context.as_object().unwrap().clone());
    format!("{c}\n{message}").into_bytes()
}

fn message(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
}

fn call(name: &str, args: Value) -> Vec<u8> {
    let params = json!({"name": name, "arguments": args});
    request(json!({}), &message("tools/call", params))
}

#[test]
fn a_render_gives_links_and_both_files() {
    let r = call(
        "render_patch",
        json!({"preset": "dry_sub", "file": "sub.wav.wav"}),
    );
    let l = looked(&r);
    assert_eq!((&l["id"], &l["tool"]), (&json!(7), &json!("render_patch")));
    assert!(l["work"].as_f64().unwrap() > 0.0);
    assert!(autosynth_remote::looked(&r, false)["work"].is_null());
    let (a, files) = ran(&r);
    let s = &a["result"]["structuredContent"];
    assert_eq!(s["mp3"], "https://a.test/s/0/sub.wav.mp3");
    assert_eq!(s["wav"], "https://a.test/s/0/sub.wav.wav");
    assert_eq!(s["expires"], "later");
    let x = presets::get("dry_sub").unwrap().patch().unwrap();
    let r = Registry::standard();
    let x = x.plan(&r).unwrap().render(&Options::default()).unwrap();
    assert!(files.wav == autosynth::wav::to_bytes(x.rate, &x.left, &x.right));

    // The MP3 has the length and the loudness of the sound.
    let mut d = rusty_mp3::Mp3Decoder::new();
    d.push(&files.mp3);
    d.flush();
    let mut pcm = Vec::new();
    while let Ok(f) = d.next_frame() {
        assert_eq!((f.sample_rate, f.channels), (48_000, 2));
        pcm.extend_from_slice(&f.samples);
    }
    let frames = pcm.len() / 2;
    assert!(frames.abs_diff(x.left.len()) < 3 * 1152, "{frames}");
    let rms = |x: &mut dyn Iterator<Item = f32>| {
        let (n, sum) = x.fold((0.0, 0.0), |(n, s), x| (n + 1.0, s + f64::from(x * x)));
        10.0 * (sum / n).log10()
    };
    let there = rms(&mut pcm.into_iter());
    let here = rms(&mut x.left.iter().chain(&x.right).copied());
    assert!((there - here).abs() < 0.5, "{there} {here}");
}

#[test]
fn every_rate_that_is_offered_has_an_mp3() {
    let l = looked(&request(json!({}), &message("tools/list", json!({}))));
    let rate = &l["answer"]["result"]["tools"][4]["inputSchema"]["properties"]["rate"];
    for rate in rate["enum"].as_array().unwrap() {
        let args = json!({"preset": "dry_sub", "file": "a.wav", "rate": rate});
        assert!(!ran(&call("render_patch", args)).1.mp3.is_empty(), "{rate}");
    }
}

#[test]
fn every_preset_can_be_rendered() {
    let r = Registry::standard();
    for p in presets::PRESETS {
        let cost = p.patch().unwrap().plan(&r).unwrap();
        let cost = LIMITS.allow(&cost, &Options::default()).unwrap();
        assert!(cost.estimated_seconds <= LIMITS.work, "{}", p.id);
        assert!(cost.memory_bytes <= LIMITS.memory_bytes, "{}", p.id);
        assert!(cost.frames as f64 / 48_000.0 <= LIMITS.seconds, "{}", p.id);
    }
}

#[test]
fn what_is_refused_takes_no_work_and_makes_no_file() {
    for args in [
        json!({"preset": "dry_sub", "file": "../a.wav"}),
        json!({"preset": "dry_sub", "file": "/etc/passwd"}),
        json!({"preset": "dry_sub", "file": "https://example.com/a.wav"}),
        json!({"preset": "dry_sub", "file": "a.wav", "rate": 96_000}),
        json!({"preset": "none", "file": "a.wav"}),
        json!({"preset": "dry_sub", "file": "a.wav", "set": {"bars": 40}}),
        json!({"patch": {}, "file": "a.wav"}),
    ] {
        let r = call("render_patch", args);
        let l = looked(&r);
        assert_eq!((&l["work"], &l["counts"]), (&json!(0.0), &json!(true)));
        let (a, files) = ran(&r);
        assert_eq!(a["result"]["isError"], true, "{a}");
        assert!(files.mp3.is_empty() && files.wav.is_empty());
    }
}

#[test]
fn a_sampler_finds_no_recording_here() {
    for sample in [
        "kick.wav",
        "../kick.wav",
        "/tmp/kick.wav",
        "https://example.com/kick.wav",
    ] {
        let patch = json!({"instrument": {"voice_nodes": [{"id": "s", "type": "sampler",
        "params": {"zones": [{"sample": sample}]}}], "voice_out": "s"},
        "performance": {"beats": 2, "bpm": 120, "notes": [
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "C4"}]}});
        let args = json!({"patch": patch, "file": "a.wav"});
        let (a, files) = ran(&call("render_patch", args));
        let i = &a["result"]["structuredContent"]["issues"][0];
        assert_eq!(
            i["path"], "instrument.voice_nodes[0].params.zones[0].sample",
            "{a}"
        );
        assert!(files.wav.is_empty());
    }
}

#[test]
fn the_worker_can_refuse_a_call() {
    let params =
        json!({"name": "render_patch", "arguments": {"preset": "dry_sub", "file": "a.wav"}});
    let m = message("tools/call", params);
    let (a, files) = ran(&request(json!({"refuse": "come back later"}), &m));
    let s = &a["result"]["structuredContent"]["issues"][0];
    assert_eq!(s["problem"], "come back later");
    assert!(files.wav.is_empty());
}

#[test]
fn messages_have_the_status_http_asks_for() {
    let status = |context: Value, m: &Value| looked(&request(context, m))["status"].clone();
    let none = json!({});
    assert_eq!(
        status(
            none.clone(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        ),
        202
    );
    assert_eq!(status(none.clone(), &json!("no request")), 400);
    assert_eq!(
        status(none.clone(), &message("prompts/list", json!({}))),
        404
    );
    let hello = message("initialize", json!({"protocolVersion": "2025-11-25"}));
    assert_eq!(status(none.clone(), &hello), 200);
    // No session, so no handshake to miss.
    assert_eq!(
        status(none.clone(), &message("tools/list", none.clone())),
        200
    );

    let meta = |v: &str| json!({"io.modelcontextprotocol/protocolVersion": v, "io.modelcontextprotocol/clientCapabilities": {}});
    let list = message("tools/list", json!({"_meta": meta("2026-07-28")}));
    let right = json!({"version": "2026-07-28", "method": "tools/list"});
    assert_eq!(status(right, &list), 200);
    let other = json!({"version": "2026-07-28", "method": "tools/call"});
    let l = looked(&request(other, &list));
    assert_eq!(
        (&l["status"], &l["answer"]["error"]["code"]),
        (&json!(400), &json!(-32020))
    );
    assert_eq!(status(none, &list), 400, "the headers are missing");
    let read = message(
        "resources/read",
        json!({"uri": "ui://autosynth/player.html", "_meta": meta("2026-07-28")}),
    );
    let c = json!({"version": "2026-07-28", "method": "resources/read", "name": "ui://autosynth/player.html"});
    let l = looked(&request(c, &read));
    let ui = &l["answer"]["result"]["contents"][0]["_meta"]["ui"];
    assert_eq!(ui["csp"]["resourceDomains"], json!(["https://a.test"]));
    // The name can come in Base64.
    let params = json!({"name": "list_modules", "_meta": meta("2026-07-28")});
    let list = message("tools/call", params);
    for (name, good) in [("bGlzdF9tb2R1bGVz", true), ("bGlzdF9tb2R1bGU=", false)] {
        let c = json!({"version": "2026-07-28", "method": "tools/call", "name": format!("=?base64?{name}?=")});
        assert_eq!(looked(&request(c, &list))["status"].is_null(), good);
    }
    // A header counts without its field in the body.
    let list = message("tools/list", json!({}));
    for (version, code) in [
        ("2025-06-18", None),
        ("2025-11-25", None),
        ("2026-07-28", Some(-32020)),
        ("1999-01-01", Some(-32022)),
    ] {
        let l = looked(&request(json!({"version": version}), &list));
        assert_eq!(l["answer"]["error"]["code"].as_i64(), code, "{version}");
        assert_eq!(l["status"], if code.is_some() { 400 } else { 200 });
    }
    let old = message("tools/list", json!({"_meta": meta("2024-01-01")}));
    let c = json!({"version": "2024-01-01", "method": "tools/list"});
    let l = looked(&request(c, &old));
    assert_eq!(
        (&l["status"], &l["answer"]["error"]["code"]),
        (&json!(400), &json!(-32022))
    );
}
