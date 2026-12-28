//! Recordings that a `sampler` plays. A patch only names them; whoever
//! renders says where they are: [`crate::Registry::add_sample`] takes one from
//! memory, [`crate::Registry::read_samples`] those of a patch from a folder.

use crate::patch::Instrument;
use crate::registry::{Holds, Registry, Setting};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// The most frames one recording has: 250 s at 48 kHz.
pub const MOST_FRAMES: usize = 12_000_000;
/// The most bytes the recordings of one patch take, 4 a sample.
pub const MOST_BYTES: usize = 256_000_000;
/// The rates a recording can have.
pub const RATES: (u32, u32) = (8_000, 192_000);
/// The longest name in bytes.
pub const MOST_NAME: usize = 100;
/// The loudest sample a file can hold, +24 dBFS.
const LOUDEST: f32 = 16.0;
/// Chunks of a file that are looked at.
const MOST_CHUNKS: usize = 1000;
/// Names an error lists.
const LISTED: usize = 20;

/// What a name has to be.
pub(crate) const NAME: &str =
    "one file name ending in .wav, up to 100 bytes, without / \\ : * ? \" < > | or a dot in front";

/// One recording, mono or stereo.
#[derive(Clone, PartialEq)]
pub struct Sample {
    rate: u32,
    channels: Vec<Vec<f32>>,
}

impl std::fmt::Debug for Sample {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (rate, frames, channels) = (self.rate, self.frames(), self.channels.len());
        write!(f, "Sample({rate} Hz, {frames} frames, {channels} channels)")
    }
}

impl Sample {
    /// From one channel or two of equal length, full scale at 1. An error
    /// says what is wrong with them.
    pub fn new(rate: u32, channels: Vec<Vec<f32>>) -> Result<Self, String> {
        let frames = channels.first().map_or(0, Vec::len);
        check(rate, channels.len(), frames as u64)?;
        if channels.iter().any(|c| c.len() != frames) {
            return Err("its channels differ in length".into());
        }
        if !channels.iter().flatten().all(|x| x.abs() <= LOUDEST) {
            return Err(WILD.into());
        }
        Ok(Sample { rate, channels })
    }

    /// Reads a WAV file: 16, 24 or 32-bit integers or 32-bit floats.
    pub fn from_wav(from: &mut (impl Read + Seek)) -> Result<Self, String> {
        read_wav(from, MOST_BYTES)
    }

    /// Frames a second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Its length.
    pub fn frames(&self) -> usize {
        self.channels[0].len()
    }

    /// One channel, or left and right.
    pub fn channels(&self) -> &[Vec<f32>] {
        &self.channels
    }

    /// Bytes it takes.
    pub(crate) fn bytes(&self) -> usize {
        4 * self.frames() * self.channels.len()
    }
}

const WILD: &str = "it holds a sample that is no number or over +24 dBFS";

fn check(rate: u32, channels: usize, frames: u64) -> Result<(), String> {
    if !(1..=2).contains(&channels) {
        return Err(format!("it has {channels} channels, not 1 or 2"));
    }
    if !(RATES.0..=RATES.1).contains(&rate) {
        let (a, b) = RATES;
        return Err(format!("its rate is {rate} Hz, not {a} to {b}"));
    }
    if frames == 0 {
        return Err("it is empty".into());
    }
    if frames > MOST_FRAMES as u64 {
        return Err(format!("it has {frames} frames, over {MOST_FRAMES}"));
    }
    Ok(())
}

