//! The selection as a host draws it (card rocketfactory-50): its edge for marching ants and its cells for a tinted
//! mask, found as it changes; and what the selection's handles refuse.

use rocketfactory_core::Rect;
use rocketfactory_session::{MOST_CELLS, MOST_RUNS, Session};

use super::opened;

/// The runs of an outline, each `M x y H x` or `M x y V y`, as numbers.
fn runs(outline: &str) -> Vec<(char, i64, i64, i64)> {
    outline
        .split('M')
        .filter(|run| !run.is_empty())
        .map(|run| {
            let (start, end) = run.split_once(['H', 'V']).expect("a run along a side");
            let kind = if run.contains('H') { 'H' } else { 'V' };
            let (x, y) = start.split_once(' ').expect("x and y");
            (kind, x.parse().expect("x"), y.parse().expect("y"), end.parse().expect("its end"))
        })
        .collect()
}

#[test]
fn a_box_selected_is_drawn_as_its_four_sides_and_its_cells_say_what_is_selected() {
    let mut session = opened(300);
    assert!(session.selection_picture().is_none(), "nothing selected, nothing drawn");
    session.command("raster.select.marquee x0=40 y0=30 x1=200 y1=180").expect("selected");
    let picture = session.selection_picture().expect("drawn");
    // The grid covers the selection's tiles, a cell a pixel; the edge is the box's four sides, exactly.
    assert_eq!(
        (picture.rect, picture.step, picture.background, picture.dense),
        (Rect::new(0, 0, 256, 256), 1, 0, false)
    );
    let mut sides = runs(&picture.outline);
    sides.sort_unstable();
    assert_eq!(sides, [('H', 40, 30, 200), ('H', 40, 180, 200), ('V', 40, 30, 180), ('V', 200, 30, 180)]);
    let cell = |x: u32, y: u32| picture.cells[(y * picture.width + x) as usize];
    assert_eq!((cell(40, 30), cell(199, 179), cell(39, 30), cell(200, 100)), (255, 255, 0, 0));
    // Inverted, everything outside the tiles is selected: the grid is the whole document, and the edge is the box and
    // the document's own sides.
    session.command("raster.select.invert").expect("inverted");
    let picture = session.selection_picture().expect("drawn");
    assert_eq!((picture.rect, picture.background), (Rect::new(0, 0, 300, 300), 255));
    let sides = runs(&picture.outline);
    assert_eq!(sides.len(), 8, "{sides:?}");
    assert!(sides.contains(&('H', 0, 0, 300)) && sides.contains(&('V', 300, 0, 300)), "{sides:?}");
    // Undone, the picture is the box's again; none selected, none drawn.
    session.command("raster.history.undo").expect("undone");
    assert_eq!(session.selection_picture().expect("drawn").background, 0);
    session.command("raster.select.none").expect("none");
    assert!(session.selection_picture().is_none());
}

#[test]
fn a_large_selection_is_drawn_on_cells_of_several_pixels_and_a_speckled_one_on_coarser_cells_or_not_at_all() {
    let mut session = Session::default();
    session.command("raster.document.open-test-image width=3000 height=2000 seed=2").expect("opened");
    session.command("raster.select.marquee x0=100 y0=100 x1=2900 y1=1900 shape=ellipse").expect("selected");
    let picture = session.selection_picture().expect("drawn");
    assert!(picture.width <= MOST_CELLS && picture.height <= MOST_CELLS && picture.step == 3, "{:?}", picture.rect);
    assert!(!picture.dense && !picture.outline.is_empty());
    // The wand over the test picture's noise, anywhere: speckled, its edge drawn on coarser cells, or not drawn.
    session.command("raster.select.wand x=1500 y=1000 tolerance=0.1 contiguous=false").expect("selected");
    let picture = session.selection_picture().expect("drawn");
    assert!(runs(&picture.outline).len() <= MOST_RUNS, "{} runs", runs(&picture.outline).len());
    assert!(
        picture.dense || picture.outline_step > picture.step,
        "a speckled edge on coarser cells: {}",
        picture.outline_step
    );
    assert!(picture.json().contains(&format!("\"dense\":{}", picture.dense)));
}

#[test]
fn a_lasso_past_what_a_parameter_holds_and_a_transform_to_nothing_are_refused_in_sentences() {
    let mut session = opened(300);
    let points: Vec<String> = (0..200).map(|i| format!("{},{}", 10 + i, 10 + (i * 7) % 100)).collect();
    let line = format!("raster.select.lasso points={}", points.join(";"));
    let refused = session.command(&line).expect_err("too long");
    assert!(refused.contains("more than the 1024") && refused.contains("Shift") && refused.ends_with('.'), "{refused}");
    let refused = session.command("raster.select.transform sx=0").expect_err("flattened");
    assert!(refused.ends_with('.'), "{refused}");
    assert!(session.state_json().contains(r#""undo":[]"#), "nothing was done");
}
