use super::blend;
use crate::convolve::Convolver;
use crate::dsp::{db, fft, mix64, prewarp, random_at, Delay, Svf};
use crate::registry::*;
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

/// The speed of sound, in m/s.
const SOUND: f64 = 343.0;
/// How high the source and the receivers stand, in m.
const SOURCE: f64 = 1.5;
const EARS: f64 = 1.2;
/// The least distance of a receiver from a wall and from the source, in m.
const NEAR: f64 = 0.1;
/// The slowest decay of a band, in seconds.
const SLOWEST: f64 = 8.0;
/// `ln(10^6)`: 60 dB of power.
const DB60: f64 = 13.815_510_557_964_274;
/// How many decays the tail is given, and the part of it that fades out.
const TAIL: f64 = 1.2;
const FADE: f64 = 0.1;
/// Reflections that have come when the tail begins to take over, and how much
/// later it has.
const BEGIN: f64 = 100.0;
const TAKES: f64 = 1.5;
/// Between these frequencies the walls go over from one band to the next.
const LOW: (f64, f64) = (125.0, 500.0);
const HIGH: (f64, f64) = (2000.0, 8000.0);
/// The tails are the same in every patch.
const KEY: u64 = 0x726f_6f6d;

/// A box, what stands in it and what its walls leave of a reflection.
struct Shape {
    size: [f64; 3],
    source: [f64; 3],
    ears: [[f64; 3]; 2],
    /// Natural logarithm of the gain of one reflection: lows, mids, highs.
    wall: [f64; 3],
    direct: bool,
}

impl Shape {
    fn new(number: impl Fn(&str) -> f64, direct: bool) -> Self {
        let size = ["width_m", "depth_m", "height_m"].map(&number);
        let volume: f64 = size.iter().product();
        let [w, d, h] = size;
        let surface = 2.0 * (w * d + w * h + d * h);
        // Eyring: the power falls by the logarithm of what a wall leaves,
        // once every 4 V / S.
        let least = DB60 / SLOWEST * 4.0 * volume / (SOUND * surface);
        let wall = ["absorb_low", "absorb_mid", "absorb_high"]
            .map(|p| -0.5 * (-(1.0 - number(p)).ln()).max(least));
        let inside = |x: f64, size: f64| x.clamp(NEAR, size - NEAR);
        let at = |x: &str, y: &str, z: f64, aside: f64| {
            [
                inside(number(x) * w + aside, w),
                inside(number(y) * d, d),
                inside(z, h),
            ]
        };
        let half = 0.5 * number("spacing_m");
        Shape {
            size,
            source: at("source_x", "source_y", SOURCE, 0.0),
            ears: [-half, half].map(|x| at("listen_x", "listen_y", EARS, x)),
            wall,
            direct,
        }
    }

    fn volume(&self) -> f64 {
        self.size.iter().product()
    }

    /// The fall of the power in a second, as a natural logarithm.
    fn fall(&self, wall: f64) -> f64 {
        let [w, d, h] = self.size;
        -2.0 * wall * SOUND * (w * d + w * h + d * h) / (2.0 * self.volume())
    }

    /// The distance to the nearer receiver, where the response begins.
    fn near(&self) -> f64 {
        let d = self.ears.map(|e| far(self.source, e));
        d[0].min(d[1])
    }

    /// Between which distances the tail takes over: not before the first
    /// reflection of every wall.
    fn over(&self) -> (f64, f64) {
        let mut from = (3.0 * BEGIN * self.volume() / (4.0 * PI)).cbrt();
        for ear in self.ears {
            for axis in 0..3 {
                for wall in [0.0, 2.0 * self.size[axis]] {
                    let mut image = self.source;
                    image[axis] = wall - image[axis];
                    from = from.max(far(image, ear));
                }
            }
        }
        (from, TAKES * from)
    }

    /// Seconds of a band of the tail, from the start of the response.
    fn length(&self, wall: f64) -> f64 {
        (self.over().1 - self.near()) / SOUND + TAIL * DB60 / self.fall(wall)
    }

    fn seconds(&self) -> f64 {
        self.wall
            .map(|w| self.length(w))
            .into_iter()
            .fold(0.0, f64::max)
    }