fn read_wav(from: &mut (impl Read + Seek), room: usize) -> Result<Sample, String> {
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => "the file is cut off".to_string(),
        _ => format!("it cannot be read: {e}"),
    };
    let u16_at = |b: &[u8], k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
    let u32_at = |b: &[u8], k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
    let end = from.seek(SeekFrom::End(0)).map_err(failed)?;
    from.seek(SeekFrom::Start(0)).map_err(failed)?;
    let mut head = [0; 12];
    if end < 12 || from.read_exact(&mut head).is_err() {
        return Err("it is not a WAV file".into());
    }
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err("it is not a WAV file".into());
    }
    // The kind of number, the channels, the rate and the bytes of a number.
    let mut form: Option<(u16, usize, u32, usize)> = None;
    let mut at = 12u64;
    for _ in 0..MOST_CHUNKS {
        if at + 8 > end {
            break;
        }
        let mut chunk = [0; 8];
        from.seek(SeekFrom::Start(at)).map_err(failed)?;
        from.read_exact(&mut chunk).map_err(failed)?;
        let long = u64::from(u32_at(&chunk, 4));
        if at + 8 + long > end {
            return Err("the file is cut off".into());
        }
        match &chunk[..4] {
            b"fmt " => {
                let mut b = [0; 40];
                let n = long.min(40) as usize;
                from.read_exact(&mut b[..n]).map_err(failed)?;
                let mut tag = u16_at(&b, 0);
                if tag == 0xFFFE && n == 40 {
                    tag = u16_at(&b, 24);
                }
                let bits = u16_at(&b, 14);
                let known = matches!((tag, bits), (1, 16 | 24 | 32) | (3, 32));
                if n < 16 || !known {
                    return Err(format!(
                        "its format is {tag} with {bits} bits, not 16, 24 or 32-bit integers or 32-bit floats"
                    ));
                }
                let (channels, wide) = (usize::from(u16_at(&b, 2)), usize::from(bits / 8));
                if usize::from(u16_at(&b, 12)) != channels * wide {
                    return Err("its header contradicts itself".into());
                }
                form = Some((tag, channels, u32_at(&b, 4), wide));
            }
            b"data" => {
                let Some((tag, channels, rate, wide)) = form else {
                    return Err("its data comes before its format".into());
                };
                let frame = channels * wide;
                let frames = long / frame.max(1) as u64;
                check(rate, channels, frames)?;
                let frames = frames as usize;
                if 4 * frames * channels > room {
                    return Err(format!(
                        "the samples of the patch are over {} MB with it",
                        MOST_BYTES / 1_000_000
                    ));
                }
                let mut out: Vec<Vec<f32>> =
                    (0..channels).map(|_| Vec::with_capacity(frames)).collect();
                let mut bytes = vec![0; frame * 4096];
                let mut left = frames;
                while left > 0 {
                    let n = left.min(4096);
                    from.read_exact(&mut bytes[..n * frame]).map_err(failed)?;
                    for (k, b) in bytes[..n * frame].chunks_exact(wide).enumerate() {
                        let x = match (tag, wide) {
                            (3, _) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                            (_, 2) => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0,
                            (_, 3) => {
                                let x = i32::from_le_bytes([0, b[0], b[1], b[2]]);
                                x as f32 / 2_147_483_648.0
                            }
                            _ => {
                                let x = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                                x as f32 / 2_147_483_648.0
                            }
                        };
                        out[k % channels].push(x);
                    }
                    left -= n;
                }
                return Sample::new(rate, out);
            }
            _ => {}
        }
        at += 8 + long + long % 2;
    }
    Err("it has no sound".into())
}

/// Why a name is no plain file name on every system; none when it is one.
pub(crate) fn fault(name: &str) -> Option<&'static str> {
    let low = name.to_ascii_lowercase();
    // Windows opens a device for these, whatever follows the dot.
    let stem = low.split('.').next().unwrap_or("").trim_end();
    let port = stem.strip_prefix("com").or(stem.strip_prefix("lpt"));
    let mut port = port.unwrap_or("").chars();
    let port = matches!(
        (port.next(), port.next()),
        (Some('0'..='9' | '¹' | '²' | '³'), None)
    );
    let device = matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$");
    if name.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c)) {
        Some("it has a character that no plain file name has")
    } else if name.starts_with('.') {
        Some("it starts with a dot")
    } else if !low.ends_with(".wav") {
        Some("it does not end in .wav")
    } else if name.len() > MOST_NAME {
        Some("it is over 100 bytes long")
    } else if port || device {
        Some("Windows keeps it for a device")
    } else {
        None
    }
}

/// What a registry knows of recordings.
#[derive(Default)]
pub(crate) struct Samples {
    known: BTreeMap<String, Result<Arc<Sample>, String>>,
    /// What is in the folder, when one was read.
    there: Option<Names>,
}

