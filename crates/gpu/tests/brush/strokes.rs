//! A brush's dabs on the device, held to the paint crate's CPU oracle (card rocketfactory-43): paint, erase and smudge,
//! with and without a mask, a frame of dabs at a time; the stroke written back as one undo step; and the refusals.

use rocketfactory_colour::{WorkingSpace, half};
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_gpu::{DabPass, Gpu, MOST_DABS, PaintCanvas};
use rocketfactory_paint::{Brush, Dab, Painting, Response, Sample, Stroke, Tool};
use rocketfactory_raster::{Document, F16_TOLERANCE, Format, LayerId, Mask, MaskDepth, Stack, TileSize};

/// The canvas the strokes are drawn on: across the origin, so negative places are taken too.
const REGION: Rect = Rect { x0: -24, y0: -8, x1: 136, y1: 112 };

/// A stack of tiles of 64 with a layer of noise over the region, transparent in places and past 1 in others, and a
/// layer whose mask runs from hidden to shown across it (the selection).
fn document() -> (Stack, LayerId, Mask) {
    let mut state = 0x5eed_u64;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("64"), WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "photo").expect("a layer");
    let pixels: Vec<Rgba> = (0..REGION.area())
        .map(|i| {
            let a = if i % 7 == 0 { 0.0 } else { next() };
            Rgba { r: next() * 1.4, g: next(), b: next(), a }
        })
        .collect();
    stack.write(id, REGION, &pixels).expect("written");
    let selection = stack.insert(1, "selection").expect("a layer");
    stack.add_mask(selection, MaskDepth::U16, false).expect("a mask");
    let ramp: Vec<f32> = (0..REGION.area()).map(|i| (i % 160) as f32 / 120.0).collect();
    stack.write_mask(selection, REGION, &ramp).expect("masked");
    let mask = stack.layer(selection).and_then(|l| l.mask()).expect("the mask").clone();
    (stack, id, mask)
}

/// A brush of `radius` with every dynamic on, doing `tool`: at 30, its dabs run from small ones a smudge lays in runs
/// in one workgroup to large ones it lays across many.
fn brush(tool: Tool, radius: f32) -> Brush {
    Brush {
        hardness: 0.3,
        opacity: 0.8,
        flow: 0.5,
        tilt: 0.6,
        size_by_pressure: Response::curve("size", &[(0.0, 0.2), (0.5, 0.7), (1.0, 1.0)]).expect("a curve"),
        opacity_by_pressure: Response::linear(),
        flow_by_pressure: Response::curve("flow", &[(0.0, 0.3), (1.0, 1.0)]).expect("a curve"),
        ..Brush::paint([0.9, 0.2, 1.3], radius)
    }
    .doing(tool)
}

/// A pen's path across the region in frames of four samples: curving, pressing harder and softer, leaning.
fn frames(brush: &Brush) -> Vec<Vec<Dab>> {
    let mut stroke = Stroke::new(brush.clone()).expect("a brush");
    let samples: Vec<Sample> = (0..48)
        .map(|i| {
            let t = i as f32 / 47.0;
            Sample::at(-30.0 + 170.0 * t, 50.0 + 45.0 * (t * 9.0).sin(), f64::from(i) * 4.0)
                .pressing(0.5 + 0.5 * (t * 13.0).sin())
                .leaning(40.0 * (t * 5.0).cos(), -30.0 + 60.0 * t)
        })
        .collect();
    samples.chunks(4).map(|frame| frame.iter().flat_map(|s| stroke.push(*s).expect("a sample")).collect()).collect()
}

/// A stored pixel's value, as the stack would keep it.
fn stored(p: Rgba) -> [f32; 4] {
    Format::F16.store(p).map(half::decode)
}

/// How a stroke on the device came out against the CPU's.
struct Apart {
    /// The worst channel's difference.
    worst: f32,
    /// Pixels whose stored words differ.
    differ: usize,
    /// Pixels no dab reached whose words differ from the layer's before the stroke, on either side.
    strays: usize,
    /// Dabs laid.
    dabs: usize,
}

