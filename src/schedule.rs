//! From notes to voices: when each voice starts, what it plays, when it is
//! silent, and which gives way when there are too many. It is decided before
//! any audio, from the times alone, so every render of a patch, a part of it
//! included, has the same voices.

use crate::compile::{NotePlan, Plan};
use crate::dsp::mix64;
use crate::patch::{Glide, Tail, VoiceMode};
use std::collections::BTreeMap;

/// How long a voice that gives way takes to fade.
pub(crate) const STEAL_SECONDS: f64 = 0.004;
/// The fade of a voice that nothing in its graph ends.
pub(crate) const GATE_FADE_SECONDS: f64 = 0.005;
/// The longest a voice sounds after its note.
pub(crate) const LONGEST_RELEASE: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NoteOn {
    pub midi: i32,
    pub velocity: f64,
    pub accent: f64,
    /// Whether the envelopes start again.
    pub retrigger: bool,
    /// Whether the pitch glides here from the note before.
    pub glide: bool,
    /// The key of the note's random stream.
    pub random: u64,
    /// Its place in [`Plan::bends`].
    pub bend: Option<usize>,
    /// How many notes on this key came before it.
    pub nth: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum What {
    On(NoteOn),
    Off,
}

/// One voice over its whole life, in frames at the engine's rate.
#[derive(Debug, Clone)]
pub(crate) struct VoicePlan {
    /// Where it starts, from the start of the performance.
    pub start: i64,
    /// What happens in it, by frames from its start.
    pub events: Vec<(i64, What)>,
    /// When it is silent, from its start.
    pub end: i64,
    /// Its last frames are faded over this many.
    pub fade: i64,
    /// The first frames are rendered but not heard (a mono voice that never
    /// pauses runs once round first), and the seam is crossed over `fade`.
    pub skip: i64,
}

impl VoicePlan {
    /// The notes that start the envelopes within its first `frames`, each
    /// with the frames until the next.
    pub fn strikes(&self, frames: i64) -> Vec<(NoteOn, i64)> {
        let mut out: Vec<(NoteOn, i64)> = Vec::new();
        let mut from = 0;
        for (at, what) in self.events.iter().take_while(|(at, _)| *at < frames) {
            if let What::On(on) = what {
                if let Some(last) = out.last_mut().filter(|_| on.retrigger) {
                    last.1 = at - from;
                }
                if out.is_empty() || on.retrigger {
                    out.push((*on, 0));
                    from = *at;
                }
            }
        }
        if let Some(last) = out.last_mut() {
            last.1 = frames - from;
        }
        out
    }
}

#[derive(Default)]
pub(crate) struct Schedule {
    pub voices: Vec<VoicePlan>,
    /// The most voices at once.
    pub most: usize,
    /// Voices that gave way.
    pub stolen: usize,
    /// Whether some voice was ended by the gate because nothing else would.
    pub gate_ended: bool,
}

struct Timed {
    start: i64,
    held: i64,
    n: NotePlan,
    random: u64,
    nth: u32,
}

/// Lays out the voices of a plan for an engine rate and a length in frames.
pub(crate) fn schedule(plan: &Plan, rate: f64, frames: i64) -> Schedule {
    let notes = timed(plan, rate, frames);
    let mut s = match plan.instrument.voice.mode {
        VoiceMode::Poly => poly(plan, &notes, rate, frames, rings_round(plan)),
        VoiceMode::Mono => mono(plan, &notes, rate, frames, rings_round(plan)),
    };
    s.voices.sort_by_key(|v| v.start);
    s
}

fn rings_round(plan: &Plan) -> bool {
    plan.performance.is_loop() && plan.instrument.tail == Tail::Ring
}

/// Seconds that each note of a plan is held: on a string no longer than to the
/// next one, and up to it when that slides.
pub(crate) fn held(plan: &Plan) -> Vec<f64> {
    let rate = 48_000.0;
    let beats = f64::from(plan.performance.total_beats());
    let frames = (beats * plan.beat() * rate).round() as i64;
    let notes = timed(plan, rate, frames);
    let (until, _) = ties(&notes, frames, rings_round(plan));
    let held = notes.iter().zip(until).enumerate().map(|(i, (n, tied))| {
        let same = |o: &&Timed| n.n.string.is_some() && o.n.string == n.n.string;
        let next = notes[i + 1..].iter().find(same).map(|o| o.start - n.start);
        tied.or(next.map(|t| t.min(n.held))).unwrap_or(n.held) as f64 / rate
    });
    held.collect()
}

pub(crate) fn note_random(seed: u64, beat: f64, midi: i32, twin: u64) -> u64 {
    let when = mix64((beat * 65536.0).round() as u64);
    mix64(seed ^ when ^ mix64((midi as u64) << 32 | twin))
}

fn timed(plan: &Plan, rate: f64, frames: i64) -> Vec<Timed> {
    let per_beat = plan.beat() * rate;
    let seed = mix64(u64::from(plan.performance.seed) ^ 0xA570_551D);
    let mut notes: Vec<Timed> = Vec::with_capacity(plan.notes.len());
    let mut struck: BTreeMap<i32, u32> = BTreeMap::new();
    for n in &plan.notes {
        let start = ((n.start * per_beat).round() as i64).min(frames - 1);
        let held = ((n.length * per_beat).round() as i64).clamp(1, frames);
        // The same note at the same time twice is told apart by its count;
        // the rest of the list does not matter.
        let twin = notes
            .iter()
            .rev()
            .take_while(|o| o.start == start)
            .filter(|o| o.n.midi == n.midi)
            .count() as u64;
        let random = note_random(seed, n.start, n.midi, twin);
        let count = struck.entry(n.midi).or_default();
        let nth = *count;
        *count += 1;
        notes.push(Timed {
            start,
            held,
            n: *n,
            random,
            nth,
        });
    }
    notes
}

/// Life of a voice in frames and the length of its last fade.
fn life(plan: &Plan, held: i64, midi: i32, rate: f64, s: &mut Schedule) -> (i64, i64) {
    let held_s = held as f64 / rate;
    let l = plan.voice_life(held_s, midi);
    let gate_fade = (GATE_FADE_SECONDS * rate) as i64;
    if l.is_finite() {
        let l = l.min(held_s + LONGEST_RELEASE);
        // Envelopes end at zero; the short fade is for a ring cut at -60 dB.
        let f = (l * rate).ceil() as i64;
        (f.max(1), (0.002 * rate) as i64)
    } else {
        s.gate_ended = true;
        (held + gate_fade, gate_fade)
    }
}

fn on(n: &Timed, retrigger: bool, glide: bool) -> What {
    What::On(NoteOn {
        midi: n.n.midi,
        velocity: n.n.velocity,
        accent: n.n.accent,
        retrigger,
        glide,
        random: n.random,
        bend: n.n.bend,
        nth: n.nth,
    })
}

/// For each note, how long the next one on its string holds it: up to its
/// start, when that slides. The first on a string slides from the last of the
/// round before; `None` for a slide with nothing before it.
fn ties(notes: &[Timed], frames: i64, round: bool) -> (Vec<Option<i64>>, Vec<bool>) {
    let mut held = vec![None; notes.len()];
    let mut tied: Vec<bool> = (notes.iter())
        .map(|n| n.n.slide && n.n.string.is_some())
        .collect();
    let mut strings: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, n) in notes.iter().enumerate() {
        if let Some(s) = n.n.string {
            strings.entry(s).or_default().push(i);
        }
    }
    for on in strings.values() {
        // A string that is never struck is, once a round.
        if !round || on.iter().all(|&i| tied[i]) {
            tied[on[0]] = false;
        }
        for (k, &i) in on.iter().enumerate() {
            let next = on[(k + 1) % on.len()];
            if tied[next] {
                let wrap = if k + 1 == on.len() { frames } else { 0 };
                held[i] = Some(notes[next].start + wrap - notes[i].start);
            }
        }
    }
    (held, tied)
}

