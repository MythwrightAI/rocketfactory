//! The layers' and the adjustments' commands (card rocketfactory-91): each change one undo step, each refusal a
//! sentence that changes nothing, and what the picture composites to held to raster's own engine.

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::Rect;
use rocketfactory_raster::{Adjustment, Curves, HueSaturation, LayerId, Levels, LevelsChannel, composite};
use rocketfactory_session::Session;

use super::opened;

/// What the document composites to over `rect`.
fn picture(session: &Session, rect: Rect) -> Vec<Premultiplied> {
    composite(session.document().expect("open").stack(), rect).expect("composited")
}

fn steps(session: &Session) -> Vec<String> {
    session.document().expect("open").undo_labels().map(str::to_owned).collect()
}

fn state(session: &Session) -> String {
    session.state_json()
}

#[test]
fn a_layers_blend_mode_opacity_and_visibility_are_each_one_step_and_one_already_so_is_none() {
    let mut session = opened(300);
    session.command("raster.layer.add").expect("added");
    session.command("raster.history.undo").expect("undone");
    let whole = Rect::new(0, 0, 300, 300);
    let before = picture(&session, whole);
    // The chosen layer is the test picture; its blend mode set, said, and undone to the same picture to the bit.
    let set = session.command("raster.layer.blend mode=multiply").expect("set");
    assert_eq!(set.said, "Test picture is blended multiply.");
    assert!(
        state(&session).contains(r#""blend":"multiply","opacity":1,"visible":true,"mask":false"#),
        "{}",
        state(&session)
    );
    let again = session.command("raster.layer.blend layer=1 mode=multiply").expect("said");
    assert_eq!((again.said.as_str(), again.changed), ("Test picture is blended multiply already.", Rect::EMPTY));
    assert_eq!(steps(&session), ["Blend mode"]);
    session.command("raster.layer.opacity opacity=0.25").expect("set");
    let quarter = picture(&session, whole);
    assert!((quarter[0].a - 0.25).abs() < 1e-3, "{:?}", quarter[0]);
    session.command("raster.layer.visible visible=false").expect("hidden");
    assert!(picture(&session, whole).iter().all(|p| p.a == 0.0));
    assert_eq!(steps(&session), ["Blend mode", "Opacity", "Hide layer"]);
    for _ in 0..3 {
        session.command("raster.history.undo").expect("undone");
    }
    assert_eq!(picture(&session, whole), before);
    assert!(state(&session).contains(r#""blend":"normal","opacity":1,"visible":true"#));
    session.command("raster.history.redo").expect("redone");
    session.command("raster.history.redo").expect("redone");
    assert_eq!(picture(&session, whole), quarter);
}

#[test]
fn a_layer_is_moved_up_down_to_the_top_and_bottom_and_deleted_each_a_step() {
    let mut session = opened(200);
    session.command("raster.layer.add").expect("added");
    session.command("raster.layer.add").expect("added");
    let order = |session: &Session| -> Vec<u64> {
        session.document().expect("open").stack().entries().iter().map(|e| e.id().0).collect()
    };
    assert_eq!(order(&session), [1, 2, 3]);
    assert_eq!(session.command("raster.layer.move layer=1 to=up").expect("moved").said, "Moved Test picture up.");
    assert_eq!(order(&session), [2, 1, 3]);
    session.command("raster.layer.move layer=1 to=top").expect("moved");
    assert_eq!(order(&session), [2, 3, 1]);
    let still = session.command("raster.layer.move layer=1 to=up").expect("said");
    assert_eq!((still.said.as_str(), still.changed), ("Test picture is at the top already.", Rect::EMPTY));
    session.command("raster.layer.move layer=1 to=bottom").expect("moved");
    session.command("raster.layer.move layer=3 to=down").expect("moved");
    assert_eq!(order(&session), [1, 3, 2]);
    assert_eq!(session.command("raster.layer.remove layer=3").expect("deleted").said, "Deleted Layer 3.");
    assert_eq!(order(&session), [1, 2]);
    assert_eq!(
        steps(&session),
        ["New layer", "New layer", "Move layer", "Move layer", "Move layer", "Move layer", "Delete layer"]
    );
    session.command("raster.history.undo").expect("undone");
    assert_eq!(order(&session), [1, 3, 2]);
    // The chosen layer deleted: the chosen one falls back to the top pixel layer.
    session.command("raster.layer.choose layer=3").expect("chosen");
    session.command("raster.layer.remove").expect("deleted");
    assert!(state(&session).contains(r#""active":2"#), "{}", state(&session));
}

#[test]
fn a_mask_from_the_selection_is_the_selection_word_for_word_and_reveal_and_hide_are_whole() {
    let mut session = opened(600);
    let whole = Rect::new(0, 0, 600, 600);
    session.command("raster.select.marquee x0=100 y0=150 x1=420 y1=500 shape=ellipse").expect("selected");
    session.command("raster.select.feather radius=6").expect("feathered");
    let said = session.command("raster.layer.mask from=selection").expect("masked");
    assert_eq!(said.said, "Test picture is masked (selection).");
    let document = session.document().expect("open");
    let mask = document.stack().read_mask(LayerId(1), whole).expect("read");
    let selected = document.selection().read(whole).expect("read");
    assert_eq!(mask, selected);
    // Outside the ellipse nothing shows; inside, the picture as it was.
    let shown = picture(&session, whole);
    assert_eq!(shown[10 * 600 + 10].a, 0.0);
    assert!(shown[320 * 600 + 260].a > 0.99);
    assert!(state(&session).contains(r#""mask":true"#));
    // An inverted selection selects everything outside its tiles: the mask shows there too.
    session.command("raster.select.invert").expect("inverted");
    session.command("raster.layer.mask from=selection").expect("masked");
    let document = session.document().expect("open");
    assert_eq!(
        document.stack().read_mask(LayerId(1), Rect::new(-300, -300, 900, 900)).expect("read"),
        document.selection().read(Rect::new(-300, -300, 900, 900)).expect("read")
    );
    session.command("raster.layer.mask from=hide").expect("hidden");
    assert!(picture(&session, whole).iter().all(|p| p.a == 0.0));
    session.command("raster.layer.mask from=reveal").expect("shown");
    session.command("raster.select.none").expect("none");
    let refused = session.command("raster.layer.mask from=selection").expect_err("nothing selected");
    assert!(refused.starts_with("Nothing is selected to make a mask from"), "{refused}");
    session.command("raster.layer.mask-remove").expect("removed");
    let none = session.command("raster.layer.mask-remove").expect("said");
    assert_eq!((none.said.as_str(), none.changed), ("Test picture has no mask.", Rect::EMPTY));
    assert_eq!(
        steps(&session),
        [
            "Marquee",
            "Feather",
            "Layer mask",
            "Invert selection",
            "Layer mask",
            "Layer mask",
            "Layer mask",
            "Select none",
            "Delete layer mask"
        ]
    );
}

#[test]
fn levels_curves_and_hue_saturation_are_adjustment_layers_as_raster_composites_them() {
    let mut session = opened(256);
    let whole = Rect::new(0, 0, 256, 256);
    let before = picture(&session, whole);
    let added = session
        .command("raster.adjust.levels input_black=0.1 input_white=0.8 gamma=1.4 output_black=0.05 output_white=0.95")
        .expect("added");
    assert_eq!(added.said, "Added a levels layer.");
    session.command("raster.adjust.curves points=0,0;0.3,0.2;0.7,0.85;1,1 channel=g").expect("added");
    session.command("raster.adjust.hue-saturation hue=30 saturation=0.4 lightness=-0.1").expect("added");
    // The same stack made by raster's own calls composites to the same picture, bit for bit.
    let mut oracle = session.document().expect("open").stack().clone();
    for id in [2, 3, 4] {
        oracle.remove(LayerId(id)).expect("removed");
    }
    let master =
        LevelsChannel { input_black: 0.1, input_white: 0.8, gamma: 1.4, output_black: 0.05, output_white: 0.95 };
    oracle
        .insert_adjustment(None, 1, "Levels", Adjustment::Levels(Levels { master, ..Levels::IDENTITY }))
        .expect("levels");
    let mut curves = Curves::identity();
    curves.green = vec![(0.0, 0.0), (0.3, 0.2), (0.7, 0.85), (1.0, 1.0)];
    oracle.insert_adjustment(None, 2, "Curves", Adjustment::Curves(curves)).expect("curves");
    let hue = HueSaturation { hue: 30.0, saturation: 0.4, lightness: -0.1 };
    oracle.insert_adjustment(None, 3, "Hue/Saturation", Adjustment::HueSaturation(hue)).expect("hue");
    let adjusted = picture(&session, whole);
    assert_eq!(adjusted, composite(&oracle, whole).expect("composited"));
    assert_ne!(adjusted, before);
    let said = state(&session);
    assert!(said.contains(r#""kind":"adjustment","blend":"normal","opacity":1,"visible":true,"mask":false,"adjust":{"kind":"levels","rgb":[0.1,0.8,1.4,0.05,0.95],"r":[0,1,1,0,1]"#), "{said}");
    assert!(
        said.contains(
            r#""adjust":{"kind":"curves","rgb":[[0,0],[1,1]],"r":[[0,0],[1,1]],"g":[[0,0],[0.3,0.2],[0.7,0.85],[1,1]]"#
        ),
        "{said}"
    );
    assert!(
        said.contains(r#""adjust":{"kind":"hue-saturation","hue":30,"saturation":0.4,"lightness":-0.1}"#),
        "{said}"
    );
    // Each new adjustment layer is chosen, and stands above the layer chosen before it.
    assert!(said.contains(r#""active":4"#), "{said}");
    assert_eq!(steps(&session), ["Levels", "Curves", "Hue/Saturation"]);
    for _ in 0..3 {
        session.command("raster.history.undo").expect("undone");
    }
    assert_eq!(picture(&session, whole), before);
}

#[test]
fn an_adjustment_layer_named_is_changed_in_the_one_channel_and_the_same_values_are_no_step() {
    let mut session = opened(128);
    session.command("raster.adjust.levels gamma=2").expect("added");
    session.command("raster.adjust.levels layer=2 channel=r input_white=0.5").expect("changed");
    let said = state(&session);
    assert!(said.contains(r#""rgb":[0,1,2,0,1],"r":[0,0.5,1,0,1],"g":[0,1,1,0,1]"#), "{said}");
    let same = session.command("raster.adjust.levels layer=2 channel=r input_white=0.5").expect("said");
    assert_eq!((same.said.as_str(), same.changed), ("Levels is set so already.", Rect::EMPTY));
    session.command("raster.adjust.curves points=0,0.1;1,0.9").expect("added");
    session.command("raster.adjust.curves layer=3 points=0,0;0.5,0.6;1,1 channel=b").expect("changed");
    assert!(
        state(&session)
            .contains(r#""rgb":[[0,0.1],[1,0.9]],"r":[[0,0],[1,1]],"g":[[0,0],[1,1]],"b":[[0,0],[0.5,0.6],[1,1]]"#)
    );
    assert_eq!(steps(&session), ["Levels", "Levels", "Curves", "Curves"]);
    // A layer of another kind is not changed into this one.
    for (line, starts) in [
        ("raster.adjust.curves layer=2", "Layer 2 adjusts something else, not curves"),
        ("raster.adjust.hue-saturation layer=3 hue=10", "Layer 3 adjusts something else, not hue and saturation"),
        ("raster.adjust.levels layer=1", "Test picture is not an adjustment layer"),
        ("raster.adjust.levels layer=9", "There is no layer 9."),
    ] {
        let refused = session.command(line).expect_err(line);
        assert!(refused.starts_with(starts), "{line}: {refused}");
    }
    assert_eq!(steps(&session).len(), 4);
}

#[test]
fn an_adjustment_added_while_a_selection_stands_is_masked_by_it() {
    let mut session = opened(300);
    let whole = Rect::new(0, 0, 300, 300);
    let before = picture(&session, whole);
    session.command("raster.select.marquee x0=0 y0=0 x1=150 y1=300").expect("selected");
    session.command("raster.adjust.hue-saturation saturation=-1").expect("added");
    assert!(state(&session).contains(r#""kind":"adjustment","blend":"normal","opacity":1,"visible":true,"mask":true"#));
    let after = picture(&session, whole);
    // Left of the marquee drained to grey; right of it as it was.
    let (left, right) = (after[100 * 300 + 50], after[100 * 300 + 250]);
    assert!((left.r - left.g).abs() < 1e-3 && (left.g - left.b).abs() < 1e-3, "{left:?}");
    assert_eq!(right, before[100 * 300 + 250]);
    assert_eq!(steps(&session), ["Marquee", "Hue/Saturation"]);
}

#[test]
fn a_stroke_on_an_adjustment_layer_is_refused_and_choosing_a_pixel_layer_paints_it() {
    let mut session = opened(200);
    session.command("raster.adjust.levels gamma=1.5").expect("added");
    let refused = session.stroke_begin("paint.brush radius=10").expect_err("no pixels");
    assert_eq!(refused, "Levels is no pixel layer, so a stroke has nothing to paint: choose a pixel layer first.");
    assert_eq!(session.command("raster.layer.choose layer=1").expect("chosen").said, "Strokes paint Test picture.");
    session.stroke_begin("paint.brush radius=10").expect("begun");
    session.stroke_to(&[50.0, 50.0, 1.0, 0.0, 0.0, 0.0, 120.0, 60.0, 1.0, 0.0, 0.0, 8.0]).expect("laid");
    session.stroke_end().expect("ended");
    assert_eq!(steps(&session), ["Levels", "Brush"]);
    assert_eq!(session.command("raster.layer.choose layer=2").expect("chosen").said, "Chose Levels.");
}

#[test]
fn a_curve_is_two_to_sixteen_points_x_y_within_0_to_1_and_anything_else_is_refused_in_a_sentence() {
    let mut session = opened(64);
    let sixteen: Vec<String> = (0..16).map(|i| format!("{},{}", f64::from(i) / 15.0, f64::from(i) / 15.0)).collect();
    session.command(&format!("raster.adjust.curves points={}", sixteen.join(";"))).expect("sixteen points");
    let seventeen: Vec<String> = (0..17).map(|i| format!("{},0.5", f64::from(i) / 16.0)).collect();
    // Seventeen points are refused by the session's own count, before any is read: its sentence, not raster's.
    assert_eq!(
        session.command(&format!("raster.adjust.curves points={}", seventeen.join(";"))).expect_err("seventeen"),
        "raster.adjust.curves's points is points written x,y with ; between, 2 to 16 of them."
    );
    let long = format!("0,0;{}1,1", "0.5,0.5;".repeat(200));
    for (points, why) in [
        (seventeen.join(";"), "seventeen points"),
        ("0,0".to_owned(), "one point"),
        (String::new(), "none"),
        ("0,0;1".to_owned(), "a lone number"),
        ("a,b;1,1".to_owned(), "not numbers"),
        ("NaN,0;1,1".to_owned(), "not a number"),
        ("0,0;inf,1".to_owned(), "infinite"),
        ("0,0;1e309,1".to_owned(), "past a double"),
        ("0,-0;1,-inf".to_owned(), "minus infinity"),
        ("0,0;0,1".to_owned(), "x not ascending"),
        ("0.5,0;0.2,1".to_owned(), "x going back"),
        ("0,0;2,1".to_owned(), "x past 1"),
        ("0,-0.1;1,1".to_owned(), "y below 0"),
        // Just outside 0 to 1, where narrowing to f32 would round each into it.
        ("0,0;1,1.00000001".to_owned(), "y a hair past 1"),
        ("0,0;1.00000001,1".to_owned(), "x a hair past 1"),
        ("-1e-50,0;1,1".to_owned(), "x a hair below 0"),
        ("0,-1e-50;1,1".to_owned(), "y a hair below 0"),
        ("0,0;0.00001,0.5;1,1".to_owned(), "points closer than raster takes"),
        (long, "longer than a parameter holds"),
    ] {
        let refused = session.command(&format!("raster.adjust.curves points={points}")).expect_err(why);
        assert!(refused.ends_with('.') && refused.len() > 20, "{why}: {refused}");
    }
    assert_eq!(steps(&session), ["Curves"]);
}

#[test]
fn a_layers_and_adjustments_numbers_are_checked_before_anything_is_changed() {
    let mut session = opened(64);
    for (line, why) in [
        ("raster.layer.opacity opacity=NaN", "not a number"),
        ("raster.layer.opacity opacity=inf", "infinite"),
        ("raster.layer.opacity opacity=1.5", "past 1"),
        ("raster.layer.opacity opacity=-0.01", "below 0"),
        ("raster.layer.opacity layer=1.5", "not a whole id"),
        ("raster.layer.opacity layer=-1", "a negative id"),
        ("raster.layer.opacity layer=4294967296", "past the largest id"),
        ("raster.layer.blend mode=dissolve", "no such mode"),
        ("raster.layer.blend mode=Multiply", "a mode's name as written"),
        ("raster.layer.move to=sideways", "no such place"),
        ("raster.layer.visible visible=yes", "not a truth"),
        ("raster.layer.remove layer=7", "no such layer"),
        ("raster.adjust.levels gamma=0.05", "gamma below 0.1"),
        ("raster.adjust.levels gamma=-inf", "gamma infinite"),
        ("raster.adjust.levels input_black=0.6 input_white=0.6", "black not below white"),
        ("raster.adjust.levels input_black=0.7 input_white=0.6", "black above white"),
        ("raster.adjust.levels output_white=1.0001", "past 1"),
        ("raster.adjust.hue-saturation hue=180.5", "hue past a half turn"),
        ("raster.adjust.hue-saturation saturation=-1.01", "below -1"),
        ("raster.adjust.hue-saturation lightness=NaN", "not a number"),
    ] {
        let refused = session.command(line).expect_err(why);
        assert!(refused.ends_with('.'), "{why}: {refused}");
    }
    assert!(steps(&session).is_empty());
    // At the edges, every value is taken.
    for line in [
        "raster.layer.opacity opacity=0",
        "raster.layer.opacity opacity=1",
        "raster.adjust.levels input_black=0 input_white=0.0001 gamma=0.1 output_black=1 output_white=0",
        "raster.adjust.levels gamma=10",
        "raster.adjust.hue-saturation hue=-180 saturation=-1 lightness=1",
        "raster.adjust.hue-saturation hue=180 saturation=1 lightness=-1",
    ] {
        session.command(line).expect(line);
    }
    assert_eq!(steps(&session).len(), 6);
}

#[test]
fn a_mask_already_so_is_said_and_no_step_and_what_could_be_redone_is_kept() {
    for from in ["reveal", "hide", "selection"] {
        let mut session = opened(300);
        if from == "selection" {
            session.command("raster.select.marquee x0=20 y0=30 x1=200 y1=250 shape=ellipse").expect("selected");
            session.command("raster.select.feather radius=4").expect("feathered");
        }
        session.command(&format!("raster.layer.mask from={from}")).expect("masked");
        // A stroke painted and undone: it waits to be redone.
        session.command("raster.select.none").expect("none");
        session.stroke_begin("paint.brush radius=12").expect("begun");
        session.stroke_to(&[40.0, 40.0, 1.0, 0.0, 0.0, 0.0, 160.0, 120.0, 1.0, 0.0, 0.0, 8.0]).expect("laid");
        session.stroke_end().expect("ended");
        session.command("raster.history.undo").expect("undone");
        if from == "selection" {
            // The selection it was made from, again: the undo of Select none.
            session.command("raster.history.undo").expect("undone");
        }
        let document = session.document().expect("open");
        let (undo, redo): (Vec<String>, Vec<String>) =
            (document.undo_labels().map(str::to_owned).collect(), document.redo_labels().map(str::to_owned).collect());
        assert!(
            redo.first().is_some_and(|step| step == "Brush") || redo.last().is_some_and(|step| step == "Brush"),
            "{from}: {redo:?}"
        );
        let again = session.command(&format!("raster.layer.mask from={from}")).expect("said");
        assert_eq!(
            (again.said.clone(), again.changed),
            (format!("Test picture is masked so already ({from})."), Rect::EMPTY),
            "{from}"
        );
        let document = session.document().expect("open");
        assert_eq!(document.undo_labels().map(str::to_owned).collect::<Vec<_>>(), undo, "{from}");
        assert_eq!(document.redo_labels().map(str::to_owned).collect::<Vec<_>>(), redo, "{from}");
        // Another mask is a step.
        let other = if from == "hide" { "reveal" } else { "hide" };
        session.command(&format!("raster.layer.mask from={other}")).expect("masked");
        assert_eq!(steps(&session).last().map(String::as_str), Some("Layer mask"), "{from}");
    }
}