impl Samples {
    pub fn insert(&mut self, name: &str, s: Sample) -> Result<(), String> {
        if let Some(why) = fault(name) {
            return Err(format!(
                "{name:?} cannot name a sample: {why}; it takes {NAME}"
            ));
        }
        self.known.insert(name.into(), Ok(Arc::new(s)));
        Ok(())
    }

    /// The recording, or what is wrong and what would do.
    pub fn find(&self, name: &str) -> Result<Arc<Sample>, (String, String)> {
        match self.known.get(name) {
            Some(Ok(s)) => return Ok(s.clone()),
            Some(Err(e)) => {
                return Err((
                    format!("\"{name}\": {e}"),
                    "a mono or stereo WAV file of 16, 24 or 32-bit integers or 32-bit floats"
                        .into(),
                ))
            }
            None => {}
        }
        let mut names: Vec<&str> = match &self.there {
            Some(t) => t.usable.iter().map(String::as_str).collect(),
            None => self.known.keys().map(String::as_str).collect(),
        };
        if names.is_empty() && self.there.is_none() {
            return Err((
                format!("there is no sample \"{name}\": no folder of samples was given"),
                "the option --samples DIR of the command line or the server, or Registry::add_sample".into(),
            ));
        }
        let hint = crate::issue::closest(name, names.iter().copied())
            .map_or(String::new(), |c| format!("; did you mean {c}?"));
        let more = names.len().saturating_sub(LISTED);
        names.truncate(LISTED);
        let mut allowed = names.join(", ");
        if more > 0 {
            allowed += &format!(" and {more} more");
        } else if allowed.is_empty() {
            allowed = "a WAV file in the folder of samples, which has none".into();
        }
        for (k, (name, why)) in self.there.iter().flat_map(|t| &t.refused).enumerate() {
            if k == LISTED {
                allowed += "; and more that cannot be used";
                break;
            }
            allowed += &format!("; not {name:?}: {why}");
        }
        Err((format!("there is no sample \"{name}\"{hint}"), allowed))
    }

    /// Reads those of `names` that are in a folder, in place of what was read
    /// before.
    fn read(&mut self, dir: &Path, names: BTreeSet<&str>) -> Result<(), String> {
        *self = Samples::default();
        self.there = Some(names_in(dir)?);
        let mut room = MOST_BYTES;
        for name in names.into_iter().filter(|n| fault(n).is_none()) {
            let found = match open(&dir.join(name)) {
                Ok(None) => continue,
                Ok(Some(mut f)) => read_wav(&mut f, room),
                Err(e) => Err(e),
            };
            if let Ok(s) = &found {
                room -= s.bytes();
            }
            self.known.insert(name.into(), found.map(Arc::new));
        }
        Ok(())
    }
}

/// The WAV files of a folder, by name and in order. Hidden files, with a dot
/// in front, are left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names {
    /// Those a patch can name.
    pub usable: Vec<String>,
    /// Those it cannot, and why.
    pub refused: Vec<(String, String)>,
}

/// Lists the WAV files of a folder.
pub fn names_in(dir: &Path) -> Result<Names, String> {
    let mut names = Names::default();
    for f in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let Ok(f) = f else { continue };
        let name = f.file_name();
        let shown = name.to_string_lossy().into_owned();
        if shown.starts_with('.') || !shown.to_ascii_lowercase().ends_with(".wav") {
            continue;
        }
        let kind = f.file_type();
        let why = if kind.as_ref().is_ok_and(|t| t.is_symlink()) {
            Some(LINK)
        } else if !kind.is_ok_and(|t| t.is_file()) {
            Some(NO_FILE)
        } else if name.to_str().is_none() {
            Some("its name is not UTF-8")
        } else {
            fault(&shown)
        };
        match why {
            None => names.usable.push(shown),
            Some(why) => names.refused.push((shown, why.into())),
        }
    }
    names.usable.sort();
    names.refused.sort();
    Ok(names)
}

const LINK: &str = "it is a link, and links are not followed";
const NO_FILE: &str = "it is not a file";

/// Lets a pipe open without a writer; 0 where its number is not known here.
#[cfg(unix)]
const NONBLOCK: i32 = if cfg!(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)) {
    0x4
} else if cfg!(all(
    any(target_os = "linux", target_os = "android"),
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
)) {
    0o4000
} else {
    0
};