fn poly(plan: &Plan, notes: &[Timed], rate: f64, frames: i64, round: bool) -> Schedule {
    let mut s = Schedule::default();
    let (until, tied) = ties(notes, frames, round);
    let strikes = plan.tied_strikes();
    let held: Vec<i64> = (notes.iter().zip(&until))
        .map(|(n, u)| u.map_or(n.held, |u| u.max(n.held)))
        .collect();
    let lives: Vec<(i64, i64)> = notes
        .iter()
        .zip(&held)
        .map(|(n, &held)| life(plan, held, n.n.midi, rate, &mut s))
        .collect();
    let most = plan.instrument.voice.polyphony as usize;
    let glides = plan.instrument.voice.glide_ms > 0.0;
    // In a loop the voices settle into a pattern that repeats; it is read
    // off the middle of enough rounds.
    let mut longest = lives.iter().map(|l| l.0).max().unwrap_or(0);
    if tied.contains(&true) {
        longest += frames;
    }
    let reach = if round {
        ((longest + frames - 1) / frames).clamp(1, 16)
    } else {
        0
    };
    let (rounds, kept) = (2 * reach + 1, reach);
    struct Live {
        round: i64,
        /// The note it started with.
        i: usize,
        string: Option<u32>,
        start: i64,
        off: i64,
        end: i64,
        fade: i64,
        events: Vec<(i64, What)>,
        /// When another took its place.
        cut: Option<i64>,
    }
    let mut live: Vec<Live> = Vec::new();
    let mut done: Vec<Live> = Vec::new();
    for r in 0..rounds {
        for (i, n) in notes.iter().enumerate() {
            let now = n.start + r * frames;
            let (over, on_now): (Vec<_>, Vec<_>) = live.drain(..).partition(|v| v.end <= now);
            live = on_now;
            done.extend(over);
            let same = n.n.string.and_then(|s| {
                let mut all = live.iter();
                all.position(|v| v.string == Some(s))
            });
            if let (Some(k), true) = (same, tied[i]) {
                let v = &mut live[k];
                let at = now - v.start;
                if let Some(&(t, What::Off)) = v.events.last() {
                    if t >= at {
                        v.events.pop();
                    }
                }
                v.events.push((at, on(n, false, glides)));
                v.events.push((at + held[i], What::Off));
                v.off = now + held[i];
                let (mut end, fade) = (now + lives[i].0, lives[i].1);
                if !strikes {
                    let all = v.off - v.start;
                    end = v.start + life(plan, all, n.n.midi, rate, &mut s).0;
                }
                (v.end, v.fade) = (end, fade);
                continue;
            }
            if let Some(k) = same {
                let mut v = live.remove(k);
                v.cut = Some(now - v.start);
                done.push(v);
            }
            if live.len() >= most {
                let k = (0..live.len())
                    .min_by_key(|&k| {
                        let v = &live[k];
                        if v.off <= now {
                            (0, v.off, v.start)
                        } else {
                            (1, v.start, 0)
                        }
                    })
                    .expect("a voice");
                let mut v = live.remove(k);
                if v.round == kept {
                    s.stolen += 1;
                }
                v.cut = Some(now - v.start);
                done.push(v);
            }
            live.push(Live {
                round: r,
                i,
                string: n.n.string,
                start: now,
                off: now + held[i],
                end: now + lives[i].0,
                fade: lives[i].1,
                events: vec![(0, on(n, true, false)), (held[i], What::Off)],
                cut: None,
            });
            if r == kept {
                s.most = s.most.max(live.len());
            }
        }
    }
    done.append(&mut live);
    done.retain(|v| v.round == kept);
    done.sort_by_key(|v| v.i);
    let steal = (STEAL_SECONDS * rate) as i64;
    for v in done {
        let end = v.end - v.start;
        let (end, fade) = match v.cut {
            Some(c) if c + steal < end => (c + steal, steal),
            _ => (end, v.fade),
        };
        s.voices.push(VoicePlan {
            start: notes[v.i].start,
            events: v.events,
            end,
            fade: fade.min(end),
            skip: 0,
        });
    }
    s
}

