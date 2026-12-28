//! The MCP server, spoken to as a client does: the real program over stdio.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_autosynth");

/// An empty folder of this test's own.
fn folder(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    id: i64,
}

impl Client {
    fn new(at: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .arg("mcp")
            .args(args)
            .current_dir(at)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in out.lines() {
                if tx.send(l.unwrap()).is_err() {
                    break;
                }
            }
        });
        let input = child.stdin.take();
        Client {
            child,
            input,
            lines,
            id: 0,
        }
    }

    /// After the handshake, writing into `at/out`.
    fn ready(at: &Path) -> Self {
        let mut c = Client::new(at, &["--out", "out"]);
        let r = c.ask(
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}}),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-11-25", "{r}");
        c.write(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        c
    }

    fn write(&mut self, line: &[u8]) {
        let i = self.input.as_mut().unwrap();
        i.write_all(line).unwrap();
        i.write_all(b"\n").unwrap();
        i.flush().unwrap();
    }

    /// The next message: every line of the output has to be one.
    fn next(&self) -> Value {
        let l = self
            .lines
            .recv_timeout(Duration::from_secs(60))
            .expect("the server answers");
        let v: Value = serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l}"));
        assert_eq!(v["jsonrpc"], "2.0");
        v
    }

    fn post(&mut self, method: &str, params: Value) -> i64 {
        self.id += 1;
        let m = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        self.write(m.to_string().as_bytes());
        self.id
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.post(method, params);
        let v = self.next();
        assert_eq!(v["id"], id, "{v}");
        v
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        let v = self.ask("tools/call", json!({"name": name, "arguments": args}));
        let r = v["result"].clone();
        assert!(r.is_object(), "{v}");
        let text: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, r["structuredContent"], "both forms say the same");
        r
    }

    fn good(&mut self, name: &str, args: Value) -> Value {
        let r = self.call(name, args);
        assert_eq!(r["isError"], false, "{r}");
        r["structuredContent"].clone()
    }

    fn bad(&mut self, name: &str, args: Value) -> Value {
        let r = self.call(name, args);
        assert_eq!(r["isError"], true, "{r}");
        r["structuredContent"]["issues"][0].clone()
    }

    /// Closes the input; the server has to end by itself.
    fn close(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        assert!(self.lines.try_recv().is_err(), "it said more than asked");
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn cli(at: &Path, args: &[&str]) -> Vec<u8> {
    let o = Command::new(BIN)
        .args(args)
        .current_dir(at)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

fn skill_patch(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("plugins/autosynth/skills/write-patch/patches")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn modern(mut params: Value, version: &str) -> Value {
    params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {}});
    params
}

#[test]
fn its_instructions_name_presets_and_set() {
    let mut c = Client::new(&folder("instructions"), &[]);
    let r = c.ask(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "test", "version": "0"}}),
    );
    let text = r["result"]["instructions"].as_str().unwrap();
    for word in ["preset", "`set`", "list_modules", "describe", "check_patch"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

#[test]
fn the_tools_are_listed_with_schemas_and_hints() {
    let mut c = Client::ready(&folder("list"));
    let r = c.ask("tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "list_modules",
            "describe",
            "check_patch",
            "audit_patch",
            "render_patch"
        ]
    );
    for t in tools {
        assert!(t["title"].is_string());
        assert_eq!(t["inputSchema"]["type"], "object");
        let a = &t["annotations"];
        assert_eq!(a["readOnlyHint"], t["name"] != "render_patch");
        assert_eq!(a["destructiveHint"], false);
        assert_eq!(a["idempotentHint"], true);
        assert_eq!(a["openWorldHint"], false);
    }
    assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
    c.close();
}

