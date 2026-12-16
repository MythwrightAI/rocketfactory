//! A stack made elsewhere, as a file's reader makes it, adopted with the canvas its header gave, and drawn cut to that
//! canvas at every level and after a stroke at its edge; and a host's handle read by the session's own rules (card
//! rocketfactory-91, the open-and-export design: version two's `adopt`, change 1 and condition 3, and change 8).

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::handle::{Handle, Kind, Param, Rung, Undo};
use rocketfactory_core::{Limits, Rect, Rgba};
use rocketfactory_raster::view::{View, render};
use rocketfactory_raster::{BlendMode, Format, MaskDepth, Stack, TileSize};
use rocketfactory_session::{HANDLES, Line, MOST_NAME, Session, display_word, shown_name, test_picture};

/// The canvas the council asked for: neither side a multiple of any tile's or level's, so at every coarser level a
/// pixel straddles both edges.
const CANVAS: Rect = Rect::new(0, 0, 301, 203);

/// A stack of two layers that hang over [`CANVAS`]: one past its right and bottom edges, one past its left and top.
fn hanging() -> Stack {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    for (place, rect, seed) in [(0, Rect::new(0, 0, 420, 330), 1), (1, Rect::new(-40, -25, 150, 120), 2)] {
        let id = stack.insert(place, &format!("Layer {}", place + 1)).expect("inserted");
        stack.write(id, rect, &test_picture(rect, 420, 330, seed)).expect("written");
        if place == 1 {
            stack.set_blend(id, BlendMode::Multiply).expect("set");
            stack.set_opacity(id, 0.8).expect("set");
        }
    }
    stack
}

/// `stack` with each layer masked to `canvas`: what a frame of it cut to `canvas` must show, drawn by the oracle that
/// knows no canvas. A mask of 1 inside changes nothing there to the bit, and one of 0 outside leaves nothing.
fn cropped(stack: &Stack, canvas: Rect) -> Stack {
    let mut out = stack.clone();
    let ids: Vec<_> = out.layers().iter().map(|layer| layer.id()).collect();
    for id in ids {
        out.add_mask(id, MaskDepth::U8, false).expect("masked");
        out.fill_mask(id, canvas, 1.0).expect("filled");
    }
    out
}

/// Every layer's pixels past [`CANVAS`], within what the layers of [`hanging`] reach: the strips to its right and
/// below it, and to its left and above it.
fn past_the_canvas(stack: &Stack) -> Vec<Vec<Rgba>> {
    let strips = [
        Rect::new(CANVAS.x1, -25, 420, 330),
        Rect::new(-40, CANVAS.y1, CANVAS.x1, 330),
        Rect::new(-40, -25, 0, CANVAS.y1),
        Rect::new(0, -25, CANVAS.x1, 0),
    ];
    let ids: Vec<_> = stack.layers().iter().map(|layer| layer.id()).collect();
    ids.iter().flat_map(|&id| strips.map(|strip| stack.read(id, strip).expect("read"))).collect()
}

/// Every layer's pixels just inside the canvas's bottom-right corner.
fn at_the_edge(session: &Session) -> Vec<Vec<Rgba>> {
    let stack = session.document().expect("open").stack();
    let corner = Rect::new(CANVAS.x1 - 20, CANVAS.y1 - 20, CANVAS.x1, CANVAS.y1);
    stack.layers().iter().map(|layer| stack.read(layer.id(), corner).expect("read")).collect()
}

/// Makes `view` sharp and holds its frame to the oracle's drawing of `oracle`, pixel for pixel; and every pixel past
/// [`CANVAS`] transparent.
fn held(session: &mut Session, view: &View, oracle: &Stack, what: &str) {
    held_in(session, view, oracle, CANVAS, what);
}

/// [`held`], for a session whose canvas is `canvas`.
fn held_in(session: &mut Session, view: &View, oracle: &Stack, canvas: Rect, what: &str) {
    let mut rounds = 0;
    while session.make(view, 16).expect("made") > 0 {
        rounds += 1;
        assert!(rounds < 500, "{what}: not made within 500 rounds");
    }
    let mut frame = Vec::new();
    assert!(session.frame(view, &mut frame).expect("drawn").sharp, "{what}");
    let drawn = render(oracle, view).expect("the oracle");
    for (i, pixel) in drawn.iter().enumerate() {
        let want = display_word(pixel.map(rocketfactory_colour::half::encode));
        assert_eq!(
            frame[i].to_le_bytes(),
            want,
            "{what}: pixel ({}, {})",
            i % view.width as usize,
            i / view.width as usize
        );
    }
    // Past the canvas, in document pixels: nothing, at every level.
    let (columns, rows) = (view.columns(), view.rows());
    for (y, &row) in rows.iter().enumerate() {
        for (x, &column) in columns.iter().enumerate() {
            let unit = 1i64 << view.level();
            let (px, py) = (i64::from(column) * unit, i64::from(row) * unit);
            if px >= i64::from(canvas.x1) || py >= i64::from(canvas.y1) || px < 0 || py < 0 {
                assert_eq!(frame[y * view.width as usize + x], 0, "{what}: ({px}, {py}) is past the canvas");
            }
        }
    }
}