/// The stroke on the device and on the CPU, frame by frame, and how far apart they came.
async fn run(gpu: &Gpu, pass: &DabPass, brush: &Brush, masked: bool) -> Result<Apart, String> {
    let (stack, id, mask) = document();
    let tool = brush.tool;
    let mask = masked.then_some(&mask);
    let mut painting = Painting::begin(&stack, id, brush, mask, REGION).map_err(|e| e.to_string())?;
    let mut canvas = PaintCanvas::new(gpu, pass, &stack, id, brush, mask, REGION).await.map_err(|e| e.to_string())?;
    let (mut dabs, mut reached) = (0, vec![false; REGION.area() as usize]);
    for frame in frames(brush) {
        painting.apply(&frame).map_err(|e| e.to_string())?;
        canvas.apply(gpu, pass, &frame).map_err(|e| e.to_string())?;
        dabs += frame.len();
        for area in frame.iter().map(|d| d.bounds().intersect(REGION)) {
            for y in area.y0..area.y1 {
                for x in area.x0..area.x1 {
                    reached[((y - REGION.y0) * 160 + x - REGION.x0) as usize] = true;
                }
            }
        }
    }
    let cpu = painting.pixels(REGION).map_err(|e| e.to_string())?;
    let device = canvas.read(gpu, REGION).await.map_err(|e| e.to_string())?;
    let before = stack.read(id, REGION).map_err(|e| e.to_string())?;
    let (mut worst, mut strays, mut differ) = (0.0f32, 0, 0);
    for (i, (c, g)) in cpu.iter().zip(&device).enumerate() {
        let (c, g) = (stored(*c), g.to_array());
        let off = (0..4).map(|k| (g[k] - c[k]).abs()).fold(0.0, f32::max);
        if off.is_nan() || off > F16_TOLERANCE {
            let (x, y) = (REGION.x0 + i as i32 % 160, REGION.y0 + i as i32 / 160);
            return Err(format!(
                "{tool:?}, masked {masked}: ({x}, {y}) is {off:e} off: the device {g:?}, the CPU {c:?}"
            ));
        }
        worst = worst.max(off);
        differ += usize::from(off > 0.0);
        if !reached[i] && (g != c || stored(before[i]) != c) {
            strays += 1;
        }
    }
    Ok(Apart { worst, differ, strays, dabs })
}

/// Paint, erase and smudge, each with and without a mask, held to the CPU within `F16_TOLERANCE`. The software device
/// rounds as the CPU does (llvmpipe came out equal, to the word), so there at most one pixel in a thousand may
/// differ, by a half's step at most: a device that fuses a multiply and an add may round a last bit the other way,
/// and a fault of a part in a thousand changes far more.
pub(crate) async fn strokes(gpu: &Gpu) -> Result<String, String> {
    let pass = DabPass::new(gpu).await.map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    let smudge = Tool::Smudge { strength: 0.7 };
    for (tool, radius) in [(Tool::Paint, 11.0), (Tool::Erase, 11.0), (smudge, 11.0), (smudge, 30.0)] {
        for masked in [false, true] {
            let Apart { worst, differ, strays, dabs } = run(gpu, &pass, &brush(tool, radius), masked).await?;
            if strays > 0 {
                return Err(format!("{tool:?}, masked {masked}: {strays} pixels no dab reached changed"));
            }
            let most = REGION.area() as usize / 1000;
            if gpu.software() && (worst > 1.0 / 1024.0 || differ > most) {
                return Err(format!(
                    "{tool:?}, masked {masked}: {differ} pixels differ on the software device (at most {most}), by up \
                     to {worst:e} (at most a half's step)"
                ));
            }
            let what = format!("{tool:?} of {radius}{}", if masked { " masked" } else { "" });
            found.push(format!("{what}: {dabs} dabs, {differ} pixels differing, within {worst:.1e}"));
        }
    }
    Ok(found.join("; "))
}

/// The region of the strokes coming in from outside, its edges set against the paint crate's patches of 64 as its
/// own tests set them.
const INSIDE: Rect = Rect { x0: 60, y0: 60, x1: 257, y1: 193 };

