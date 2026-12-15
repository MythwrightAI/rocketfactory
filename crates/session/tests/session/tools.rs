//! The photo editor's tools in the session: a stroke of pointer samples is paint's stroke, a selection tool is
//! selection's, each one undo step, and a frame drawn mid-stroke shows the stroke.

use rocketfactory_colour::TransferFunction;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_paint::{Brush, Painting, Response, Sample, Stroke, Tool};
use rocketfactory_raster::view::{View, render};
use rocketfactory_raster::{Affine, Combine, Document, LayerId, Sample as WandSample, Shape, Wand};
use rocketfactory_session::{SAMPLE_FIELDS, Session, display_word};

use super::opened;

/// A pen's path across the picture: x, y, pressure, tilt across and down, time.
fn path(from: (f32, f32), to: (f32, f32), count: usize) -> Vec<f32> {
    (0..count)
        .flat_map(|i| {
            let t = i as f32 / (count - 1) as f32;
            let pressure = 0.3 + 0.7 * (t * std::f32::consts::PI).sin();
            [from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, pressure, 20.0 * t, -10.0, i as f32 * 4.0]
        })
        .collect()
}

/// What paint itself makes of `numbers` with `brush` on `document`'s layer 1, inside `mask` where there is one.
fn painted_by_paint(document: &mut Document, brush: Brush, numbers: &[f32], label: &str) -> Rect {
    let size = 300;
    let selection = document.selection().clone();
    let mask = (!selection.is_none() && !selection.is_all()).then(|| selection.mask());
    let mut painting =
        Painting::begin(document.stack(), LayerId(1), &brush, mask, Rect::new(0, 0, size, size)).expect("begun");
    let mut stroke = Stroke::new(brush).expect("a stroke");
    for n in numbers.chunks(SAMPLE_FIELDS) {
        let dabs =
            stroke.push(Sample::at(n[0], n[1], f64::from(n[5])).pressing(n[2]).leaning(n[3], n[4])).expect("laid");
        painting.apply(&dabs).expect("applied");
    }
    painting.commit(document, label).expect("committed")
}

fn layer(session: &Session) -> Vec<Rgba> {
    session.document().expect("open").stack().read(LayerId(1), Rect::new(0, 0, 300, 300)).expect("read")
}

fn selection(document: &Document) -> Vec<f32> {
    document.selection().read(Rect::new(0, 0, 300, 300)).expect("read")
}

/// Draws `view` until it is sharp, and holds it to the CPU oracle of the session's document.
fn sharp_frame_is_the_documents(session: &mut Session, view: &View) -> Vec<u32> {
    while session.make(view, 16).expect("made") > 0 {}
    let mut frame = Vec::new();
    assert!(session.frame(view, &mut frame).expect("drawn").sharp);
    let oracle = render(session.document().expect("open").stack(), view).expect("the oracle");
    for (i, pixel) in oracle.iter().enumerate() {
        assert_eq!(frame[i].to_le_bytes(), display_word(pixel.map(rocketfactory_colour::half::encode)), "pixel {i}");
    }
    frame
}