    /// The bands of the tail. Between two there is a slow change from one to
    /// the next.
    fn bands(&self) -> Vec<Band> {
        let mut bands: Vec<Band> = Vec::new();
        let half = |k: i32| 2f64.powf(0.5 * f64::from(k));
        let mut edges = vec![(1.0, LOW.0)];
        edges.extend((1..4).map(|k| (LOW.0 * half(k), LOW.0 * half(k))));
        edges.push((LOW.1, HIGH.0));
        edges.extend((1..4).map(|k| (HIGH.0 * half(k), HIGH.0 * half(k))));
        edges.push((HIGH.1, f64::INFINITY));
        for (from, to) in edges {
            let wall = wall_at(self.wall, from);
            match bands.last_mut() {
                Some(b) if (b.wall / wall - 1.0).abs() < 0.01 => b.to = to,
                _ => bands.push(Band { from, to, wall }),
            }
        }
        bands
    }

    /// Calls `f` with the distance to an ear and the number of reflections of
    /// every image of the source that is nearer than `most`.
    fn images(&self, ear: [f64; 3], most: f64, mut f: impl FnMut(f64, usize)) {
        // Along each axis: the square of the distance, and the reflections.
        let [x, y, z] = [0, 1, 2].map(|k| {
            let (size, s, e) = (self.size[k], self.source[k], ear[k]);
            let turns = (most / (2.0 * size)).ceil() as i64 + 1;
            let mut all = Vec::new();
            for i in -turns..=turns {
                for p in [0, 1] {
                    let at = 2.0 * i as f64 * size + if p == 0 { s } else { -s };
                    let bounces = (i - p).unsigned_abs() + i.unsigned_abs();
                    all.push(((at - e).powi(2), bounces as usize));
                }
            }
            all
        });
        let most = most * most;
        for (x, nx) in x {
            for (y, ny) in y.iter().filter(|y| x + y.0 < most) {
                for (z, nz) in z.iter().filter(|z| x + y + z.0 < most) {
                    f((x + y + z).sqrt(), nx + ny + nz);
                }
            }
        }
    }
}

/// Frequencies between which the walls are alike, and the logarithm of the
/// gain of one reflection.
struct Band {
    from: f64,
    to: f64,
    wall: f64,
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d: f64 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    d.sqrt().max(NEAR)
}

/// From 0 to 1 between two values, straight in the logarithm.
fn along(x: f64, (from, to): (f64, f64)) -> f64 {
    ((x / from).ln() / (to / from).ln()).clamp(0.0, 1.0)
}

/// The logarithm of the gain of a wall at a frequency.
fn wall_at(wall: [f64; 3], hz: f64) -> f64 {
    let smooth = |t: f64| (FRAC_PI_2 * t).sin().powi(2);
    let hz = hz.max(1.0);
    let [low, mid, high] = wall;
    low + (mid - low) * smooth(along(hz, LOW)) + (high - mid) * smooth(along(hz, HIGH))
}

/// What so many reflections do to a click, without ringing ahead of it: the
/// filter of least delay with the gain of the walls.
struct Walls {
    /// Logarithm of the gain, and the phase.
    log: [Vec<f64>; 2],
    /// The gain when it is the same at every frequency.
    plain: Option<f64>,
}

impl Walls {
    fn new(wall: [f64; 3], rate: f64) -> Self {
        let n = ((0.04 * rate) as usize).next_power_of_two();
        let hz = |k: usize| k.min(n - k) as f64 * rate / n as f64;
        let mut re: Vec<f64> = (0..n).map(|k| wall_at(wall, hz(k)) / n as f64).collect();
        let mut im = vec![0.0; n];
        // The cepstrum, all of it moved to after 0.
        fft(&mut re, &mut im, true);
        im.fill(0.0);
        for k in 1..n / 2 {
            re[k] *= 2.0;
            re[n - k] = 0.0;
        }
        fft(&mut re, &mut im, false);
        Walls {
            log: [re, im],
            plain: (wall[0] == wall[1] && wall[1] == wall[2]).then_some(wall[0]),
        }
    }