#[test]
fn a_request_can_name_its_version_without_a_handshake() {
    let mut c = Client::new(&folder("modern"), &[]);
    let v = "2026-07-28";
    let r = c.ask("tools/list", json!({}));
    assert_eq!(r["error"]["code"], -32602, "neither handshake nor version");
    let r = c.ask("server/discover", modern(json!({}), v))["result"].clone();
    assert_eq!(r["supportedVersions"], json!([v]));
    assert_eq!(r["resultType"], "complete");
    assert_eq!(r["cacheScope"], "public");
    assert_eq!(
        r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "autosynth"
    );
    let r = c.ask("tools/list", modern(json!({}), v))["result"].clone();
    assert!(r["ttlMs"].is_u64() && r["tools"].is_array());
    let call = json!({"name": "check_patch", "arguments": {"preset": "acid"}});
    let r = c.ask("tools/call", modern(call, v))["result"].clone();
    assert_eq!(r["resultType"], "complete");
    assert_eq!(r["structuredContent"]["ok"], true);
    let r = c.ask("ping", modern(json!({}), v));
    assert_eq!(r["error"]["code"], -32601, "this revision has no ping");
    let e = c.ask("tools/list", modern(json!({}), "1900-01-01"))["error"].clone();
    assert_eq!(e["code"], -32022);
    assert_eq!(
        e["data"],
        json!({"supported": [v], "requested": "1900-01-01"})
    );
    c.close();
}

#[test]
fn an_unknown_handshake_version_gets_the_latest() {
    let mut c = Client::new(&folder("versions"), &[]);
    for (asked, given) in [("2025-06-18", "2025-06-18"), ("2099-01-01", "2025-11-25")] {
        let r = c.ask("initialize", json!({"protocolVersion": asked}));
        assert_eq!(r["result"]["protocolVersion"], given);
    }
    c.close();
}

#[test]
fn modules_presets_and_the_format_are_described() {
    let mut c = Client::ready(&folder("describe"));
    let all = c.good("list_modules", json!({}));
    let mut ids: Vec<String> = Vec::new();
    for group in all["modules"].as_object().unwrap().values() {
        ids.extend(
            group
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["type"].as_str().unwrap().to_string()),
        );
    }
    assert_eq!(ids.len(), autosynth::Registry::standard().all().len());
    for id in &ids {
        let d = c.good("describe", json!({"id": id}));
        assert_eq!(d["module"]["type"], *id);
    }
    let presets = all["presets"].as_array().unwrap();
    assert_eq!(presets.len(), autosynth::presets::PRESETS.len());
    for p in presets {
        let d = c.good("describe", json!({"id": p["id"]}));
        let ok = c.good("check_patch", json!({"patch": d["patch"]}));
        assert_eq!(ok["ok"], true, "a preset can be sent back as it is: {ok}");
    }
    let bass = c.good("list_modules", json!({"kind": "bass"}));
    let of: Vec<&Value> = presets.iter().filter(|p| p["kind"] == "bass").collect();
    assert_eq!(bass, json!({"presets": of}));
    let no = c.bad("list_modules", json!({"kind": "brass"}));
    assert_eq!(no["path"], "kind");
    assert!(no["allowed"].as_str().unwrap().starts_with("bass, lead"));
    let f = c.good("describe", json!({"id": "format"}));
    assert_eq!(f["format"], autosynth::FORMAT);
    assert_eq!(c.bad("describe", json!({"id": "laddr"}))["path"], "id");
    c.close();
}