#[test]
fn a_brush_stroke_of_pointer_samples_is_paints_stroke_shown_as_it_goes_and_one_undo_step() {
    let mut session = opened(300);
    let before = layer(&session);
    let mut oracle = session.document().expect("open").clone();
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 300, height: 300 };
    let untouched = sharp_frame_is_the_documents(&mut session, &view);

    let begun = session.stroke_begin("paint.brush radius=14 hardness=0.8 colour=#3366cc tilt=0.4").expect("begun");
    assert_eq!(begun.said, "Brush stroke begun.");
    assert!(session.state_json().contains(r#""stroking":true"#));
    let numbers = path((20.0, 40.0), (260.0, 220.0), 40);
    let (first, rest) = numbers.split_at(SAMPLE_FIELDS * 15);
    let shown = session.stroke_to(first).expect("drawn").changed;
    assert!(!shown.is_empty());
    // Mid-stroke, the frame shows the stroke: the tiles it reached are made again from the stack with it on.
    while session.make(&view, 16).expect("made") > 0 {}
    let mut frame = Vec::new();
    assert!(session.frame(&view, &mut frame).expect("drawn").sharp);
    assert_ne!(frame, untouched, "the frame shows the stroke as it goes");
    // The document is unchanged until the stroke ends.
    assert_eq!(layer(&session), before);
    session.stroke_to(rest).expect("drawn");
    let ended = session.stroke_end().expect("ended");
    assert_eq!(ended.said, "Brush stroke of 40 samples.");

    let linear = |byte: u8| TransferFunction::Srgb.to_linear(f32::from(byte) / 255.0);
    let mut brush = Brush::paint([linear(0x33), linear(0x66), linear(0xcc)], 14.0);
    brush.hardness = 0.8;
    brush.size_by_pressure = Response::linear();
    brush.tilt = 0.4;
    let changed = painted_by_paint(&mut oracle, brush, &numbers, "Brush");
    assert_eq!(ended.changed, changed);
    assert_eq!(layer(&session), oracle.stack().read(LayerId(1), Rect::new(0, 0, 300, 300)).expect("read"));
    assert!(session.state_json().contains(r#""stroking":false,"undo":["Brush"]"#), "{}", session.state_json());
    // The frame drawn as the stroke ended is the document's: nothing it made mid-stroke is out of date.
    sharp_frame_is_the_documents(&mut session, &view);

    assert_eq!(session.command("raster.history.undo").expect("undone").said, "Undid Brush.");
    assert_eq!(layer(&session), before);
    assert_eq!(sharp_frame_is_the_documents(&mut session, &view), untouched);
}

#[test]
fn the_eraser_and_the_smudge_reach_only_inside_the_selection() {
    for (line, tool) in [
        ("paint.eraser radius=20 hardness=0.5 opacity=0.9 pressure=false tilt=0", Tool::Erase),
        ("paint.smudge radius=20 hardness=0.5 strength=0.7 pressure=false tilt=0", Tool::Smudge { strength: 0.7 }),
    ] {
        let mut session = opened(300);
        session.command("raster.select.marquee x0=100 y0=0 x1=200 y1=300").expect("selected");
        // The selection's bounds are its own, not its tiles'.
        assert_eq!(session.selection_bounds(), Some(Rect::new(100, 0, 200, 300)));
        let before = layer(&session);
        let mut oracle = session.document().expect("open").clone();
        session.stroke_begin(line).expect("begun");
        let numbers = path((10.0, 150.0), (290.0, 160.0), 60);
        session.stroke_to(&numbers).expect("drawn");
        session.stroke_end().expect("ended");

        let mut brush = Brush::paint([0.0; 3], 20.0).doing(tool);
        brush.hardness = 0.5;
        if matches!(tool, Tool::Erase) {
            brush.opacity = 0.9;
        }
        brush.tilt = 0.0;
        painted_by_paint(&mut oracle, brush, &numbers, "x");
        let after = layer(&session);
        assert_eq!(after, oracle.stack().read(LayerId(1), Rect::new(0, 0, 300, 300)).expect("read"), "{line}");
        for (i, (a, b)) in after.iter().zip(&before).enumerate() {
            let x = (i % 300) as i32;
            if !(100..200).contains(&x) {
                assert_eq!(a, b, "{line}: pixel {i} is outside the selection");
            }
        }
        assert_ne!(after, before, "{line}: the stroke changed what is selected");
        assert!(session.state_json().contains(r#""undo":["Marquee","#), "{}", session.state_json());
    }
}

/// A selection tool's command, its label, and the same done on a document directly.
type Step = (&'static str, &'static str, Box<dyn Fn(&mut Document)>);

#[test]
fn each_selection_tool_is_selections_own_and_one_undo_step() {
    let mut session = opened(300);
    let mut oracle = session.document().expect("open").clone();
    let whole = Rect::new(0, 0, 300, 300);
    let steps: [Step; 10] = [
        (
            "raster.select.marquee x0=40 y0=30 x1=200 y1=180 shape=ellipse",
            "Marquee",
            Box::new(|d: &mut Document| {
                let shape = Shape::Ellipse { bounds: Rect::new(40, 30, 200, 180), anti_alias: true };
                d.select("Marquee", |s, _| s.select(&shape, Combine::Replace)).expect("selected");
            }),
        ),
        (
            "raster.select.lasso points=150,150;280,160;260,290;170,250 combine=add",
            "Lasso",
            Box::new(|d: &mut Document| {
                let points = vec![(150.0, 150.0), (280.0, 160.0), (260.0, 290.0), (170.0, 250.0)];
                let shape = Shape::Polygon { points, anti_alias: true };
                d.select("Lasso", |s, _| s.select(&shape, Combine::Add)).expect("selected");
            }),
        ),
        (
            "raster.select.wand x=120.6 y=80.2 tolerance=0.2 contiguous=false combine=intersect",
            "Magic wand",
            Box::new(move |d: &mut Document| {
                let wand = Wand {
                    at: (120, 80),
                    within: whole,
                    tolerance: 0.2,
                    contiguous: false,
                    sample: WandSample::Merged,
                };
                d.select("Magic wand", |s, stack| s.wand(stack, &wand, Combine::Intersect)).expect("selected");
            }),
        ),
        (
            "raster.select.feather radius=6",
            "Feather",
            Box::new(|d: &mut Document| {
                d.select("Feather", |s, _| s.feather(6.0)).expect("feathered");
            }),
        ),
        (
            "raster.select.grow radius=5",
            "Grow",
            Box::new(|d: &mut Document| {
                d.select("Grow", |s, _| s.grow(5.0)).expect("grown");
            }),
        ),
        (
            "raster.select.shrink radius=3.5",
            "Shrink",
            Box::new(|d: &mut Document| {
                d.select("Shrink", |s, _| s.shrink(3.5)).expect("shrunk");
            }),
        ),
        (
            "raster.select.transform sx=1.25 sy=0.8 angle=15 cx=150 cy=150 dx=10 dy=-5",
            "Transform",
            Box::new(|d: &mut Document| {
                let affine = Affine::scale(1.25, 0.8, (150.0, 150.0))
                    .then(Affine::rotate(15f64.to_radians(), (150.0, 150.0)))
                    .then(Affine::translate(10.0, -5.0));
                d.select("Transform", |s, _| s.transform(affine)).expect("transformed");
            }),
        ),
        (
            "raster.select.invert",
            "Invert selection",
            Box::new(|d: &mut Document| {
                d.select("Invert selection", |s, _| s.invert()).expect("inverted");
            }),
        ),
        (
            "raster.select.none",
            "Select none",
            Box::new(|d: &mut Document| {
                d.select("Select none", |s, _| Ok(s.select_none())).expect("none");
            }),
        ),
        (
            "raster.select.all",
            "Select all",
            Box::new(|d: &mut Document| {
                d.select("Select all", |s, _| Ok(s.select_all())).expect("all");
            }),
        ),
    ];
    let mut labels = Vec::new();
    for (line, label, direct) in &steps {
        let reply = session.command(line).expect(line);
        assert!(reply.selection && reply.said == format!("{label}."), "{line}: {reply:?}");
        direct(&mut oracle);
        assert_eq!(selection(session.document().expect("open")), selection(&oracle), "{line}");
        labels.push(format!("{label:?}"));
        let state = session.state_json();
        assert!(state.contains(&format!(r#""undo":[{}]"#, labels.join(","))), "{state}");
    }
    assert!(session.state_json().contains(r#""selection":[0,0,300,300]"#));
    // Undone one step at a time, each gives back the selection before it.
    for _ in 0..steps.len() {
        session.command("raster.history.undo").expect("undone");
        oracle.undo().expect("undone");
        assert_eq!(selection(session.document().expect("open")), selection(&oracle));
    }
    assert!(session.state_json().contains(r#""selection":null"#));
    // A selection says the region it changed, though it is no change to the picture.
    assert!(!session.command("raster.select.all").expect("all").changed.is_empty());
}

#[test]
fn what_a_tool_cannot_do_is_refused_in_a_sentence_and_leaves_the_session_as_it_was() {
    let mut session = Session::default();
    assert!(session.stroke_begin("paint.brush").expect_err("no document").ends_with('.'));
    let mut session = opened(300);
    let before = layer(&session);
    for (line, why) in [
        ("raster.select.marquee x0=10 y0=10 x1=10 y1=90", "an empty box"),
        ("raster.select.lasso points=1,1;5,5", "two points"),
        ("raster.select.lasso points=1,1;5,x;9,9", "not a number"),
        ("paint.brush", "a brush is a stroke"),
        ("raster.select.marquee combine=xor", "no such combine"),
        ("raster.select.feather radius=900", "out of range"),
    ] {
        let refused = session.command(line).expect_err(why);
        assert!(refused.ends_with('.') && refused.len() > 10, "{why}: {refused}");
    }
    assert!(session.stroke_to(&[1.0; SAMPLE_FIELDS]).expect_err("no stroke").ends_with('.'));
    assert!(session.stroke_end().expect_err("no stroke").ends_with('.'));
    assert!(session.stroke_begin("raster.select.all").expect_err("not a brush").ends_with('.'));
    assert!(session.stroke_begin("paint.brush colour=blue").expect_err("not a colour").ends_with('.'));
    session.stroke_begin("paint.brush").expect("begun");
    assert!(session.command("raster.history.undo").expect_err("stroking").ends_with('.'));
    assert!(session.stroke_begin("paint.eraser").expect_err("stroking").ends_with('.'));
    assert!(session.stroke_to(&[1.0; SAMPLE_FIELDS + 1]).expect_err("not whole samples").ends_with('.'));
    // A sample paint refuses (time going back) lays none of the call's samples.
    session.stroke_to(&[50.0, 50.0, 0.5, 0.0, 0.0, 10.0]).expect("drawn");
    let refused = session.stroke_to(&[60.0, 60.0, 0.5, 0.0, 0.0, 20.0, 70.0, 70.0, 0.5, 0.0, 0.0, 5.0]);
    assert!(refused.expect_err("time went back").ends_with('.'));
    assert!(session.stroke_end().expect("ended").said.ends_with("of 1 sample."));
    assert_ne!(layer(&session), before);
    assert!(session.state_json().contains(r#""undo":["Brush"]"#), "{}", session.state_json());
}

#[test]
fn a_stroke_paints_the_layer_last_added_or_the_one_chosen() {
    let mut session = opened(300);
    let whole = Rect::new(0, 0, 300, 300);
    let read =
        |session: &Session, id: u64| session.document().expect("open").stack().read(LayerId(id), whole).expect("read");
    session.command("raster.layer.add").expect("added");
    assert!(session.state_json().contains(r#""active":2"#));
    let (first, second) = (read(&session, 1), read(&session, 2));
    let paint = |session: &mut Session| {
        session.stroke_begin("paint.brush radius=20").expect("begun");
        session.stroke_to(&path((50.0, 50.0), (250.0, 250.0), 30)).expect("drawn");
        session.stroke_end().expect("ended");
    };
    paint(&mut session);
    assert_eq!(read(&session, 1), first);
    assert_ne!(read(&session, 2), second);
    // Choosing is no step of the history.
    assert_eq!(session.command("raster.layer.choose layer=1").expect("chosen").said, "Strokes paint Test picture.");
    assert!(
        session.state_json().contains(r#""active":1"#)
            && session.state_json().contains(r#""undo":["New layer","Brush"]"#)
    );
    paint(&mut session);
    assert_ne!(read(&session, 1), first);
    assert!(session.command("raster.layer.choose layer=9").expect_err("no such layer").ends_with('.'));
    // A layer undone away is no longer painted: the top pixel layer is.
    session.command("raster.history.undo").expect("undone");
    session.command("raster.history.undo").expect("undone");
    session.command("raster.layer.choose layer=2").expect("chosen");
    session.command("raster.history.undo").expect("undone");
    assert!(session.state_json().contains(r#""active":1"#), "{}", session.state_json());
}

#[test]
fn a_stroke_makes_its_kept_tiles_again_in_place_at_any_level_to_the_word_a_full_make_gives() {
    // The whole of a 2048 picture at level 3 (one tile standing for 64 of the document's) and a part at actual size,
    // each made, then a stroke across both: nothing is left to make, and each frame is the oracle's without a make.
    let mut session = Session::default();
    session.command("raster.document.open-test-image width=2048 height=2048 seed=9").expect("opened");
    let views = [
        View { x: 0.0, y: 0.0, scale: 8.0, width: 256, height: 256 },
        View { x: 700.0, y: 900.0, scale: 1.0, width: 400, height: 300 },
    ];
    for view in &views {
        while session.make(view, 64).expect("made") > 0 {}
    }
    session.stroke_begin("paint.brush radius=30 colour=#20c060").expect("begun");
    session.stroke_to(&path((100.0, 1000.0), (1900.0, 1100.0), 60)).expect("drawn");
    for view in &views {
        assert_eq!(session.make(view, 64).expect("made"), 0, "{view:?}: nothing left to make mid-stroke");
    }
    session.stroke_end().expect("ended");
    for view in &views {
        let mut frame = Vec::new();
        assert!(session.frame(view, &mut frame).expect("drawn").sharp);
        let oracle = render(session.document().expect("open").stack(), view).expect("the oracle");
        for (i, pixel) in oracle.iter().enumerate() {
            let words = pixel.map(rocketfactory_colour::half::encode);
            assert_eq!(frame[i].to_le_bytes(), display_word(words), "{view:?}: pixel {i}");
        }
    }
}

#[test]
fn a_selections_bounds_are_what_of_the_picture_it_selects_and_a_stroke_into_nothing_is_refused() {
    let mut session = opened(300);
    session.command("raster.select.marquee x0=0 y0=0 x1=150 y1=300").expect("selected");
    session.command("raster.select.invert").expect("inverted");
    assert_eq!(session.selection_bounds(), Some(Rect::new(150, 0, 300, 300)), "the left half inverted is the right");
    session.command("raster.select.marquee x0=0 y0=0 x1=300 y1=300").expect("selected");
    session.command("raster.select.invert").expect("inverted");
    assert_eq!(session.selection_bounds(), None, "the whole inverted selects nothing of the picture");
    assert!(session.state_json().contains(r#""selected":true,"selection":null"#), "{}", session.state_json());
    let refused = session.stroke_begin("paint.brush").expect_err("nothing to paint");
    assert!(refused.contains("Nothing in the picture is selected") && refused.ends_with('.'), "{refused}");
    session.command("raster.select.marquee x0=-900 y0=-900 x1=-400 y1=-400").expect("selected off the picture");
    assert_eq!(session.selection_bounds(), None);
    assert!(session.stroke_begin("paint.eraser").is_err());
    session.command("raster.select.none").expect("let go");
    assert!(session.state_json().contains(r#""selected":false,"selection":null"#));
    session.stroke_begin("paint.brush").expect("begun with nothing selected");
}

#[test]
fn an_edge_erased_away_stays_away_in_a_zoomed_out_frame_and_after_undo_and_redo() {
    // The right-hand strip of a 300 × 200 picture erased whole, so the picture's content ends a tile sooner, viewed at
    // half size: every frame is the oracle's, the strip transparent, through undo and redo.
    let mut session = Session::default();
    session.command("raster.document.open-test-image width=300 height=200 seed=5").expect("opened");
    let view = View { x: 0.0, y: 0.0, scale: 2.0, width: 150, height: 100 };
    let sharp_is_the_oracles = |session: &mut Session, what: &str| {
        while session.make(&view, 64).expect("made") > 0 {}
        let mut frame = Vec::new();
        assert!(session.frame(&view, &mut frame).expect("drawn").sharp, "{what}");
        let oracle = render(session.document().expect("open").stack(), &view).expect("the oracle");
        for (i, pixel) in oracle.iter().enumerate() {
            let words = pixel.map(rocketfactory_colour::half::encode);
            assert_eq!(frame[i].to_le_bytes(), display_word(words), "{what}: pixel {i}");
        }
    };
    sharp_is_the_oracles(&mut session, "before");
    session.stroke_begin("paint.eraser radius=80 hardness=1 pressure=false tilt=0").expect("begun");
    session.stroke_to(&path((290.0, -60.0), (290.0, 260.0), 40)).expect("drawn");
    session.stroke_end().expect("ended");
    sharp_is_the_oracles(&mut session, "erased");
    session.command("raster.history.undo").expect("undone");
    sharp_is_the_oracles(&mut session, "undone");
    session.command("raster.history.redo").expect("redone");
    sharp_is_the_oracles(&mut session, "redone");
}