fn mono(plan: &Plan, notes: &[Timed], rate: f64, frames: i64, round: bool) -> Schedule {
    let mut s = Schedule::default();
    let voice = &plan.instrument.voice;
    let strikes = plan.tied_strikes();
    let count = notes.len();
    if count == 0 {
        return s;
    }
    s.most = 1;
    // Notes at one time cannot both sound: the last of the list, the
    // highest, is played.
    let rounds = if round { 3 } else { 1 };
    let at = |k: usize| notes[k % count].start + (k / count) as i64 * frames;
    // Whether each note continues the voice of the one before, and how.
    let mut chains: Vec<Vec<(i64, What)>> = Vec::new();
    let mut heads: Vec<usize> = Vec::new();
    let mut ends: Vec<(i64, i64)> = Vec::new();
    let mut off = i64::MIN;
    let mut end = i64::MIN;
    let mut attack = 0;
    for k in 0..rounds * count {
        let n = &notes[k % count];
        let start = at(k);
        let next = (k + 1 < rounds * count).then(|| at(k + 1));
        if next == Some(start) {
            continue;
        }
        let slid = n.n.slide && !chains.is_empty();
        let overlaps = start < off;
        let sounding = start < end || slid;
        let mut release = start + n.held;
        if let Some(next) = next {
            let after = &notes[(k + 1) % count];
            if after.n.slide {
                release = release.max(next);
            }
        }
        if sounding {
            let tied = slid || (voice.legato && overlaps);
            let glides = match voice.glide {
                _ if voice.glide_ms <= 0.0 => false,
                Glide::Slide => slid,
                Glide::Overlap => slid || overlaps,
                Glide::Always => true,
            };
            let chain = chains.last_mut().expect("a voice");
            let head = at(*heads.last().expect("a head"));
            // The note before ends where this one starts.
            if let Some(&(t, What::Off)) = chain.last() {
                if t + head >= start {
                    chain.pop();
                }
            }
            chain.push((start - head, on(n, !tied, glides)));
            chain.push((release - head, What::Off));
            if !tied || strikes {
                attack = start;
            }
        } else {
            heads.push(k);
            chains.push(vec![(0, on(n, true, false)), (release - start, What::Off)]);
            ends.push((0, 0));
            attack = start;
        }
        off = release;
        let (l, fade) = life(plan, release - attack, n.n.midi, rate, &mut s);
        end = attack + l;
        *ends.last_mut().expect("a voice") = (end - at(*heads.last().expect("a head")), fade);
    }
    if !round {
        for ((h, events), (end, fade)) in heads.iter().zip(chains).zip(ends) {
            s.voices.push(VoicePlan {
                start: at(*h),
                events,
                end,
                fade: fade.min(end),
                skip: 0,
            });
        }
        return s;
    }
    // A pause anywhere in the second round: the voices that start in it are
    // one whole round.
    let second: Vec<usize> = (0..heads.len())
        .filter(|&c| (count..2 * count).contains(&heads[c]))
        .collect();
    if second.is_empty() {
        let head = at(heads[0]);
        let fade = (0.005 * rate) as i64;
        let mut events = chains.swap_remove(0);
        let end = 2 * frames + fade.min(frames / 2);
        events.retain(|(t, _)| *t < end);
        s.voices.push(VoicePlan {
            start: head,
            events,
            end,
            fade: fade.min(frames / 2),
            skip: frames,
        });
        return s;
    }
    for c in second {
        let events = std::mem::take(&mut chains[c]);
        let (end, fade) = ends[c];
        s.voices.push(VoicePlan {
            start: at(heads[c]) - frames,
            events,
            end,
            fade: fade.min(end),
            skip: 0,
        });
    }
    s
}