/// A smudge stroke heading `way` from 240 pixels outside `INSIDE` in, at the usual spacing and at a spacing of 2,
/// whose first dab inside reads from 120 pixels beyond the edge (the council's finding on ed20747): the device held
/// to the CPU, every stored word equal on the software device.
async fn coming_in(way: (f32, f32)) {
    let gpu = crate::gpu().await;
    let pass = DabPass::new(gpu).await.expect("the pass");
    let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("64"), WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "photo").expect("a layer");
    let around = Rect::new(-200, -200, 500, 450);
    let pixels: Vec<Rgba> = (0..around.area())
        .map(|i| {
            let v = (i % 7919) as f32 / 7919.0;
            Rgba { r: v, g: 1.0 - v, b: (i % 13) as f32 / 13.0, a: 0.5 + 0.5 * v }
        })
        .collect();
    stack.write(id, around, &pixels).expect("written");
    let depth = if way.0 != 0.0 && way.1 != 0.0 { 45.0 } else { 50.0 };
    let across = |v: f32, lo: i32, hi: i32| match v {
        v if v > 0.0 => lo as f32 + depth,
        v if v < 0.0 => hi as f32 - depth,
        _ => (lo + hi) as f32 / 2.0,
    };
    let first = (across(way.0, INSIDE.x0, INSIDE.x1), across(way.1, INSIDE.y0, INSIDE.y1));
    let unit = 1.0 / way.0.hypot(way.1);
    let (ux, uy) = (way.0 * unit, way.1 * unit);
    for spacing in [0.125, 2.0] {
        let brush =
            Brush { spacing, hardness: 0.4, ..Brush::paint([0.0; 3], 30.0) }.doing(Tool::Smudge { strength: 0.8 });
        let mut stroke = Stroke::new(brush.clone()).expect("a brush");
        let mut dabs = stroke.push(Sample::at(first.0 - 240.0 * ux, first.1 - 240.0 * uy, 0.0)).expect("outside");
        dabs.extend(stroke.push(Sample::at(first.0 + 60.0 * ux, first.1 + 60.0 * uy, 40.0)).expect("inside"));
        let mut painting = Painting::begin(&stack, id, &brush, None, INSIDE).expect("begun");
        painting.apply(&dabs).expect("applied");
        let mut canvas = PaintCanvas::new(gpu, &pass, &stack, id, &brush, None, INSIDE).await.expect("made");
        canvas.apply(gpu, &pass, &dabs).expect("applied");
        let cpu = painting.pixels(INSIDE).expect("shown");
        let device = canvas.read(gpu, INSIDE).await.expect("read");
        let (mut worst, mut differ) = (0.0f32, 0);
        for (c, g) in cpu.iter().zip(&device) {
            let (c, g) = (stored(*c), g.to_array());
            let off = (0..4).map(|k| (g[k] - c[k]).abs()).fold(0.0, f32::max);
            worst = if off.is_nan() { f32::INFINITY } else { worst.max(off) };
            differ += usize::from(off > 0.0);
        }
        assert!(worst <= F16_TOLERANCE, "spacing {spacing}, coming in {way:?}: {worst:e} from the CPU");
        if gpu.software() {
            assert_eq!(
                differ, 0,
                "spacing {spacing}, coming in {way:?}: {differ} pixels differ on the software device"
            );
        }
    }
}

