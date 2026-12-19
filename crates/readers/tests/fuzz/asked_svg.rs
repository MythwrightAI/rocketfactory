//! What a drawing read from a file is asked once it is let in: drawn into a small canvas under tight limits, written again
//! and read back the same, each of its paths measured, each stroke made, every number in it a number. Each gives what it
//! should or is refused in a sentence.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect};
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_readers::svg::{Svg, SvgLimits, read as read_drawing};
use rocketfactory_vector::{Affine, DEFAULT_TOLERANCE, Drawing, Item, MOST_DEPTH, Shape};

/// What is wrong with what `svg` answers, if anything is; under `limits`, which it was read under.
pub(crate) fn asked(svg: &Svg, limits: &SvgLimits) -> Option<String> {
    let mut shapes = Vec::new();
    open(&svg.drawing.items, &mut shapes);
    if shapes.len() as u64 > limits.elements {
        return Some(format!("{} shapes, past the {} allowed", shapes.len(), limits.elements));
    }
    // Every group is one a renderer and a writer take.
    let deep = depth(&svg.drawing.items);
    if deep > MOST_DEPTH {
        return Some(format!("groups {deep} deep, past the {MOST_DEPTH} a renderer takes"));
    }
    let (width, height) = svg.drawing.size;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return Some(format!("a size of {width} by {height}"));
    }
    let mut segments = 0u64;
    for shape in &shapes {
        let t = shape.transform;
        if ![t.xx, t.xy, t.yx, t.yy, t.x0, t.y0].iter().all(|v| v.is_finite()) {
            return Some(format!("a transform of {t:?}"));
        }
        if !(0.0..=1.0).contains(&shape.opacity) {
            return Some(format!("an opacity of {}", shape.opacity));
        }
        let colours = shape.fill.iter().map(|fill| fill.colour).chain(shape.stroke.iter().map(|(_, colour)| *colour));
        if let Some(colour) = colours.into_iter().find(|c| ![c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite())) {
            return Some(format!("a colour of {colour:?}"));
        }
        segments += shape.path.contours().iter().map(|c| c.segments().len() as u64 + 1).sum::<u64>();
        if let Some((stroke, _)) = &shape.stroke {
            segments += stroke.dashes.len() as u64;
            let numbers = [stroke.width, stroke.dash_offset].into_iter().chain(stroke.dashes.iter().copied());
            if numbers.into_iter().any(|v| !v.is_finite()) || stroke.width < 0.0 {
                return Some(format!("a stroke of {stroke:?}"));
            }
            // Made at a tolerance of a 256th of its size, so that it is quick: made, or refused in a sentence.
            let size = shape.path.bounds().map_or(0.0, |b| b.width() + b.height()) + stroke.width;
            if let Err(error) = shape.path.stroked(stroke, (size / 256.0).max(DEFAULT_TOLERANCE))
                && !sentence(&error.to_string())
            {
                return Some(format!("a stroke refused with {error:?}"));
            }
        }
        if let Some(bounds) = shape.path.bounds() {
            if ![bounds.least.x, bounds.least.y, bounds.most.x, bounds.most.y].iter().all(|v| v.is_finite()) {
                return Some(format!("a path of bounds {bounds:?}"));
            }
            let _ = (shape.path.area(), shape.path.nearest(bounds.least), shape.path.flatten(1.0));
        }
    }
    // Each shape is one segment more than its own for the line that closes it: no more than were allowed, and that.
    if segments > limits.segments + 2 * shapes.len() as u64 {
        return Some(format!("{segments} segments, past the {} allowed", limits.segments));
    }
    drawn(&svg.drawing).or_else(|| again(svg, limits))
}

/// How deep groups are nested in `items`.
fn depth(items: &[Item]) -> u64 {
    let inner = |item: &Item| if let Item::Group(group) = item { 1 + depth(&group.items) } else { 0 };
    items.iter().map(inner).max().unwrap_or(0)
}

