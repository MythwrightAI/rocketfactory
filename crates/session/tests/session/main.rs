//! A session driven as a host drives it: commands as data, each a handle of the manifest, and frames of a view drawn
//! from the tiles made so far, held to the CPU oracle once sharp.

use rocketfactory_core::{HandleRegistry, Rect};
use rocketfactory_raster::view::{View, render};
use rocketfactory_session::{HANDLES, Session, display_word, register};

mod adopted;
mod drawn;
mod layers;
mod tools;

fn opened(side: u32) -> Session {
    let mut session = Session::default();
    let reply =
        session.command(&format!("raster.document.open-test-image width={side} height={side} seed=3")).expect("opened");
    assert_eq!(reply.changed, Rect::new(0, 0, side as i32, side as i32));
    session
}

#[test]
fn the_sessions_handles_register_in_the_order_of_their_ids_and_each_answers_a_command() {
    let mut registry = HandleRegistry::new();
    register(&mut registry).expect("well formed");
    let ids: Vec<&str> = registry.iter().map(|handle| handle.id).collect();
    assert_eq!(
        ids,
        [
            "paint.brush",
            "paint.eraser",
            "paint.smudge",
            "raster.adjust.curves",
            "raster.adjust.hue-saturation",
            "raster.adjust.levels",
            "raster.document.open-test-image",
            "raster.history.redo",
            "raster.history.undo",
            "raster.layer.add",
            "raster.layer.blend",
            "raster.layer.choose",
            "raster.layer.mask",
            "raster.layer.mask-remove",
            "raster.layer.move",
            "raster.layer.opacity",
            "raster.layer.remove",
            "raster.layer.visible",
            "raster.select.all",
            "raster.select.feather",
            "raster.select.grow",
            "raster.select.invert",
            "raster.select.lasso",
            "raster.select.marquee",
            "raster.select.none",
            "raster.select.shrink",
            "raster.select.transform",
            "raster.select.wand",
        ]
    );
    assert_eq!(HANDLES.len(), ids.len());
    // Before a document is open, each but the opening is refused in a sentence.
    let mut session = Session::default();
    for id in ids.iter().filter(|id| **id != "raster.document.open-test-image") {
        let refused = session.command(id).expect_err("no document");
        assert!(refused.ends_with('.'), "{refused}");
    }
}