#[test]
fn a_check_names_every_issue_and_its_repair() {
    let mut c = Client::ready(&folder("check"));
    let mut p = skill_patch("techno_stab.json");
    p["instrument"]["voice_nodes"][4]["params"]["cutoff"] = json!(900);
    p["instrument"]["voice_nodes"][5]["params"]["level_db"] = json!(900);
    let r = c.good("check_patch", json!({"patch": p}));
    assert_eq!(r["ok"], false);
    let issues = r["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2, "{r}");
    assert_eq!(issues[0]["path"], "instrument.voice_nodes[4].params.cutoff");
    for i in issues {
        assert!(i["problem"].is_string() && i["allowed"].is_string(), "{i}");
    }
    let r = c.good(
        "check_patch",
        json!({"preset": "acid", "set": {"bpm": 999}}),
    );
    assert_eq!(r["issues"][0]["path"], "performance.bpm");
    for args in [
        json!({}),
        json!({"patch": "{}"}),
        json!({"patch": {}, "preset": "acid"}),
        json!({"preset": "/etc/passwd"}),
        json!({"preset": "presets/bass/acid.json"}),
    ] {
        assert_eq!(c.good("check_patch", args.clone())["ok"], false, "{args}");
    }
    assert_eq!(
        c.bad("check_patch", json!({"path": "a.json"}))["path"],
        "path"
    );
    c.close();
}

#[test]
fn a_render_is_the_command_lines_byte_for_byte() {
    let d = folder("same");
    let mut c = Client::ready(&d);
    let set = json!({"macro.Brightness": 0.8, "bpm": 140});
    let args = json!({"preset": "acid", "set": set, "file": "a.wav", "rate": 44100,
        "part": {"from_beat": 2, "beats": 3}});
    let r = c.good("render_patch", args);
    let file = PathBuf::from(r["file"].as_str().unwrap());
    assert!(file.is_absolute());
    assert_eq!(
        file.canonicalize().unwrap(),
        d.join("out/a.wav").canonicalize().unwrap()
    );
    let m = &r["measures"];
    assert!((m["seconds"].as_f64().unwrap() - 3.0 * 60.0 / 140.0).abs() < 0.001);
    assert!(m["peak_dbfs"].is_f64() && m["loudness_lufs"].is_f64());
    let flags = [
        "--set",
        "macro.Brightness=0.8",
        "--set",
        "bpm=140",
        "--rate",
        "44100",
        "--part",
        "2,3",
    ];
    cli(&d, &[&["render", "acid", "b.wav"][..], &flags].concat());
    let (a, b) = (std::fs::read(&file), std::fs::read(d.join("b.wav")));
    assert!(a.unwrap() == b.unwrap(), "the files differ");

    // A patch in the call, against the same patch in a file.
    let p = skill_patch("acid_bass.json");
    c.good("render_patch", json!({"patch": p, "file": "c.wav"}));
    std::fs::write(d.join("p.json"), p.to_string()).unwrap();
    cli(&d, &["render", "p.json", "d.wav"]);
    let (a, b) = (
        std::fs::read(d.join("out/c.wav")),
        std::fs::read(d.join("d.wav")),
    );
    assert!(a.unwrap() == b.unwrap(), "the files differ");
    c.close();
}

#[test]
fn every_way_in_says_that_a_setting_is_replaced() {
    let d = folder("replaced");
    let mut c = Client::ready(&d);
    let given = json!({"preset": "acid", "set": {"macro.Brightness": 0.8}});
    let told = |v: &Value| {
        let n = v.as_array().unwrap();
        assert_eq!(n.len(), 1, "{v}");
        let n = n[0].as_str().unwrap();
        assert!(n.starts_with("performance.macros.Brightness: 0.8 is not heard: the automation of macro.Brightness replaces it; "), "{n}");
    };
    told(&c.good("check_patch", given.clone())["notices"]);
    let mut render = given;
    render["file"] = json!("a.wav");
    render["part"] = json!({"from_beat": 0, "beats": 1});
    told(&c.good("render_patch", render)["report"]["notices"]);
    c.close();

    let read = |args: &[&str]| -> Value { serde_json::from_slice(&cli(&d, args)).unwrap() };
    let set = ["--set", "macro.Brightness=0.8", "--part", "0,1"];
    let out = read(&[&["render", "acid", "b.wav"][..], &set].concat());
    told(&out["report"]["notices"]);
    let mut p = read(&["check", "acid"]);
    assert_eq!(p["notices"], json!([]));
    p["performance"]["macros"]["Brightness"] = json!(0.8);
    let p = json!({"instrument": p["instrument"], "performance": p["performance"]});
    std::fs::write(d.join("p.json"), p.to_string()).unwrap();
    told(&read(&["check", "p.json"])["notices"]);
    let vary = ["--vary", "macro.Brightness", "--count", "1"];
    let out = read(&[&["variants", "acid", "v"][..], &vary].concat());
    let n = out[0]["notices"][0].as_str().unwrap();
    assert!(n.contains("automation of macro.Brightness"), "{n}");
}

#[test]
fn a_file_is_made_only_in_the_folder_and_never_replaced() {
    let d = folder("files");
    let mut c = Client::ready(&d);
    let refuse = |c: &mut Client, name: &str| {
        let i = c.bad("render_patch", json!({"preset": "dry_sub", "file": name}));
        assert_eq!(i["path"], "file", "{name}: {i}");
        i
    };
    let absolute = d.join("x.wav");
    let long = format!("{}.wav", "a".repeat(200));
    for name in [
        "../x.wav",
        "..",
        "a/x.wav",
        "a\\x.wav",
        "/x.wav",
        "C:x.wav",
        "./x.wav",
        ".x.wav",
        "-x.wav",
        "x.txt",
        "x.wav\u{0}",
        "x\n.wav",
        "",
        "NUL.wav",
        "com1.wav",
        "~/x.wav",
        &long,
        absolute.to_str().unwrap(),
    ] {
        refuse(&mut c, name);
    }
    assert!(!d.join("out").exists(), "a refusal makes nothing");
    std::fs::create_dir(d.join("out")).unwrap();
    std::fs::write(d.join("out/old.wav"), "old").unwrap();
    let i = refuse(&mut c, "old.wav");
    assert_eq!(i["problem"], "old.wav exists");
    assert_eq!(std::fs::read(d.join("out/old.wav")).unwrap(), b"old");
    c.good(
        "render_patch",
        json!({"preset": "dry_sub", "file": "comb.wav"}),
    );
    c.close();
    let mut found: Vec<String> = [&d, &d.join("out")]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap())
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    assert_eq!(found, ["comb.wav", "old.wav", "out"]);
}