    fn after(&self, times: usize) -> Vec<f64> {
        let times = times as f64;
        if let Some(wall) = self.plain {
            return vec![(times * wall).exp()];
        }
        let n = self.log[0].len();
        let (mut re, mut im): (Vec<f64>, Vec<f64>) = self.log[0]
            .iter()
            .zip(&self.log[1])
            .map(|(g, p)| {
                let (s, c) = (times * p).sin_cos();
                let g = (times * g).exp() / n as f64;
                (g * c, g * s)
            })
            .unzip();
        fft(&mut re, &mut im, true);
        // What is left of it is 100 dB down.
        let all: f64 = re.iter().map(|x| x * x).sum();
        let mut rest = 0.0;
        while let Some(x) = re.last() {
            rest += x * x;
            if rest > 1e-10 * all {
                break;
            }
            re.pop();
        }
        re
    }
}

/// The left and the right response of a room. Noise leaves it as loud as it
/// came, on average over the lows, the mids and the highs.
fn response(shape: &Shape, rate: f64) -> [Vec<f64>; 2] {
    let near = shape.near();
    let (from, to) = shape.over();
    let length = (shape.seconds() * rate) as usize + 2;
    let mut out = [(); 2].map(|_| vec![0.0; length]);
    // The images hand over to the tail at a steady power.
    let handed = |r: f64| (FRAC_PI_2 * ((r - from) / (to - from)).clamp(0.0, 1.0)).sin_cos();

    // For each band the power of the images against that of an even fall.
    let bands = shape.bands();
    let mut power = [0.0; 3];
    let mut images = vec![0.0; bands.len()];
    let mut even = images.clone();

    let walls = Walls::new(shape.wall, rate);
    let mut after: Vec<Option<Vec<f64>>> = Vec::new();
    for (ear, out) in shape.ears.iter().zip(&mut out) {
        shape.images(*ear, to, |r, times| {
            let r = r.max(NEAR);
            if times == 0 {
                if shape.direct {
                    power = power.map(|p| p + 1.0 / (r * r));
                }
                return;
            }
            let (tail, own) = handed(r);
            for (p, wall) in power.iter_mut().zip(shape.wall) {
                *p += (own / r).powi(2) * (2.0 * times as f64 * wall).exp();
            }
            if tail > 0.0 {
                let gain = |wall: f64| (2.0 * times as f64 * wall).exp() / (r * r);
                let fall = |wall: f64| (-shape.fall(wall) * r / SOUND).exp() / (r * r);
                for ((i, e), b) in images.iter_mut().zip(&mut even).zip(&bands) {
                    *i += gain(b.wall);
                    *e += fall(b.wall);
                }
            }
            if after.len() <= times {
                after.resize(times + 1, None);
            }
            let click = after[times].get_or_insert_with(|| walls.after(times));
            let at = ((r - near) / SOUND * rate).round() as usize;
            for (o, c) in out[at.min(length)..].iter_mut().zip(click) {
                *o += own / r * *c;
            }
        });
    }

    // The tail: as much power a second as the images would bring.
    let dense = 4.0 * PI * SOUND / shape.volume();
    for (k, band) in bands.iter().enumerate() {
        let wall = band.wall;
        let fall = shape.fall(wall);
        let level = dense * images[k] / even[k];
        // What it adds to each side: worked out until `to`, exact from there.
        let mut added = (-fall * to / SOUND).exp() / fall;
        let step = (to - from) / SOUND / 64.0;
        for i in 0..64 {
            let t = from / SOUND + (f64::from(i) + 0.5) * step;
            added += (-fall * t).exp() * handed(t * SOUND).0.powi(2) * step;
        }
        for (p, own) in power.iter_mut().zip(shape.wall) {
            if (wall / own - 1.0).abs() < 0.01 {
                *p += 2.0 * level * added;
            }
        }
        let level = (level / rate).sqrt();
        let n = ((shape.length(wall) * rate) as usize).min(length);
        let noise = noise(&bands, k, n, rate, shape);
        for (out, noise) in out.iter_mut().zip(&noise) {
            let first = (((from - near) / SOUND * rate) as usize).min(n);
            for i in first..n {
                let t = i as f64 / rate + near / SOUND;
                let end = ((n - i) as f64 / (FADE * n as f64)).min(1.0);
                out[i] += level * (-0.5 * fall * t).exp() * handed(t * SOUND).0 * end * noise[i];
            }
        }
    }
    // Under its lowest tone a closed box only pumps, and all clicks add up.
    let longest = shape.size.iter().fold(0.0, |a: f64, x| a.max(*x));
    let g = prewarp(SOUND / (2.0 * longest), rate);
    let level = (power.iter().sum::<f64>() / 6.0).sqrt().recip();
    for (out, ear) in out.iter_mut().zip(shape.ears) {
        let mut cut = Svf::default();
        for o in out.iter_mut() {
            *o = level * cut.tick(*o, g, SQRT_2).2;
        }
        if shape.direct {
            let r = far(shape.source, ear);
            out[((r - near) / SOUND * rate).round() as usize] += level / r;
        }
    }
    out
}

