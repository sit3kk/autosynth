use autosynth::{measure, presets, Options, Registry};
fn main() {
    let r = Registry::standard();
    let dir = std::env::args().nth(1).unwrap();
    for p in presets::PRESETS {
        let plan = match p.patch().and_then(|x| x.plan(&r)) {
            Ok(x) => x,
            Err(e) => {
                println!("{}: {e}", p.id);
                continue;
            }
        };
        let t = std::time::Instant::now();
        let o = plan.render(&Options::default()).unwrap();
        let s = measure::Sound {
            rate: o.rate,
            left: &o.left,
            right: &o.right,
        };
        let m = measure::measure(&s);
        println!("{:17} {:.2}s/{:.1}s est {:.2} pk {:6.1} lufs {:?} crest {:?} bright {:?} corr {:?} {:?} v{} {:?}", p.id, t.elapsed().as_secs_f64(), m.seconds, o.report.cost.estimated_seconds, o.report.peak_before_guard_dbfs.unwrap_or(-99.0), m.loudness_lufs.unwrap_or(-99.0), m.crest_db.unwrap_or(0.0), m.brightness_hz.unwrap_or(0.0), m.stereo.correlation, m.bands_db.list().map(|b| b.unwrap_or(-99.0)), o.report.cost.voices, o.report.notices);
        std::fs::write(
            format!("{dir}/{}.wav", p.id),
            autosynth::wav::to_bytes(o.rate, &o.left, &o.right),
        )
        .unwrap();
    }
}