#[cfg(unix)]
#[test]
fn no_link_leads_out_of_the_folder() {
    use std::os::unix::fs::symlink;
    let d = folder("links");
    std::fs::create_dir_all(d.join("out")).unwrap();
    std::fs::create_dir_all(d.join("away")).unwrap();
    std::fs::write(d.join("away/there.wav"), "there").unwrap();
    symlink(d.join("away/there.wav"), d.join("out/there.wav")).unwrap();
    symlink(d.join("away/nowhere.wav"), d.join("out/nowhere.wav")).unwrap();
    let mut c = Client::ready(&d);
    for name in ["there.wav", "nowhere.wav"] {
        let i = c.bad("render_patch", json!({"preset": "dry_sub", "file": name}));
        assert_eq!(i["path"], "file");
    }
    c.close();
    // The folder itself, by name and by default.
    symlink(d.join("away"), d.join("link")).unwrap();
    symlink(d.join("away"), d.join("autosynth-out")).unwrap();
    for args in [&["--out", "link"][..], &["--out", "link/"], &[]] {
        let mut c = Client::new(&d, args);
        c.ask("initialize", json!({"protocolVersion": "2025-11-25"}));
        let i = c.bad(
            "render_patch",
            json!({"preset": "dry_sub", "file": "new.wav"}),
        );
        assert_eq!(i["path"], "file", "{args:?}");
        c.close();
    }
    let away: Vec<_> = std::fs::read_dir(d.join("away")).unwrap().collect();
    assert_eq!(away.len(), 1);
    assert_eq!(std::fs::read(d.join("away/there.wav")).unwrap(), b"there");
}

#[test]
fn without_out_files_go_to_the_default_folder() {
    let d = folder("default");
    let mut c = Client::new(&d, &[]);
    c.ask("initialize", json!({"protocolVersion": "2025-11-25"}));
    c.good(
        "render_patch",
        json!({"preset": "dry_sub", "file": "a.wav"}),
    );
    c.close();
    assert!(d.join("autosynth-out/a.wav").is_file());
}