#[test]
fn a_command_names_a_handle_and_its_parameters_and_anything_else_is_refused_in_a_sentence() {
    let mut session = Session::default();
    for (line, why) in [
        ("", "empty"),
        ("raster.paint.everything", "no handle"),
        ("raster.document.open-test-image colour=red", "no parameter"),
        ("raster.document.open-test-image width", "not name=value"),
        ("raster.document.open-test-image width=wide", "not a number"),
        ("raster.document.open-test-image width=0", "out of range"),
        ("raster.document.open-test-image width=20000", "out of range"),
    ] {
        let refused = session.command(line).expect_err(why);
        assert!(refused.ends_with('.') && refused.len() > 10, "{why}: {refused}");
    }
    assert_eq!(session.size(), (0, 0));
    assert!(session.state_json().contains(r#""open":false"#));
}

#[test]
fn a_layer_added_is_undone_and_redone_and_the_state_says_so() {
    let mut session = opened(300);
    assert_eq!(
        session.state_json(),
        r#"{"open":true,"width":300,"height":300,"layers":[{"id":1,"name":"Test picture","kind":"pixel","blend":"normal","opacity":1,"visible":true,"mask":false}],"active":1,"selected":false,"selection":null,"stroking":false,"undo":[],"redo":[]}"#
    );
    let added = session.command("raster.layer.add").expect("added");
    assert_eq!(added.said, "Added a layer.");
    assert!(
        session
            .state_json()
            .contains(r#""layers":[{"id":2,"name":"Layer 2","kind":"pixel","blend":"normal","opacity":1,"visible":true,"mask":false},{"id":1,"name":"Test picture","kind":"pixel","blend":"normal","opacity":1,"visible":true,"mask":false}],"active":2,"selected":false,"selection":null,"stroking":false,"undo":["New layer"]"#),
        "{}",
        session.state_json()
    );
    assert_eq!(session.command("raster.history.undo").expect("undone").said, "Undid New layer.");
    assert!(
        session.state_json().ends_with(r#""layers":[{"id":1,"name":"Test picture","kind":"pixel","blend":"normal","opacity":1,"visible":true,"mask":false}],"active":1,"selected":false,"selection":null,"stroking":false,"undo":[],"redo":["New layer"]}"#),
        "{}",
        session.state_json()
    );
    session.command("raster.history.redo").expect("redone");
    assert!(session.state_json().contains(r#""name":"Layer 2""#));
    session.command("raster.history.undo").expect("undone");
    assert_eq!(session.command("raster.history.undo").expect_err("nothing"), "There is nothing to undo.");
}

#[test]
fn a_frame_shows_what_is_made_coarser_tiles_standing_in_and_once_sharp_is_the_oracles() {
    // Sixteen tiles kept: making the whole picture at level 3 lets go of most of the tiles below it.
    let mut session = Session::new(16);
    session.command("raster.document.open-test-image width=2048 height=2048 seed=3").expect("opened");
    let views = [
        View { x: -40.0, y: 30.0, scale: 1.0, width: 320, height: 200 },
        View { x: 0.0, y: 0.0, scale: 8.0, width: 256, height: 256 },
        View { x: 100.0, y: 50.0, scale: 0.75, width: 200, height: 150 },
    ];
    let mut frame = Vec::new();
    // Nothing made: every tile with something in it is blank, the frame transparent.
    let stats = session.frame(&views[0], &mut frame).expect("drawn");
    assert!(!stats.sharp && stats.blank > 0 && stats.own == 0, "{stats:?}");
    assert!(frame.iter().all(|pixel| *pixel == 0));
    // The whole picture made at level 3: its coarser tiles then stand in at actual size until its own are made.
    while session.make(&views[1], 4).expect("made") > 0 {}
    let stats = session.frame(&views[0], &mut frame).expect("drawn");
    assert!(stats.stood_in > 0 && stats.blank == 0 && !stats.sharp, "{stats:?}");
    for view in views {
        let mut rounds = 0;
        while session.make(&view, 3).expect("made") > 0 {
            rounds += 1;
            assert!(rounds < 200, "the view was not made within 200 rounds of three tiles");
        }
        let stats = session.frame(&view, &mut frame).expect("drawn");
        assert!(stats.sharp, "{view:?}: {stats:?}");
        let oracle = render(session.document().expect("open").stack(), &view).expect("the oracle");
        for (i, pixel) in oracle.iter().enumerate() {
            let words = pixel.map(rocketfactory_colour::half::encode);
            assert_eq!(frame[i].to_le_bytes(), display_word(words), "{view:?}: pixel {i}");
        }
    }
}

#[test]
fn a_view_that_would_hold_more_tiles_than_are_kept_is_made_a_level_coarser_and_never_refused() {
    let mut session = Session::new(16);
    session.command("raster.document.open-test-image width=4096 height=4096").expect("opened");
    // At level 4 a view of the whole picture holds 1 + 3 × 4 + 1 = 14 tiles at once, within 16.
    let whole = View { x: 0.0, y: 0.0, scale: 16.0, width: 256, height: 256 };
    let mut made = 0;
    while let Ok(n) = session.make(&whole, 50) {
        if n == 0 {
            break;
        }
        made += n;
    }
    assert!(made >= 256 && session.kept() <= 16, "{made} made, {} kept", session.kept());
    let mut frame = Vec::new();
    let stats = session.frame(&whole, &mut frame).expect("drawn");
    assert!(stats.sharp && stats.coarser == 0, "{stats:?}");
    // At actual size, a view of 5 × 4 tiles holds 20, more than 16. Its region is made at level 1 (3 × 2 tiles, 10
    // held at once) and drawn from there, each pixel the level-1 pixel under it: what a view of the same region at
    // scale 2 shows.
    let wide = View { x: 0.0, y: 0.0, scale: 1.0, width: 1200, height: 900 };
    let mut rounds = 0;
    while session.make(&wide, 4).expect("made, not refused") > 0 {
        rounds += 1;
        assert!(rounds < 200, "not made within 200 rounds");
    }
    assert!(session.kept() <= 16);
    let stats = session.frame(&wide, &mut frame).expect("drawn");
    // A level-0 tile kept from making the ones above it is drawn as itself; the rest stand in.
    assert!(!stats.sharp && stats.blank == 0 && stats.stood_in > 0, "{stats:?}");
    assert!(stats.own + stats.stood_in == 20 && stats.coarser == 1, "{stats:?}");
    let stack = session.document().expect("open").stack();
    let coarse = View { x: 0.0, y: 0.0, scale: 2.0, width: 600, height: 450 };
    let (fine, coarse) = (render(stack, &wide).expect("the oracle"), render(stack, &coarse).expect("the oracle"));
    let word = |pixel: [f32; 4]| display_word(pixel.map(rocketfactory_colour::half::encode));
    for y in 0..900 {
        for x in 0..1200 {
            let got = frame[y * 1200 + x].to_le_bytes();
            let (own, under) = (word(fine[y * 1200 + x]), word(coarse[(y / 2) * 600 + x / 2]));
            assert!(got == own || got == under, "pixel ({x}, {y}) is neither its own nor the level-1 pixel under it");
        }
    }
}

#[test]
fn the_opening_fit_of_a_canvas_wider_than_the_cache_holds_is_made_from_its_first_frame() {
    // A quarter of the council's case: an 8k picture fit on a 3840 × 2160 canvas at a pixel ratio of 1 is 16 × 16
    // level-1 tiles, 260 held at once, over the 256 kept, and was refused with nothing to stand in: a blank canvas
    // for good. Here a 4k picture fit at a scale of 3.9 is 8 × 8 level-1 tiles, 68 held at once, over 64 kept.
    let mut session = Session::new(64);
    session.command("raster.document.open-test-image width=4096 height=4096").expect("opened");
    let fit = View { x: -1000.0, y: -140.0, scale: 3.9, width: 2000, height: 1122 };
    let mut frame = Vec::new();
    let first = session.frame(&fit, &mut frame).expect("drawn");
    assert_eq!((first.blank, first.coarser), (64, 1), "{first:?}");
    let mut rounds = 0;
    while session.make(&fit, 8).expect("made, not refused") > 0 {
        rounds += 1;
        assert!(rounds < 200, "not made within 200 rounds");
    }
    let stats = session.frame(&fit, &mut frame).expect("drawn");
    assert!(stats.blank == 0 && stats.own + stats.stood_in == 64 && stats.coarser == 1, "{stats:?}");
    assert!(session.kept() <= 64);
}

#[test]
fn a_whole_numbered_parameter_takes_whole_numbers_and_each_parameter_is_given_once() {
    let mut session = Session::default();
    for (line, why) in [
        ("raster.document.open-test-image width=100.7", "a width is whole"),
        ("raster.document.open-test-image width=100 width=200", "given twice"),
        ("raster.document.open-test-image seed=1.5", "a seed is whole"),
    ] {
        let refused = session.command(line).expect_err(why);
        assert!(refused.ends_with('.'), "{why}: {refused}");
    }
    assert_eq!(session.size(), (0, 0));
    session.command("raster.document.open-test-image width=100 height=80 seed=3").expect("opened");
    assert_eq!(session.size(), (100, 80));
}

#[test]
fn a_view_made_a_level_coarser_has_a_coarser_tile_under_every_one_of_its_own() {
    // A view whose own tiles' row reaches one tile further than the same region does a level coarser: the coarser
    // tiles were once found from that region, and its edge column was left with none, transparent for good.
    let mut session = Session::new(16);
    session.command("raster.document.open-test-image width=2048 height=2048 seed=4").expect("opened");
    let view = View { x: 1023.0943, y: 530.1624, scale: 1.098_552_5, width: 896, height: 793 };
    let mut rounds = 0;
    while session.make(&view, 8).expect("made") > 0 {
        rounds += 1;
        assert!(rounds < 200, "not made within 200 rounds");
    }
    let mut frame = Vec::new();
    let stats = session.frame(&view, &mut frame).expect("drawn");
    assert!(stats.coarser >= 1 && stats.blank == 0, "{stats:?}");
    // Every pixel of the view inside the picture is drawn: the test picture is opaque everywhere.
    let (columns, rows) = (view.columns(), view.rows());
    for (j, &row) in rows.iter().enumerate() {
        for (i, &column) in columns.iter().enumerate() {
            if (0..2048).contains(&row) && (0..2048).contains(&column) {
                assert_ne!(frame[j * columns.len() + i], 0, "pixel ({i}, {j}) of the view is transparent");
            }
        }
    }
}

#[test]
fn a_view_made_a_level_coarser_is_finished_though_frames_are_drawn_between_its_makes() {
    // The worker draws a frame after every few tiles made. A frame marked each tile it drew as just used, the finer
    // ones left from the view before among them, so the coarser tiles this view is made from were let go first, made
    // again and let go again: blank for good, the worker never idle (the council's probe). Each case is a view at
    // actual size that fills what is kept, then a zoom out about its middle that falls back a level. All three never
    // ended before.
    for (near, out, (width, height)) in [
        ((816.0, 1192.0), (513.0, 929.0, 1.89), (680, 589)),
        ((523.0, 1011.0), (274.0, 824.0, 1.78), (638, 478)),
        ((1192.0, 1171.0), (983.0, 1005.0, 1.65), (643, 508)),
    ] {
        let mut session = Session::new(16);
        session.command("raster.document.open-test-image width=2048 height=2048 seed=4").expect("opened");
        let mut frame = Vec::new();
        let near = View { x: near.0, y: near.1, scale: 1.0, width, height };
        let out = View { x: out.0, y: out.1, scale: out.2, width, height };
        for view in [&near, &out] {
            let mut rounds = 0;
            while session.make(view, 3).expect("made") > 0 {
                session.frame(view, &mut frame).expect("drawn");
                rounds += 1;
                assert!(rounds < 60, "{view:?} is not made within 60 rounds of 3 tiles");
            }
        }
        let stats = session.frame(&out, &mut frame).expect("drawn");
        assert!(stats.coarser == 1 && stats.blank == 0, "{out:?}: {stats:?}");
        assert_eq!(session.make(&out, 3), Ok(0), "{out:?} is made again after it was whole");
        assert!(session.kept() <= 16, "{} kept", session.kept());
    }
}

#[test]
fn which_tiles_are_let_go_is_the_same_in_every_session_and_on_every_machine() {
    // Many tiles a make lets go of were made into their parent, and are equally old. Which of those went first was
    // the hash map's order: random in each session natively, and fixed in WebAssembly by how many maps were made
    // before, so a test could pass in one build and fail in another. Sessions doing the same must keep the same tiles.
    let near = View { x: -40.0, y: 30.0, scale: 1.0, width: 320, height: 200 };
    let whole = View { x: 0.0, y: 0.0, scale: 8.0, width: 256, height: 256 };
    let mut seen = Vec::new();
    for _ in 0..12 {
        let mut session = Session::new(16);
        session.command("raster.document.open-test-image width=2048 height=2048 seed=3").expect("opened");
        let mut frame = Vec::new();
        while session.make(&near, 4).expect("made") > 0 {}
        while session.make(&whole, 4).expect("made") > 0 {}
        let stats = session.frame(&near, &mut frame).expect("drawn");
        seen.push((stats.own, stats.stood_in, stats.blank));
    }
    assert!(seen.windows(2).all(|two| two[0] == two[1]), "the same work kept different tiles: {seen:?}");
}