/// Steady noise of power 1 in band `k` of those given, for both sides, as
/// alike as sound from all around is at two places.
fn noise(bands: &[Band], k: usize, length: usize, rate: f64, shape: &Shape) -> [Vec<f64>; 2] {
    let n = length.next_power_of_two();
    let apart = far(shape.ears[0], shape.ears[1]);
    let apart = if shape.ears[0] == shape.ears[1] {
        0.0
    } else {
        apart
    };
    let level = (n as f64).sqrt().recip();
    let mut re = vec![0.0; n];
    let mut im = vec![0.0; n];
    for i in 1..n / 2 {
        let hz = i as f64 * rate / n as f64;
        let before = k
            .checked_sub(1)
            .map_or(1.0, |j| along(hz, (bands[j].to, bands[k].from)));
        let behind = bands
            .get(k + 1)
            .map_or(0.0, |b| along(hz, (bands[k].to, b.from)));
        let gain = level * (FRAC_PI_2 * before).sin() * (FRAC_PI_2 * behind).cos();
        if gain < 1e-9 * level {
            continue;
        }
        let x = TAU * hz * apart / SOUND;
        let alike = if x > 1e-6 { x.sin() / x } else { 1.0 };
        let key = mix64(KEY + k as u64);
        let (s, c) = (PI * random_at(key, 2 * i as i64)).sin_cos();
        let (s2, c2) = (PI * random_at(key, 2 * i as i64 + 1)).sin_cos();
        let own = (1.0 - alike * alike).sqrt();
        let (l, r) = ((c, s), (alike * c + own * c2, alike * s + own * s2));
        // The left side is the real part, the right one the imaginary.
        re[i] = gain * (l.0 - r.1);
        im[i] = gain * (l.1 + r.0);
        re[n - i] = gain * (l.0 + r.1);
        im[n - i] = gain * (r.0 - l.1);
    }
    fft(&mut re, &mut im, true);
    [re, im]
}

struct Room {
    before: Delay,
    room: Convolver,
    /// Samples of the pre-delay when nothing moves it.
    wait: Option<usize>,
    p: [usize; 3],
    rate: f64,
    stereo_in: bool,
}

impl Module for Room {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.before.clear();
        self.room.clear();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [wait, level, mix] = self.p;
        let mut x = [0.0; BLOCK];
        for (i, x) in x.iter_mut().enumerate().take(io.n) {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            self.before.push(0.5 * (l + r));
            *x = match self.wait {
                Some(n) => self.before.back(n),
                None => self.before.read(io.params[wait].at(i) * 0.001 * self.rate),
            };
        }
        let (mut wl, mut wr) = ([0.0; BLOCK], [0.0; BLOCK]);
        self.room.run(&x[..io.n], [&mut wl, &mut wr]);
        for i in 0..io.n {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            let m = io.params[mix].at(i);
            let g = db(io.params[level].at(i));
            io.out.l[i] = blend(l, g * wl[i], m);
            io.out.r[i] = blend(r, g * wr[i], m);
        }
    }
}

fn shape(r: &Reach) -> Shape {
    Shape::new(|p| r.bounds(p).1, r.switch("direct"))
}

fn tail(r: &Reach) -> f64 {
    shape(r).seconds() + 0.001 * r.bounds("predelay_ms").1 + 0.001
}