#[test]
fn a_stack_made_elsewhere_is_adopted_with_its_canvas_its_history_empty_and_no_tile_kept() {
    let mut session = Session::default();
    session.command("raster.document.open-test-image width=300 height=300").expect("opened");
    session.command("raster.layer.add").expect("added");
    while session.make(&View { x: 0.0, y: 0.0, scale: 1.0, width: 300, height: 300 }, 16).expect("made") > 0 {}
    assert!(session.kept() > 0);
    let reply = session.adopt(hanging(), 301, 203, "photo.psd").expect("adopted");
    assert_eq!(reply.said, "Opened photo.psd, 301 × 203, 2 layers.");
    assert_eq!(reply.changed, CANVAS);
    assert_eq!((session.size(), session.kept()), ((301, 203), 0));
    let state = session.state_json();
    assert!(state.contains(r#""width":301,"height":203"#), "{state}");
    assert!(state.ends_with(r#""undo":[],"redo":[]}"#), "{state}");
    // Its layers are kept whole, hanging over: only what is shown is cut.
    let stack = session.document().expect("open").stack();
    assert_eq!(stack.layers()[0].pixels().bounds().union(CANVAS), stack.layers()[0].pixels().bounds());
}

#[test]
fn a_stack_not_in_linear_srgb_or_of_no_canvas_is_refused_and_the_document_before_is_kept() {
    let mut session = Session::default();
    session.adopt(hanging(), 301, 203, "before.png").expect("adopted");
    let wide = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::DisplayP3);
    let refused = session.adopt(wide, 64, 64, "wide.tif").expect_err("refused");
    assert_eq!(
        refused,
        "wide.tif could not be opened here: its colours are in a working space this editor does not show yet."
    );
    assert_eq!(
        session.adopt(hanging(), 0, 10, "none.png").expect_err("no canvas"),
        "none.png could not be opened here: its canvas is 0 × 10."
    );
    assert_eq!(session.size(), (301, 203));
    assert_eq!(session.document().expect("still open").stack().layers().len(), 2);
}

#[test]
fn a_name_is_shown_without_its_control_characters_and_cut_short() {
    assert_eq!(shown_name("a\u{0}b\nc\u{1b}[31md.png"), "abc[31md.png");
    // An override that would show the name reversed, and every other mark of direction, dropped; letters of a
    // right-to-left script kept.
    assert_eq!(shown_name("photo\u{202E}gnp.exe"), "photognp.exe");
    let marks = "\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}\u{200E}\u{200F}\u{061C}";
    assert_eq!(shown_name(&format!("a{marks}b")), "ab");
    assert_eq!(shown_name("\u{5E9}\u{5DC}\u{5D5}\u{5DD}.png"), "\u{5E9}\u{5DC}\u{5D5}\u{5DD}.png");
    let long = "é".repeat(MOST_NAME + 50);
    assert_eq!(shown_name(&long).chars().count(), MOST_NAME);
    let mut session = Session::default();
    let said = session.adopt(hanging(), 301, 203, "x\ny.png").expect("adopted").said;
    assert_eq!(said, "Opened xy.png, 301 × 203, 2 layers.");
}

#[test]
fn nothing_past_the_canvas_is_drawn_at_level_0_at_level_4_or_after_a_stroke_at_its_edge() {
    let mut session = Session::default();
    session.adopt(hanging(), 301, 203, "hanging.psd").expect("adopted");
    // Level 0, wider than the canvas; level 4, where 301 and 203 each fall inside a pixel (18.8 and 12.7).
    let views = [
        View { x: -30.0, y: -20.0, scale: 1.0, width: 420, height: 300 },
        View { x: 0.0, y: 0.0, scale: 16.0, width: 30, height: 20 },
    ];
    let oracle = cropped(session.document().expect("open").stack(), CANVAS);
    for view in &views {
        held(&mut session, view, &oracle, &format!("adopted, at a scale of {}", view.scale));
    }
    // A stroke across the bottom-right corner, its samples running past the canvas: it paints only within the canvas,
    // so what each layer holds past it is as it was. The tiles it reaches are made again, in place, from the stack
    // with it on, cut to the canvas.
    let (past, edge) = (past_the_canvas(session.document().expect("open").stack()), at_the_edge(&session));
    session.stroke_begin("paint.brush radius=20 hardness=0.8 colour=#cc3366").expect("begun");
    let numbers: Vec<f32> = (0..30)
        .flat_map(|i| {
            let t = i as f32 / 29.0;
            [250.0 + 100.0 * t, 150.0 + 90.0 * t, 1.0, 0.0, 0.0, i as f32 * 4.0]
        })
        .collect();
    session.stroke_to(&numbers).expect("drawn");
    session.stroke_end().expect("ended");
    let oracle = cropped(session.document().expect("open").stack(), CANVAS);
    let stack = session.document().expect("open").stack();
    assert!(edge != at_the_edge(&session), "the stroke painted up to the canvas's edge");
    assert!(past == past_the_canvas(stack), "a layer's pixels past the canvas are as they were before the stroke");
    for view in &views {
        held(&mut session, view, &oracle, &format!("after the stroke, at a scale of {}", view.scale));
    }
}

/// The council's case in the session: a 33 × 33 canvas under tight limits, where a stroke at the canvas's edge reaches
/// a tile whose block is past them though the inside is not. A stroke's own buffers ask 163,840 bytes, so the session
/// is held at level 7 and 200,000 bytes rather than raster's level 5 and 40,000: the block there is 128 × 128, 327,680
/// bytes at 20 a pixel and 131,072 at 8; the inside is 21,780. The tile is not made again in place but marked stale,
/// and the frame is not sharp. Made again a piece at a time, it matches the oracle, which is given the default limits,
/// since a render holds whole tiles at once.
#[test]
fn a_stroke_whose_block_is_past_the_limits_leaves_its_tile_stale_and_it_is_made_again_as_the_oracle_draws_it() {
    let canvas = Rect::new(0, 0, 33, 33);
    let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("a size"), WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "Layer 1").expect("inserted");
    let rect = Rect::new(-5, -5, 50, 50);
    stack.write(id, rect, &test_picture(rect, 50, 50, 3)).expect("written");
    let tight = Limits { decompressed_bytes: 200_000, ..Limits::DEFAULT };
    let mut session = Session::default();
    session.adopt(stack.with_limits(tight), 33, 33, "tight.psd").expect("adopted");
    let view = View { x: 0.0, y: 0.0, scale: 128.0, width: 2, height: 2 };
    assert_eq!(view.level(), 7);
    let oracle =
        |session: &Session| cropped(session.document().expect("open").stack(), canvas).with_limits(Limits::DEFAULT);
    let drawn = oracle(&session);
    held_in(&mut session, &view, &drawn, canvas, "adopted, at level 7");
    // A short stroke at the bottom-right corner: the level-7 block under what it paints is 128 × 128, past the canvas.
    session.stroke_begin("paint.brush radius=3 hardness=0.8 colour=#cc3366").expect("begun");
    let numbers: Vec<f32> = (0..6)
        .flat_map(|i| {
            let t = i as f32 / 5.0;
            [26.0 + 6.0 * t, 26.0 + 6.0 * t, 1.0, 0.0, 0.0, i as f32 * 4.0]
        })
        .collect();
    let reached = session.stroke_to(&numbers).expect("drawn").changed;
    assert!(!reached.is_empty() && reached.intersect(canvas) == reached, "{reached:?}");
    session.stroke_end().expect("ended");
    let mut frame = Vec::new();
    assert!(!session.frame(&view, &mut frame).expect("drawn").sharp, "the tile past the limits is stale");
    let drawn = oracle(&session);
    held_in(&mut session, &view, &drawn, canvas, "after the stroke, made again");
}

#[test]
fn a_hosts_handle_is_read_by_the_sessions_rules_sentence_for_sentence() {
    // The session's own handle: every line it refuses, a line read against that handle refuses alike.
    let opacity = HANDLES.iter().find(|h| h.id == "raster.layer.opacity").expect("a handle");
    let mut session = Session::default();
    for line in [
        "raster.layer.opacity opacity=2",
        "raster.layer.opacity opacity=half",
        "raster.layer.opacity colour=red",
        "raster.layer.opacity opacity",
        "raster.layer.opacity opacity=0.5 opacity=0.5",
    ] {
        let (own, read) = (session.command(line).expect_err("refused"), Line::parse(opacity, line).err());
        assert_eq!(read.as_deref(), Some(own.as_str()), "{line}");
    }
    // A host's own handle, which the session does not answer: values given, defaults otherwise.
    const EXPORT: Handle = Handle {
        id: "raster.document.export",
        kind: Kind::Command,
        title: "Export",
        summary: "The picture as a file.",
        takes: &[],
        gives: None,
        params: &[
            Param::choice("format", "Format", &["tiff", "png"], 0),
            Param::scalar("depth", "Bits a sample", 8.0, 16.0, 8.0, 16.0),
            Param::bool("alpha", "Alpha", true),
        ],
        rungs: &[Rung::Cpu],
        cost: rocketfactory_core::handle::Cost::PerPixel,
        undo: Undo::None,
        cases: &[],
    };
    let line = Line::parse(&EXPORT, "raster.document.export format=png alpha=false").expect("read");
    assert_eq!((line.text("format"), line.scalar("depth"), line.flag("alpha")), ("png", 16.0, false));
    for (text, refused) in [
        ("raster.document.export depth=12", r#""12" is not a value raster.document.export's depth takes."#),
        ("raster.document.export format=gif", r#""gif" is not a value raster.document.export's format takes."#),
        (
            "raster.layer.opacity opacity=1",
            "raster.layer.opacity is not raster.document.export: a line is read against the handle it names.",
        ),
        ("", "A command names a handle, and this one is empty."),
    ] {
        assert_eq!(Line::parse(&EXPORT, text).err().as_deref(), Some(refused), "{text}");
    }
}
