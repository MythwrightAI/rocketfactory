//! rocketfactory-16: how working colours outside 0..1 reach the display-p3 canvas through the display table.
//!
//! Four ways, each run on two test images and on random colours, against the exact transform they stand for:
//!
//! - `clip`: the table as colour M1 left it, the working value held to 0..1 before the lookup.
//! - `reach`: one 45³ table whose domain is the smallest box holding both the working cube and the canvas's gamut,
//!   its nodes spaced by the sRGB curve made odd (`sign(x)·srgb(|x|)`); what the canvas cannot show it clips.
//! - `two`: the 0..1 table kept for colours inside the cube, and the `reach` table for those outside it.
//! - `compress`: the exact transform, then a hue-keeping shoulder for highlights and a gamut compression toward the
//!   neutral axis, as a view transform would (ACES's reference gamut compression, in the canvas's linear RGB).
//!
//! Writes `out/metrics.json`, the canvas's profile `out/canvas.icc`, and for each image and way the canvas's values
//! (`<image>-<way>.rgb16`, 16-bit big-endian RGB) and an error map (`<image>-<way>-error.rgb8`, sRGB).
//! `page.py` makes the PNGs and the page from them. Run from this folder: `cargo run --release --offline`.

use std::fmt::Write as _;
use std::fs;

use rocketfactory_colour::{DisplayLut, Intent, Lab, Profile, Transform, TransformOptions, WorkingSpace, delta_e_2000};
use rocketfactory_core::{linear_to_srgb, srgb_to_linear};

const WIDTH: usize = 480;
const HEIGHT: usize = 240;

fn enc(x: f32) -> f32 {
    x.signum() * linear_to_srgb(x.abs())
}

fn dec(u: f32) -> f32 {
    u.signum() * srgb_to_linear(u.abs())
}

/// A table over a box of the working space, in encoded values `lo..hi` per axis.
struct Lut {
    n: usize,
    lo: [f32; 3],
    hi: [f32; 3],
    nodes: Vec<[f32; 3]>,
}

impl Lut {
    fn new(transform: &Transform, n: usize, lo: [f32; 3], hi: [f32; 3]) -> Self {
        let at = |k: usize, i: usize| dec(lo[k] + (hi[k] - lo[k]) * i as f32 / (n - 1) as f32);
        let mut points = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    points.push([at(0, r), at(1, g), at(2, b)]);
                }
            }
        }
        let mut nodes = vec![[0.0; 3]; points.len()];
        transform.apply_rgb_f32(&points, &mut nodes).expect("the transform runs");
        Self { n, lo, hi, nodes }
    }

    fn sample(&self, x: [f32; 3]) -> [f32; 3] {
        let last = (self.n - 1) as f32;
        let (mut base, mut t) = ([0usize; 3], [0.0f32; 3]);
        for k in 0..3 {
            let u = enc(x[k]).clamp(self.lo[k], self.hi[k]);
            let position = (u - self.lo[k]) / (self.hi[k] - self.lo[k]) * last;
            let i = (position.floor() as usize).min(self.n - 2);
            base[k] = i;
            t[k] = position - i as f32;
        }
        let mut out = [0.0f32; 3];
        for corner in 0..8 {
            let pick = |k: usize| (corner >> k) & 1;
            let weight: f32 = (0..3).map(|k| if pick(k) == 1 { t[k] } else { 1.0 - t[k] }).product();
            let (r, g, b) = (base[0] + pick(0), base[1] + pick(1), base[2] + pick(2));
            let node = self.nodes[r + g * self.n + b * self.n * self.n];
            for c in 0..3 {
                out[c] += weight * node[c];
            }
        }
        out
    }
}