#[test]
fn what_is_malformed_gets_an_error_and_the_server_goes_on() {
    let mut c = Client::ready(&folder("malformed"));
    let deep = "[".repeat(100_000);
    let long = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"{}"}}"#,
        "x".repeat(5 << 20)
    );
    let cases: [(&[u8], i64, Value); 13] = [
        (b"{", -32700, Value::Null),
        (b"hello", -32700, Value::Null),
        (b"\xff\xfe{}", -32700, Value::Null),
        (deep.as_bytes(), -32700, Value::Null),
        (long.as_bytes(), -32600, Value::Null),
        (b"[]", -32600, Value::Null),
        (b"7", -32600, Value::Null),
        (br#"{"id":5,"method":"ping"}"#, -32600, json!(5)),
        (br#"{"jsonrpc":"2.0","id":6}"#, -32600, json!(6)),
        (
            br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            -32600,
            Value::Null,
        ),
        (
            br#"{"jsonrpc":"2.0","id":"a","method":"nothing/here"}"#,
            -32601,
            json!("a"),
        ),
        (
            br#"{"jsonrpc":"2.0","id":8,"method":"tools/list","params":[1]}"#,
            -32602,
            json!(8),
        ),
        (
            br#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"rm"}}"#,
            -32602,
            json!(9),
        ),
    ];
    for (line, code, id) in cases {
        c.write(line);
        let v = c.next();
        assert_eq!(v["error"]["code"], code, "{v}");
        assert_eq!(v["id"], id, "{v}");
    }
    // Neither an empty line nor a notification is answered.
    c.write(b"");
    c.write(br#"{"jsonrpc":"2.0","method":"nothing/here","params":3}"#);
    let i = c.bad("render_patch", json!({"preset": "acid"}));
    assert_eq!(i["path"], "file");
    let i = c.bad(
        "render_patch",
        json!({"preset": "acid", "file": "a.wav", "rate": -1}),
    );
    assert_eq!(i["path"], "rate");
    assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
    c.close();
}

#[test]
fn a_render_over_the_limits_is_refused() {
    let d = folder("limits");
    let mut c = Client::ready(&d);
    let mut p = skill_patch("pad.json");
    p["performance"]["bars"] = json!(64);
    p["performance"]["bpm"] = json!(60);
    let i = c.bad("render_patch", json!({"patch": p, "file": "a.wav"}));
    assert!(
        i["path"].as_str().unwrap().starts_with("performance"),
        "{i}"
    );
    let i = c.bad("render_patch", json!({"patch": heavy(), "file": "a.wav"}));
    assert!(i["problem"].as_str().unwrap().contains("too heavy"), "{i}");
    c.close();
    assert!(!d.join("out").exists());
}

/// Over the most work that is let through.
fn heavy() -> Value {
    let mut p = long();
    p["instrument"]["oversample"] = json!(2);
    p["instrument"]["voice"]["polyphony"] = json!(24);
    let notes = p["performance"]["notes"].as_array_mut().unwrap();
    for by in 1..4 {
        for k in 0..60 {
            let mut n = notes[k].clone();
            n["octave"] = json!(n["octave"].as_u64().unwrap() + by);
            notes.push(n);
        }
    }
    p["instrument"]["voice_nodes"][0]["params"]["unison"] = json!(7);
    for k in 0..6 {
        let mut osc = p["instrument"]["voice_nodes"][0].clone();
        osc["id"] = json!(format!("more{k}"));
        let i = &mut p["instrument"];
        i["voice_nodes"].as_array_mut().unwrap().push(osc);
        let to = i["voice_nodes"][3]["inputs"]["in"].as_array_mut().unwrap();
        to.push(json!(format!("more{k}")));
    }
    p
}

/// Some seconds of work.
fn long() -> Value {
    let mut p = skill_patch("pad.json");
    let notes = p["performance"]["notes"].as_array().unwrap().clone();
    let all: Vec<Value> = (0..10)
        .flat_map(|k| {
            notes.iter().map(move |n| {
                let mut n = n.clone();
                n["bar"] = json!(n["bar"].as_u64().unwrap() + 4 * k);
                n
            })
        })
        .collect();
    p["performance"]["notes"] = json!(all);
    p["performance"]["bars"] = json!(40);
    p
}

#[test]
fn an_audit_gives_its_findings_and_writes_no_file() {
    let d = folder("audit");
    let mut c = Client::ready(&d);
    let a = c.good("audit_patch", json!({"preset": "dry_sub"}));
    assert_eq!(a["pass"], true, "{a}");
    let a = c.good(
        "audit_patch",
        json!({"preset": "dry_sub", "set": {"vca.level_db": 20}}),
    );
    assert_eq!(a["pass"], false);
    assert_eq!(a["findings"][0]["path"], "vca.level_db", "{a}");
    c.close();
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
}

#[test]
fn a_ping_is_answered_during_a_render_and_a_cancelled_one_makes_no_file() {
    let d = folder("cancel");
    let mut c = Client::ready(&d);
    let id = c.post(
        "tools/call",
        json!({"name": "render_patch", "arguments": {"patch": long(), "file": "a.wav"}}),
    );
    assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
    let m =
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}});
    c.write(m.to_string().as_bytes());
    let r = c.good("check_patch", json!({"preset": "acid"}));
    assert_eq!(r["ok"], true);
    c.close();
    assert!(!d.join("out/a.wav").exists());
}