pub(super) fn buffers(r: &Reach) -> f64 {
    let length = (shape(r).seconds() * r.rate) as usize + 2;
    let wait = 0.001 * r.bounds("predelay_ms").1 * r.rate;
    // Both impulse responses coexist with the convolver during construction.
    // The pair of FFT buffers used to draw them can be up to twice as long.
    Delay::memory(wait as usize + 4) + 16.0 * length as f64
}

pub(super) fn room() -> ModuleDef {
    let metres =
        |id, most, default, help| ParamDef::log(id, (1.2, most), default, "m", help).fixed();
    let place = |id, default, help| ParamDef::linear(id, (0.0, 1.0), default, "", help).fixed();
    let absorb = |id, default, help| ParamDef::linear(id, (0.02, 0.95), default, "", help).fixed();
    ModuleDef {
        id: "room",
        group: "space",
        scope: Scope::Shared,
        summary: "a box-shaped room computed from its size and walls: one source, a receiver for each side; mono in, stereo out",
        inputs: vec![PortDef::audio("in", "what the source plays; both sides are added up, so opposite ones cancel")],
        params: vec![
            metres("width_m", 50.0, 7.0, "from the left wall to the right"),
            metres("depth_m", 50.0, 9.0, "from the wall behind to the one ahead"),
            ParamDef::log("height_m", (2.0, 20.0), 3.0, "m", "floor to ceiling").fixed(),
            absorb("absorb_low", 0.15, "what each reflection loses of the power below 125 Hz; the decay is about 0.161 volume / (surface * -ln(1 - absorb)) s, at most 8, but longer, up to several times, in a long or strongly absorbing room"),
            absorb("absorb_mid", 0.2, "the same from 500 to 2000 Hz"),
            absorb("absorb_high", 0.35, "the same above 8000 Hz"),
            place("source_x", 0.3, "where the source stands, left to right; held 0.1 m off the walls"),
            place("source_y", 0.7, "the same, from behind to ahead"),
            place("listen_x", 0.5, "where the middle of the two receivers stands, left to right; with it and source_x at 0.5 the first reflections are the same on both sides"),
            place("listen_y", 0.3, "the same, from behind to ahead"),
            ParamDef::linear("spacing_m", (0.0, 3.0), 0.5, "m", "between the two receivers; 0 is mono").fixed(),
            ParamDef::switch("direct", false, "adds the way straight from the source, for a mix of 1"),
            ParamDef::linear("predelay_ms", (0.0, 250.0), 0.0, "ms", "how late the room answers; bends the pitch while it moves"),
            ParamDef::linear("level_db", (-24.0, 24.0), 0.0, "dB", "the level of the room; at 0 steady noise leaves about as loud as it came, on average over the three bands; some 3 dB off where the source and the receivers stand in the middle"),
            ParamDef::linear("mix", (0.0, 1.0), 0.25, "", "dry to wet"),
        ],
        channels: |_| 2,
        ends: Ends::After(tail),
        settles: tail,
        cost: |r| {
            let (passes, parts) = Convolver::work((shape(r).seconds() * r.rate) as usize + 2);
            20.0 + 1.2 * passes + 0.8 * parts
        },
        once: |r| {
            let shape = shape(r);
            let images = 8.0 / 3.0 * PI * shape.over().1.powi(3) / shape.volume();
            let tail: f64 = shape.bands().iter().map(|b| shape.length(b.wall)).sum();
            r.rate * (0.02 * images + 200.0 * tail)
        },
        memory: |r| Convolver::memory((shape(r).seconds() * r.rate) as usize),
        make: |s| {
            let shape = Shape::new(|p| s.number(p), s.switch("direct"));
            let [l, r] = response(&shape, s.rate);
            let most = 0.001 * s.highest("predelay_ms") * s.rate;
            let still = !s.moves("predelay_ms");
            Box::new(Room {
                before: Delay::new(most as usize + 4),
                room: if s.live {
                    Convolver::live([&l, &r])
                } else {
                    Convolver::new([&l, &r])
                },
                wait: still.then(|| (0.001 * s.number("predelay_ms") * s.rate).round() as usize),
                p: ["predelay_ms", "level_db", "mix"].map(|p| s.param(p)),
                rate: s.rate,
                stereo_in: s.inputs[0] == 2,
            })
        },
        ..ModuleDef::blank()
    }
}