crate::browser::tests! {
    /// A frame at a time paints what one submission of every dab does.
    async fn a_frame_at_a_time_paints_what_one_submission_of_every_dab_does() {
        let gpu = crate::gpu().await;
        let pass = DabPass::new(gpu).await.expect("the pass");
        let (stack, id, mask) = document();
        for (tool, radius) in [(Tool::Paint, 11.0), (Tool::Smudge { strength: 0.9 }, 30.0)] {
            let brush = brush(tool, radius);
            let frames = frames(&brush);
            let all: Vec<Dab> = frames.concat();
            let mut framed = PaintCanvas::new(gpu, &pass, &stack, id, &brush, Some(&mask), REGION).await.expect("made");
            for frame in &frames {
                framed.apply(gpu, &pass, frame).expect("applied");
            }
            let mut whole = PaintCanvas::new(gpu, &pass, &stack, id, &brush, Some(&mask), REGION).await.expect("made");
            whole.apply(gpu, &pass, &all).expect("applied");
            framed.finish(gpu).await.expect("finished");
            let (a, b) = (framed.read(gpu, REGION).await, whole.read(gpu, REGION).await);
            assert_eq!(a.expect("read"), b.expect("read"), "{tool:?}");
            assert_eq!(framed.touched(), whole.touched());
        }
        String::new()
    }

    /// A stroke on the device is written back as one undo step as the cpus is.
    async fn a_stroke_on_the_device_is_written_back_as_one_undo_step_as_the_cpus_is() {
        let gpu = crate::gpu().await;
        let pass = DabPass::new(gpu).await.expect("the pass");
        let (stack, id, _) = document();
        let brush = brush(Tool::Paint, 11.0);
        let mut canvas = PaintCanvas::new(gpu, &pass, &stack, id, &brush, None, REGION).await.expect("made");
        let mut painting = Painting::begin(&stack, id, &brush, None, REGION).expect("begun");
        for frame in frames(&brush) {
            canvas.apply(gpu, &pass, &frame).expect("applied");
            painting.apply(&frame).expect("applied");
        }
        let (mut on_device, mut on_cpu) = (Document::new(stack.clone()), Document::new(stack.clone()));
        let written = canvas.commit(gpu, &mut on_device, "Brush").await.expect("committed");
        assert_eq!(written, painting.commit(&mut on_cpu, "Brush").expect("committed"));
        assert_eq!(on_device.undo_labels().count(), 1);
        let (a, b) = (on_device.stack().read(id, REGION).expect("read"), on_cpu.stack().read(id, REGION).expect("read"));
        let worst = a
            .iter()
            .zip(&b)
            .flat_map(|(p, q)| (0..4).map(|k| (p.to_array()[k] - q.to_array()[k]).abs()))
            .fold(0.0, f32::max);
        assert!(worst <= F16_TOLERANCE, "{worst}");
        on_device.undo().expect("undone");
        assert!(on_device.stack() == &stack);
        String::new()
    }

    /// A canvas too large a layer held by a lock or too many dabs is refused before anything is made.
    async fn a_canvas_too_large_a_layer_held_by_a_lock_or_too_many_dabs_is_refused_before_anything_is_made() {
        let gpu = crate::gpu().await;
        let pass = DabPass::new(gpu).await.expect("the pass");
        let (mut stack, id, _) = document();
        let brush = brush(Tool::Paint, 11.0);
        let large = Rect::new(0, 0, 4096, 4096);
        let refused = PaintCanvas::new(gpu, &pass, &stack, id, &brush, None, large).await.expect_err("too large");
        assert_eq!(refused.code(), "too_large", "{refused}");
        stack.set_locked(id, true).expect("locked");
        let refused = PaintCanvas::new(gpu, &pass, &stack, id, &brush, None, REGION).await.expect_err("locked");
        assert_eq!(refused.code(), "paint_refused");
        assert!(refused.to_string().contains("locked"), "{refused}");
        stack.set_locked(id, false).expect("unlocked");
        let mut canvas = PaintCanvas::new(gpu, &pass, &stack, id, &brush, None, REGION).await.expect("made");
        let many = vec![Dab::new((0.0, 0.0), 1.0, 1.0, 0.0, 0.0, 1.0, 1.0); MOST_DABS + 1];
        assert_eq!(canvas.apply(gpu, &pass, &many).expect_err("too many").code(), "too_large");
        assert_eq!(canvas.touched(), Rect::EMPTY);
        String::new()
    }

    /// A smudge coming in across the left side is the cpus on the device.
    async fn a_smudge_coming_in_across_the_left_side_is_the_cpus_on_the_device() {
        coming_in((1.0, 0.0)).await;
        String::new()
    }

    /// A smudge coming in across the right side is the cpus on the device.
    async fn a_smudge_coming_in_across_the_right_side_is_the_cpus_on_the_device() {
        coming_in((-1.0, 0.0)).await;
        String::new()
    }

    /// A smudge coming in across the top is the cpus on the device.
    async fn a_smudge_coming_in_across_the_top_is_the_cpus_on_the_device() {
        coming_in((0.0, 1.0)).await;
        String::new()
    }

    /// A smudge coming in across the bottom is the cpus on the device.
    async fn a_smudge_coming_in_across_the_bottom_is_the_cpus_on_the_device() {
        coming_in((0.0, -1.0)).await;
        String::new()
    }

    /// A smudge coming in across the top left corner is the cpus on the device.
    async fn a_smudge_coming_in_across_the_top_left_corner_is_the_cpus_on_the_device() {
        coming_in((1.0, 1.0)).await;
        String::new()
    }

    /// A smudge coming in across the top right corner is the cpus on the device.
    async fn a_smudge_coming_in_across_the_top_right_corner_is_the_cpus_on_the_device() {
        coming_in((-1.0, 1.0)).await;
        String::new()
    }

    /// A smudge coming in across the bottom left corner is the cpus on the device.
    async fn a_smudge_coming_in_across_the_bottom_left_corner_is_the_cpus_on_the_device() {
        coming_in((1.0, -1.0)).await;
        String::new()
    }

    /// A smudge coming in across the bottom right corner is the cpus on the device.
    async fn a_smudge_coming_in_across_the_bottom_right_corner_is_the_cpus_on_the_device() {
        coming_in((-1.0, -1.0)).await;
        String::new()
    }
}