/// Opens a regular file and follows no link; `None` when there is nothing.
fn open(path: &Path) -> Result<Option<File>, String> {
    open_after(path, || {})
}

/// The same, with something that happens between the look and the opening.
fn open_after(path: &Path, between: impl FnOnce()) -> Result<Option<File>, String> {
    let failed = |e: std::io::Error| format!("it cannot be read: {e}");
    let before = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        x => x.map_err(failed)?,
    };
    if before.is_symlink() {
        return Err(LINK.into());
    }
    if !before.is_file() {
        return Err(NO_FILE.into());
    }
    between();
    let mut how = File::options();
    how.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, NONBLOCK);
    let f = how.open(path).map_err(failed)?;
    let now = f.metadata().map_err(failed)?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (before.dev(), before.ino()) == (now.dev(), now.ino())
    };
    #[cfg(not(unix))]
    let same = true;
    if !now.is_file() || !same {
        return Err("it changed while it was opened".into());
    }
    Ok(Some(f))
}

impl Registry {
    /// Gives a recording to the patches that name it, in place of one of the
    /// same name. An error says what is wrong with the name.
    pub fn add_sample(&mut self, name: &str, sample: Sample) -> Result<(), String> {
        self.samples.insert(name, sample)
    }

    /// Reads the recordings an instrument names from a folder, in place of
    /// all there were. Only plain files that stand in it are opened. A
    /// recording that is missing or broken is refused by [`crate::Plan::new`],
    /// with its place in the patch; the error here is about the folder.
    pub fn read_samples(&mut self, dir: &Path, instrument: &Instrument) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for n in instrument
            .voice_nodes
            .iter()
            .chain(&instrument.shared_nodes)
        {
            let params = self.get(&n.kind).map_or(&[][..], |d| &d.params);
            for p in params.iter().filter(|p| matches!(p.holds, Holds::Zones)) {
                let zones = n.params.get(p.id).and_then(Value::as_array);
                let named = zones
                    .into_iter()
                    .flatten()
                    .take(crate::patch::limits::ZONES);
                names.extend(named.filter_map(|z| z.get("sample")?.as_str()));
            }
        }
        self.samples.read(dir, names)
    }
}

/// Bytes of the distinct recordings and lists of partials among the settings
/// of some nodes.
pub(crate) fn bytes<'a>(settings: impl Iterator<Item = &'a Setting>) -> usize {
    let (mut seen, mut lists) = (BTreeMap::new(), 0);
    for s in settings {
        if let Setting::Zones(z) = s {
            seen.extend(z.iter().map(|z| (Arc::as_ptr(&z.sample), z.sample.bytes())));
        }
        if let Setting::Tables(t) = s {
            lists += t.iter().map(|t| t.bytes()).sum::<usize>();
        }
    }
    lists + seen.values().sum::<usize>()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn what_is_swapped_in_while_opening_is_refused() {
        let d = std::env::temp_dir().join(format!("autosynth-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        let (a, b) = (d.join("a.wav"), d.join("b"));
        for kind in ["none", "file", "link", "pipe"] {
            std::fs::write(&a, "a").unwrap();
            let _ = std::fs::remove_file(&b);
            match kind {
                "link" => std::os::unix::fs::symlink("/etc/hosts", &b).unwrap(),
                "pipe" => {
                    let made = std::process::Command::new("mkfifo").arg(&b).status();
                    assert!(made.unwrap().success());
                }
                _ => std::fs::write(&b, "b").unwrap(),
            }
            let (tx, rx) = channel();
            let (a, b) = (a.clone(), b.clone());
            std::thread::spawn(move || {
                let swap = || {
                    if kind != "none" {
                        std::fs::rename(&b, &a).unwrap();
                    }
                };
                tx.send(open_after(&a, swap).map(|f| f.is_some())).unwrap();
            });
            let got = rx.recv_timeout(Duration::from_secs(20)).expect("it hangs");
            if kind == "none" {
                assert_eq!(got, Ok(true));
            } else {
                assert_eq!(got, Err("it changed while it was opened".into()), "{kind}");
            }
            let _ = std::fs::remove_file(d.join("a.wav"));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