/// ACES's reference gamut compression on one distance: identity below `threshold`, and `limit` brought to 1.
fn compress_distance(d: f32, threshold: f32, limit: f32) -> f32 {
    let power = 1.2f32;
    if d < threshold {
        return d;
    }
    let scale = (limit - threshold) / (((1.0 - threshold) / (limit - threshold)).powf(-power) - 1.0).powf(1.0 / power);
    let x = (d - threshold) / scale;
    threshold + scale * x / (1.0 + x.powf(power)).powf(1.0 / power)
}

/// The compressing view, in the canvas's linear RGB: a shoulder on the brightest channel from 0.8, ratios kept, then
/// each channel's distance from the neutral axis compressed from 0.8, `limits` brought to the gamut's edge.
fn compress(linear: [f32; 3], limits: [f32; 3]) -> [f32; 3] {
    let mut rgb = linear;
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let knee = 0.8f32;
    if peak > knee {
        let shoulder = knee + (1.0 - knee) * ((peak - knee) / (1.0 - knee)).tanh();
        rgb = rgb.map(|c| c * shoulder / peak);
    }
    let achromatic = rgb[0].max(rgb[1]).max(rgb[2]);
    if achromatic <= 0.0 {
        return [0.0; 3];
    }
    for k in 0..3 {
        let distance = (achromatic - rgb[k]) / achromatic;
        rgb[k] = achromatic - compress_distance(distance, 0.8, limits[k]) * achromatic;
    }
    rgb
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h / 60.0).rem_euclid(6.0);
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

fn hue_degrees(lab: Lab) -> f64 {
    lab.b.atan2(lab.a).to_degrees()
}

fn hue_difference(a: Lab, b: Lab) -> f64 {
    let d = (hue_degrees(a) - hue_degrees(b)).rem_euclid(360.0);
    d.min(360.0 - d)
}

fn chroma(lab: Lab) -> f64 {
    lab.a.hypot(lab.b)
}

/// The test images, as working (linear sRGB) colours.
fn images() -> Vec<(&'static str, Vec<[f32; 3]>)> {
    let to_working = WorkingSpace::Rec2020.conversion_to(WorkingSpace::LinearSrgb);
    let mut sweep = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let hue = 360.0 * x as f32 / WIDTH as f32;
            let saturation = y as f32 / (HEIGHT - 1) as f32;
            sweep.push(to_working.rgb(hsv(hue, saturation, 0.85)));
        }
    }
    let p3_red = WorkingSpace::DisplayP3.conversion_to(WorkingSpace::LinearSrgb).rgb([0.55, 0.0, 0.0]);
    let bands: [[f32; 3]; 8] = [
        [0.18, 0.18, 0.18],
        [0.45, 0.28, 0.2],
        [0.15, 0.3, 0.6],
        [0.8, 0.3, 0.02],
        [0.1, 0.4, 0.05],
        [0.6, 0.02, 0.02],
        p3_red,
        [0.02, 0.4, 0.5],
    ];
    let mut ramp = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        let band = bands[y * bands.len() / HEIGHT];
        for x in 0..WIDTH {
            let stops = -4.0 + 8.0 * x as f32 / (WIDTH - 1) as f32;
            ramp.push(band.map(|c| c * stops.exp2()));
        }
    }
    vec![("sweep", sweep), ("exposure", ramp)]
}

/// The same spread of colours colour M1's tests use: uniform, and cubed for the shadows.
fn cube_samples(count: usize) -> Vec<[f32; 3]> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    (0..count)
        .map(|i| {
            let rgb = [next(), next(), next()];
            if i % 2 == 0 { rgb.map(|x| x * x * x) } else { rgb }
        })
        .collect()
}

fn run(transform: &Transform, colours: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0; 3]; colours.len()];
    transform.apply_rgb_f32(colours, &mut out).expect("the transform runs");
    out
}

/// What the canvas shows of an encoded value: each channel held to 0..1, as a canvas holds it.
fn shown_lab(encoded: [f32; 3]) -> Lab {
    let linear = encoded.map(|c| f64::from(srgb_to_linear(c.clamp(0.0, 1.0))));
    WorkingSpace::DisplayP3.lab_f64(linear)
}