/// Shapes of `items`, groups opened.
fn open<'a>(items: &'a [Item], out: &mut Vec<&'a Shape>) {
    for item in items {
        match item {
            Item::Shape(shape) | Item::Gradient { shape, .. } => out.push(shape),
            Item::Group(group) => open(&group.items, out),
        }
    }
}

/// The drawing brought into 48 pixels square and drawn, under limits that a large one passes: a picture, or a refusal.
fn drawn(drawing: &Drawing) -> Option<String> {
    let (width, height) = drawing.size;
    let by = 48.0 / width.max(height);
    let limits = Limits { pixels: 1 << 16, decompressed_bytes: 8 << 20, ..Limits::DEFAULT };
    let mut stack = Stack::new(Format::F16, TileSize::new(32).ok()?, WorkingSpace::LinearSrgb).with_limits(limits);
    let layer = stack.insert(0, "drawing").ok()?;
    let canvas = Rect::new(0, 0, 48, 48);
    match drawing.render(&mut stack, layer, canvas, &Affine::scale(by, by, (0.0, 0.0))) {
        Ok(changed) if changed.intersect(canvas) != changed => Some(format!("{changed:?} changed, past the canvas")),
        Ok(_) => stack
            .read(layer, canvas)
            .ok()?
            .iter()
            .find(|p| ![p.r, p.g, p.b, p.a].iter().all(|v| v.is_finite()) || !(0.0..=1.0).contains(&p.a))
            .map(|p| format!("a pixel of {p:?}")),
        Err(error) if sentence(&error.to_string()) => None,
        Err(error) => Some(format!("not drawn, and not in a sentence: {error:?}")),
    }
}

/// The drawing written and read back: the same drawing, nothing left out, nothing active in it.
fn again(svg: &Svg, limits: &SvgLimits) -> Option<String> {
    let mut written = Vec::new();
    // A group too deep for a writer is one the reader made, and anything else is a number that is none.
    if let Err(error) = rocketfactory_formats::svg(&svg.drawing, WorkingSpace::LinearSrgb, &mut written) {
        return Some(format!("not written: {error}"));
    }
    // The one address a file written holds is that of SVG's names, once, in its first element; anything else is carried.
    let names = &b" xmlns=\"http://www.w3.org/2000/svg\""[..];
    let mut rest = written.clone();
    if let Some(at) = rest.windows(names.len()).position(|w| w == names) {
        rest.drain(at..at + names.len());
    }
    // Only generated decimal fragment references are allowed.
    for url in rest.windows(4).enumerate().filter(|(_, w)| *w == b"url(").map(|(i, _)| &rest[i + 4..]) {
        let Some(id) = url.strip_prefix(b"#g") else { return Some("an external paint".into()) };
        let digits = id.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || id.get(digits) != Some(&b')') {
            return Some("an invalid paint reference".into());
        }
    }
    let own = [&b"script"[..], b"href", b"onload", b"http"];
    if let Some(word) = own.iter().find(|word| rest.windows(word.len()).any(|w| w == **word)) {
        return Some(format!("the drawing carries {:?}", String::from_utf8_lossy(word)));
    }
    let roomy = SvgLimits { bytes: u64::MAX, elements: u64::MAX, segments: u64::MAX, text: u64::MAX, ..*limits };
    match read_drawing(&written, WorkingSpace::LinearSrgb, &roomy) {
        Ok(back) if !back.left_out.is_empty() => Some(format!("what was written left out {:?}", back.left_out)),
        // Its colours are 8 bits of sRGB once written, so it is the drawing written that is read back the same.
        Ok(back) => {
            let mut twice = Vec::new();
            rocketfactory_formats::svg(&back.drawing, WorkingSpace::LinearSrgb, &mut twice).ok()?;
            (twice != written).then(|| "written again it is another file".to_owned())
        }
        Err(error) => Some(format!("what was written was not read: {error}")),
    }
}

/// One sentence, for a person.
fn sentence(said: &str) -> bool {
    said.ends_with('.') && !said.contains('\n') && said.len() < 400
}
