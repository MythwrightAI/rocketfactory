//! A session driven as a host drives it: commands as data, each a handle of the manifest, and frames of a view drawn
//! from the tiles made so far, held to the CPU oracle once sharp.

use rocketfactory_core::{HandleRegistry, Rect};
use rocketfactory_raster::session::{HANDLES, Session, display_word, register};
use rocketfactory_raster::view::{View, render};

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
        ["raster.document.open-test-image", "raster.history.redo", "raster.history.undo", "raster.layer.add"]
    );
    assert_eq!(HANDLES.len(), ids.len());
    // Before a document is open, each but the opening is refused in a sentence.
    let mut session = Session::default();
    for id in &ids[1..] {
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
        r#"{"open":true,"width":300,"height":300,"layers":[{"id":1,"name":"Test picture"}],"undo":[],"redo":[]}"#
    );
    let added = session.command("raster.layer.add").expect("added");
    assert_eq!(added.said, "Added a layer.");
    assert!(
        session
            .state_json()
            .contains(r#""layers":[{"id":2,"name":"Layer 2"},{"id":1,"name":"Test picture"}],"undo":["New layer"]"#),
        "{}",
        session.state_json()
    );
    assert_eq!(session.command("raster.history.undo").expect("undone").said, "Undid New layer.");
    assert!(
        session.state_json().ends_with(r#""layers":[{"id":1,"name":"Test picture"}],"undo":[],"redo":["New layer"]}"#),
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
fn a_view_that_would_hold_more_tiles_than_are_kept_is_refused_before_anything_is_made() {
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
    assert!(session.frame(&whole, &mut frame).expect("drawn").sharp);
    // At actual size, a view of 5 × 4 tiles holds 20, more than 16: refused, nothing made.
    let wide = View { x: 0.0, y: 0.0, scale: 1.0, width: 1200, height: 900 };
    assert!(session.make(&wide, 1).is_err());
}