#[test]
fn too_many_waiting_calls_are_refused_and_the_rest_are_answered() {
    let mut c = Client::ready(&folder("queue"));
    let slow = json!({"name": "render_patch", "arguments": {"patch": long(), "file": "a.wav"}});
    let slow = c.post("tools/call", slow);
    let quick = json!({"name": "check_patch", "arguments": {"preset": "acid"}});
    for _ in 0..30 {
        c.post("tools/call", quick.clone());
    }
    let m = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": slow}});
    c.write(m.to_string().as_bytes());
    let refused = (0..30).filter(|_| c.next()["result"]["isError"] == true);
    // One more when the first call has not left the queue yet.
    assert!((14..=15).contains(&refused.count()));
    c.close();
}

#[test]
fn the_patches_of_the_skill_pass_and_stay_under_full_scale() {
    let mut c = Client::ready(&folder("skill"));
    let skill = include_str!("../plugins/autosynth/skills/write-patch/SKILL.md");
    for name in ["acid_bass", "pad", "techno_stab"] {
        assert!(skill.contains(&format!("(patches/{name}.json)")));
        let p = skill_patch(&format!("{name}.json"));
        let r = c.good("check_patch", json!({"patch": p}));
        assert_eq!((&r["ok"], &r["notices"]), (&json!(true), &json!([])));
        let r = c.good(
            "render_patch",
            json!({"patch": p, "file": format!("{name}.wav")}),
        );
        let peak = r["report"]["peak_before_guard_dbfs"].as_f64().unwrap();
        assert!((-20.0..-3.0).contains(&peak), "{name}: {peak} dBFS");
        assert_eq!(r["report"]["notices"], json!([]), "{name}");
    }
    c.close();
}

#[test]
fn recordings_come_from_the_folder_the_server_was_given() {
    let d = folder("samples");
    let kit = d.join("kit");
    std::fs::create_dir(&kit).unwrap();
    let wave: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    std::fs::write(
        kit.join("kick.wav"),
        autosynth::wav::to_bytes(48_000, &wave, &wave),
    )
    .unwrap();
    std::fs::write(kit.join(".hidden.wav"), "").unwrap();
    std::fs::create_dir(kit.join("snares.wav")).unwrap();
    std::fs::write(d.join("out.wav"), "").unwrap();
    let patch = |name: &str| {
        json!({"instrument": {"voice_nodes": [{"id": "s", "type": "sampler",
            "params": {"zones": [{"sample": name}]}}], "voice_out": "s"},
        "performance": {"beats": 2, "bpm": 120, "notes": [
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "C4"}]}})
    };
    let mut c = Client::new(&d, &["--samples", "kit"]);
    c.ask("initialize", json!({"protocolVersion": "2025-11-25"}));
    let all = c.good("list_modules", json!({}));
    assert_eq!(
        all["samples"],
        json!({"count": 1, "names": ["kick.wav"],
            "refused": [{"name": "snares.wav", "problem": "it is not a file"}]})
    );
    let ok = json!({"patch": patch("kick.wav"), "file": "a.wav"});
    c.good("render_patch", ok);
    let good = c.good("check_patch", json!({"patch": patch("kick.wav")}));
    assert_eq!(good["ok"], true, "{good}");
    for name in ["../out.wav", "snare.wav"] {
        let r = c.good("check_patch", json!({"patch": patch(name)}));
        assert_eq!(r["ok"], false);
        let i = &r["issues"][0];
        assert_eq!(
            i["path"],
            "instrument.voice_nodes[0].params.zones[0].sample"
        );
        assert!(i["problem"].as_str().unwrap().contains(name), "{i}");
        c.bad("audit_patch", json!({"patch": patch(name)}));
    }
    // No call can name another folder.
    let args = json!({"patch": patch("kick.wav"), "samples": "/"});
    assert_eq!(c.bad("check_patch", args)["path"], "samples");
    c.close();

    std::fs::write(d.join("p.json"), patch("kick.wav").to_string()).unwrap();
    cli(&d, &["render", "p.json", "b.wav", "--samples", "kit"]);
    let read = |f: &str| std::fs::read(d.join(f)).unwrap();
    assert!(
        read("autosynth-out/a.wav") == read("b.wav"),
        "the files differ"
    );
    cli(&d, &["check", "p.json", "--samples", "kit"]);

    let mut c = Client::ready(&d);
    assert!(c.good("list_modules", json!({}))["samples"].is_null());
    let r = c.good("check_patch", json!({"patch": patch("kick.wav")}));
    let allowed = r["issues"][0]["allowed"].as_str().unwrap();
    assert!(allowed.contains("--samples DIR"), "{r}");
    c.close();
}