fn in_canvas(encoded: [f32; 3]) -> bool {
    encoded.iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c))
}

#[derive(Default)]
struct Stats {
    count: usize,
    worst: f64,
    sum: f64,
    over_one: usize,
    hue_sum: f64,
}

impl Stats {
    fn add(&mut self, difference: f64, hue: f64) {
        self.count += 1;
        self.worst = self.worst.max(difference);
        self.sum += difference;
        self.hue_sum += hue;
        if difference > 1.0 {
            self.over_one += 1;
        }
    }

    fn json(&self) -> String {
        let n = self.count.max(1) as f64;
        format!(
            r#"{{"count":{},"worst":{:.4},"mean":{:.4},"over_one":{},"mean_hue_shift":{:.3}}}"#,
            self.count,
            self.worst,
            self.sum / n,
            self.over_one,
            self.hue_sum / n
        )
    }
}

fn main() {
    let working = Profile::working_linear_srgb();
    let canvas = Profile::display_p3_canvas();
    let options = TransformOptions::default();
    let forward = Transform::new(&working, &canvas, options).expect("working to canvas");
    let back = Transform::new(&canvas, &working, options).expect("canvas to working");

    // The box: the working cube and the canvas's gamut (its cube's corners, taken back to the working space).
    let corners: Vec<[f32; 3]> =
        (0..8).map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32]).collect();
    let (mut lo, mut hi) = ([0.0f32; 3], [1.0f32; 3]);
    for corner in run(&back, &corners) {
        for k in 0..3 {
            lo[k] = lo[k].min(corner[k]);
            hi[k] = hi[k].max(corner[k]);
        }
    }
    let (lo_encoded, hi_encoded) = (lo.map(enc), hi.map(enc));

    let clip = Lut::new(&forward, 33, [0.0; 3], [1.0; 3]);
    let reach = Lut::new(&forward, 33, lo_encoded, hi_encoded);
    let reach_45 = Lut::new(&forward, 45, lo_encoded, hi_encoded);
    // The table the colour crate builds is `reach`: its domain and its lookup are this trial's 45³ one's.
    let crate_table = DisplayLut::display_p3(&working, options);
    assert_eq!(crate_table.encoded_domain(), [lo_encoded, hi_encoded], "the crate's box is the trial's");
    let built = |x: [f32; 3]| {
        let s = crate_table.sample(x);
        let ours = reach_45.sample(x).map(|c| c.clamp(0.0, 1.0));
        assert!((0..3).all(|k| (s[k] - ours[k]).abs() <= 1e-5), "{x:?}: crate {s:?}, trial {ours:?}");
        [s[0], s[1], s[2]]
    };

    // The compression's limits: how far from the neutral axis Rec.2020's gamut reaches in the canvas, per channel.
    let to_p3 = WorkingSpace::Rec2020.conversion_to(WorkingSpace::DisplayP3);
    let mut limits = [1.0f32; 3];
    for i in 1..7 {
        let rgb = to_p3.rgb([(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32]);
        let peak = rgb[0].max(rgb[1]).max(rgb[2]);
        for k in 0..3 {
            limits[k] = limits[k].max((peak - rgb[k]) / peak);
        }
    }

    let ways: [(&str, &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3]); 4] = [
        ("clip", &|x, _| clip.sample(x.map(|c| c.clamp(0.0, 1.0)))),
        ("reach", &|x, _| built(x)),
        ("two", &|x, _| if x.iter().all(|c| (0.0..=1.0).contains(c)) { clip.sample(x) } else { reach.sample(x) }),
        ("compress", &|_, exact: [f32; 3]| {
            compress(exact.map(srgb_to_linear), limits).map(|c| linear_to_srgb(c.max(0.0)))
        }),
    ];

    fs::create_dir_all("out").expect("out/");
    fs::write("out/canvas.icc", canvas.bytes()).expect("canvas.icc");
    let mut json = String::from("{");
    write!(json, r#""domain":{{"lo":{lo:?},"hi":{hi:?},"lo_encoded":{lo_encoded:?},"hi_encoded":{hi_encoded:?}}},"#)
        .unwrap();
    write!(json, r#""compress_limits":{limits:?},"images":{{"#).unwrap();
    for (index, (name, colours)) in images().iter().enumerate() {
        let exact = run(&forward, colours);
        let truth: Vec<Lab> = colours.iter().map(|c| WorkingSpace::LinearSrgb.lab_f64(c.map(f64::from))).collect();
        let canvas_share = exact.iter().filter(|e| in_canvas(**e)).count();
        let srgb_share = colours.iter().filter(|c| c.iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v))).count();
        if index > 0 {
            json.push(',');
        }
        write!(
            json,
            r#""{name}":{{"pixels":{},"in_srgb":{srgb_share},"in_canvas":{canvas_share},"ways":{{"#,
            colours.len()
        )
        .unwrap();
        let mut regions = Vec::with_capacity(colours.len());
        for (c, e) in colours.iter().zip(&exact) {
            let inside_srgb = c.iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v));
            regions.push(if inside_srgb {
                0u8
            } else if in_canvas(*e) {
                1
            } else {
                2
            });
        }
        fs::write(format!("out/{name}-regions.u8"), &regions).expect("regions");
        for (w, (way, f)) in ways.iter().enumerate() {
            let (mut inside, mut outside, mut p3_only) = (Stats::default(), Stats::default(), Stats::default());
            let mut raw = Vec::with_capacity(colours.len() * 6);
            let mut error = Vec::with_capacity(colours.len() * 3);
            for (i, (c, e)) in colours.iter().zip(&exact).enumerate() {
                let shown = f(*c, *e);
                for v in shown {
                    raw.extend_from_slice(&((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes());
                }
                let lab = shown_lab(shown);
                let difference = delta_e_2000(lab, truth[i]);
                let hue = if chroma(truth[i]) > 2.0 { hue_difference(lab, truth[i]) } else { 0.0 };
                if regions[i] == 2 {
                    outside.add(difference, hue)
                } else {
                    inside.add(difference, hue)
                }
                if regions[i] == 1 {
                    p3_only.add(difference, hue);
                }
                // The error map: grey where the canvas shows the colour within ΔE2000 1, red as it strays further
                // (full at 10), and for what the canvas cannot show, blue as its hue strays (full at 20°).
                let grey = 200u8;
                error.extend_from_slice(&if regions[i] == 2 {
                    let k = (hue / 20.0).min(1.0);
                    [(60.0 * (1.0 - k)) as u8, (60.0 * (1.0 - k) + 40.0 * k) as u8, (60.0 + 195.0 * k) as u8]
                } else if difference <= 1.0 {
                    [grey, grey, grey]
                } else {
                    let k = ((difference - 1.0) / 9.0).min(1.0);
                    [(200.0 + 55.0 * k) as u8, (200.0 * (1.0 - k)) as u8, (200.0 * (1.0 - k)) as u8]
                });
            }
            fs::write(format!("out/{name}-{way}.rgb16"), raw).expect("rgb16");
            fs::write(format!("out/{name}-{way}-error.rgb8"), error).expect("error map");
            if w > 0 {
                json.push(',');
            }
            write!(
                json,
                r#""{way}":{{"in_canvas":{},"p3_beyond_srgb":{},"beyond_canvas":{}}}"#,
                inside.json(),
                p3_only.json(),
                outside.json()
            )
            .unwrap();
        }
        json.push_str("}}");
    }
    json.push_str("},\"precision\":{");

    // Each table against the transform it samples: random colours in the working cube, and in the canvas's gamut.
    let probe = |encoded: [f32; 3]| shown_lab(encoded);
    let cube = cube_samples(200_000);
    let p3: Vec<[f32; 3]> = run(&back, &cube_samples(200_000));
    let tables: [(&str, &dyn Fn([f32; 3]) -> [f32; 3]); 4] = [
        ("clip", &|x| clip.sample(x.map(|c| c.clamp(0.0, 1.0)))),
        ("reach_33", &|x| reach.sample(x)),
        ("reach_45", &|x| reach_45.sample(x)),
        ("two", &|x| if x.iter().all(|c| (0.0..=1.0).contains(c)) { clip.sample(x) } else { reach.sample(x) }),
    ];
    for (t, (name, f)) in tables.iter().enumerate() {
        if t > 0 {
            json.push(',');
        }
        write!(json, r#""{name}":{{"#).unwrap();
        for (s, (set, colours)) in [("cube", &cube), ("canvas_gamut", &p3)].iter().enumerate() {
            let exact = run(&forward, colours);
            let mut stats = Stats::default();
            let mut all: Vec<f64> = Vec::with_capacity(colours.len());
            let mut worst_at = ([0.0f32; 3], 0.0f64);
            for (c, e) in colours.iter().zip(&exact) {
                let difference = delta_e_2000(probe(f(*c)), probe(*e));
                if difference > worst_at.1 {
                    worst_at = (*c, difference);
                }
                stats.add(difference, 0.0);
                all.push(difference);
            }
            all.sort_by(f64::total_cmp);
            let p99 = all[all.len() * 99 / 100];
            eprintln!(
                "{name} {set}: worst {:.4} at working {:?}, canvas {:?}",
                worst_at.1,
                worst_at.0,
                run(&forward, &[worst_at.0])[0]
            );
            if s > 0 {
                json.push(',');
            }
            write!(json, r#""{set}":{{"stats":{},"p99":{p99:.4}}}"#, stats.json()).unwrap();
        }
        json.push('}');
    }
    json.push_str("}}");
    sizes(&forward, &back, lo_encoded, hi_encoded, &cube, &p3);
    fs::write("out/metrics.json", &json).expect("metrics");
    println!("{json}");
}

/// Each size of table over the box, against the plain display and the soft proof: worst and mean ΔE2000.
fn sizes(forward: &Transform, back: &Transform, lo: [f32; 3], hi: [f32; 3], cube: &[[f32; 3]], p3: &[[f32; 3]]) {
    let _ = back;
    let working = Profile::working_linear_srgb();
    let canvas = Profile::display_p3_canvas();
    let press = Profile::synthetic_press();
    let proof =
        Transform::proofing(&working, &canvas, &press, TransformOptions::default(), Intent::AbsoluteColorimetric, None)
            .expect("proof");
    for (what, transform) in [("display", forward), ("proof", &proof)] {
        let exact_cube = run(transform, cube);
        let exact_p3 = run(transform, p3);
        for (label, n, l, h) in [
            ("clip", 33, [0.0; 3], [1.0; 3]),
            ("reach", 33, lo, hi),
            ("reach", 41, lo, hi),
            ("reach", 45, lo, hi),
            ("reach", 49, lo, hi),
            ("reach", 53, lo, hi),
        ] {
            let lut = Lut::new(transform, n, l, h);
            let mut line = format!("{what} {label} {n}:");
            for (set, colours, exact) in [("cube", cube, &exact_cube), ("canvas", p3, &exact_p3)] {
                let mut stats = Stats::default();
                for (c, e) in colours.iter().zip(exact.iter()) {
                    stats.add(delta_e_2000(shown_lab(lut.sample(*c)), shown_lab(*e)), 0.0);
                }
                line += &format!(" {set} worst {:.3} mean {:.4};", stats.worst, stats.sum / stats.count as f64);
            }
            eprintln!("{line}");
        }
    }
}
