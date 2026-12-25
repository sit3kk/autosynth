//! autosynth for a web page. JavaScript writes the bytes of a request to
//! where [`input`] says, calls one function, and reads the bytes of the
//! answer: JSON at [`text`], a WAV file at [`sound`].

use autosynth::measure::{loudness, Sound};
use autosynth::{presets, variant::Patch, wav, Options, Registry, Rejected, Rendered};
use serde_json::{json, Value};
use std::cell::RefCell;

/// The longest text of a patch, in bytes.
pub const MOST_TEXT: usize = 1 << 20;
/// The most estimated work, in the seconds of [`autosynth::MOST_WORK`].
pub const MOST_WORK: f64 = 10.0;
/// The most bytes of working buffers, by the engine's estimate.
pub const MOST_MEMORY: u64 = 384_000_000;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static SOUND: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for a request of `n` bytes.
#[no_mangle]
pub extern "C" fn input(n: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|b| {
        *b = vec![0; n];
        b.as_mut_ptr()
    })
}

/// Where the JSON of the last answer is.
#[no_mangle]
pub extern "C" fn text() -> *const u8 {
    TEXT.with_borrow(|b| b.as_ptr())
}

/// Its length in bytes.
#[no_mangle]
pub extern "C" fn text_len() -> usize {
    TEXT.with_borrow(Vec::len)
}

/// Where the WAV file of the last render is.
#[no_mangle]
pub extern "C" fn sound() -> *const u8 {
    SOUND.with_borrow(|b| b.as_ptr())
}

/// Its length in bytes; 0 after a refusal.
#[no_mangle]
pub extern "C" fn sound_len() -> usize {
    SOUND.with_borrow(Vec::len)
}

/// Answers with `[{"id", "file"}]`, the presets as they are in `presets/`.
#[no_mangle]
pub extern "C" fn list_presets() {
    let all: Vec<String> = presets::PRESETS
        .iter()
        .map(|p| format!(r#"{{"id":"{}","file":{}}}"#, p.id, p.json))
        .collect();
    TEXT.set(format!("[{}]", all.join(",")).into_bytes());
}

/// Renders the patch in the input. Answers with `{"seconds", "loop",
/// "loudness_lufs", "peak_dbfs", "notices"}` and a WAV file, or with
/// `{"issues": [{"path", "problem", "allowed"}]}`.
#[no_mangle]
pub extern "C" fn render() {
    SOUND.set(Vec::new());
    let request = INPUT.take();
    let answer = match rendered(&request) {
        Ok((about, file)) => {
            SOUND.set(file);
            about
        }
        Err(e) => json!(e),
    };
    TEXT.set(answer.to_string().into_bytes());
}

/// Answers with the loudness in LUFS of the input, stereo frames of 32-bit
/// floats, or with `null` under 0.4 s or in silence.
#[no_mangle]
pub extern "C" fn measure_loudness(rate: u32) {
    let bytes = INPUT.take();
    let side = |at: usize| -> Vec<f32> {
        let frames = bytes.chunks_exact(8);
        frames
            .map(|f| f32::from_le_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]]))
            .collect()
    };
    let (left, right) = (side(0), side(4));
    let l = loudness(&Sound {
        rate,
        left: &left,
        right: &right,
    });
    TEXT.set(json!(l).to_string().into_bytes());
}

/// The answer to a patch, and its WAV file.
pub fn rendered(request: &[u8]) -> Result<(Value, Vec<u8>), Rejected> {
    if request.len() > MOST_TEXT {
        return Err(Rejected::one(
            "patch",
            format!("{} bytes of text, over {MOST_TEXT}", request.len()),
        ));
    }
    let v = serde_json::from_slice(request).map_err(|e| Rejected::one("JSON", e.to_string()))?;
    let patch = Patch::from_json(&v)?;
    let registry = Registry::standard();
    let plan = patch.plan(&registry)?;
    let options = Options {
        most_work: MOST_WORK,
        ..Options::default()
    };
    let bytes = plan.cost(&options)?.memory_bytes;
    if bytes > MOST_MEMORY {
        return Err(Rejected::one(
            "instrument",
            format!(
                "the render would hold about {:.0} MB, over the {:.0} MB of this page; lower oversample or the length, or take out buses or rooms",
                bytes as f64 * 1e-6,
                MOST_MEMORY as f64 * 1e-6
            ),
        ));
    }
    let Rendered {
        rate,
        left,
        right,
        report,
    } = plan.render(&options)?;
    let l = loudness(&Sound {
        rate,
        left: &left,
        right: &right,
    });
    let peak = left
        .iter()
        .chain(&right)
        .fold(0.0f32, |m, x| m.max(x.abs()));
    let about = json!({
        "seconds": left.len() as f64 / f64::from(rate),
        "loop": patch.performance.is_loop(),
        "loudness_lufs": l,
        "peak_dbfs": (peak > 0.0).then(|| 20.0 * f64::from(peak).log10()),
        "notices": report.notices,
    });
    Ok((about, wav::to_bytes(rate, &left, &right)))
}
