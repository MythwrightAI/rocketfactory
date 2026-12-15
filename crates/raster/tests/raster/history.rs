//! Undo and redo, and what a step costs.

use rocketfactory_core::Rect;
use rocketfactory_raster::{Document, Format, Memory, StackError, TileSize};

use super::{noise, rgba, stack};

/// A dab of `side` pixels square at `(x, y)`, of noise, so that no tile it touches folds to one colour.
fn dab(document: &mut Document, layer: rocketfactory_raster::LayerId, x: i32, y: i32, side: u32, seed: u64) -> Rect {
    let rect = Rect::at((x, y), side, side);
    let mut next = noise(seed);
    let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), 1.0)).collect();
    document.change("Brush", |stack| stack.write(layer, rect, &pixels)).expect("a dab")
}

#[test]
fn undo_and_redo_give_back_every_stack_and_each_steps_label_and_region() {
    let mut document = Document::new(stack(Format::F16, 32));
    let mut seen = vec![document.stack().clone()];
    let id = document.change("New layer", |stack| stack.insert(0, "paint").map(|_| Rect::EMPTY)).expect("inserted");
    assert_eq!(id, Rect::EMPTY);
    let layer = document.stack().layers()[0].id();
    seen.push(document.stack().clone());
    let painted = dab(&mut document, layer, -10, 20, 50, 1);
    seen.push(document.stack().clone());
    document.change("Opacity", |stack| stack.set_opacity(layer, 0.5)).expect("set");
    seen.push(document.stack().clone());
    document.change("New layer above", |stack| stack.insert(1, "above").map(|_| Rect::EMPTY)).expect("inserted");
    seen.push(document.stack().clone());
    assert_eq!(document.undo_labels().collect::<Vec<_>>(), ["New layer", "Brush", "Opacity", "New layer above"]);

    for (back, expected) in seen.iter().rev().skip(1).enumerate() {
        let undone = document.undo().expect("a step to undo");
        assert_eq!(document.stack(), expected, "{back} steps back, after {}", undone.label);
    }
    assert_eq!(document.undo(), None);
    assert_eq!(document.redo_labels().collect::<Vec<_>>(), ["New layer", "Brush", "Opacity", "New layer above"]);
    document.redo().expect("the layer again");
    let redone = document.redo().expect("the dab again");
    assert_eq!((redone.label.as_str(), redone.dirty), ("Brush", painted));
    assert_eq!(document.stack(), &seen[2]);
    // A new change drops what could have been redone.
    document.change("Fill", |stack| stack.set_fill(layer, 0.5)).expect("set");
    assert_eq!(document.redo(), None);
    assert_eq!(document.undo_labels().collect::<Vec<_>>(), ["New layer", "Brush", "Fill"]);
}

#[test]
fn a_change_that_fails_leaves_the_stack_as_it_was_and_adds_no_step() {
    let mut document = Document::new(stack(Format::U16, 32));
    document.change("New layer", |stack| stack.insert(0, "paint").map(|_| Rect::EMPTY)).expect("inserted");
    let layer = document.stack().layers()[0].id();
    let before = document.stack().clone();
    // It paints, and then fails: the paint does not stay.
    let failed = document.change("Half done", |stack| {
        stack.fill_region(layer, Rect::new(0, 0, 100, 100), rgba(1.0, 1.0, 1.0, 1.0))?;
        stack.set_opacity(layer, 3.0)
    });
    assert!(matches!(failed, Err(StackError::NotAFraction { .. })));
    assert_eq!(document.stack(), &before);
    assert_eq!(document.undo_labels().count(), 1);
}

#[test]
fn the_oldest_steps_are_let_go_past_the_history_s_length() {
    let mut document = Document::new(stack(Format::F16, 32)).with_history(3);
    document.change("New layer", |stack| stack.insert(0, "paint").map(|_| Rect::EMPTY)).expect("inserted");
    let layer = document.stack().layers()[0].id();
    for i in 0..5u8 {
        let label = format!("Opacity {i}");
        document.change(&label, |stack| stack.set_opacity(layer, f32::from(i) / 10.0)).expect("set");
    }
    assert_eq!(document.undo_labels().collect::<Vec<_>>(), ["Opacity 2", "Opacity 3", "Opacity 4"]);
    while document.undo().is_some() {}
    assert_eq!(document.stack().layer(layer).expect("still there").opacity(), 0.1);
    assert_eq!(Document::HISTORY, 100);
    let mut none = Document::new(stack(Format::F16, 32)).with_history(0);
    none.change("New layer", |stack| stack.insert(0, "paint").map(|_| Rect::EMPTY)).expect("inserted");
    assert_eq!(none.undo(), None);
}

#[test]
fn a_step_keeps_only_the_tiles_it_wrote_and_its_layers_map() {
    // A layer of 32 × 32 tiles of 32 pixels (1024 × 1024), every tile its own, and a second layer never touched.
    let mut document = Document::new(stack(Format::F16, 32));
    document
        .change("New layers", |stack| {
            stack.insert(0, "photo")?;
            stack.insert(1, "untouched").map(|_| Rect::EMPTY)
        })
        .expect("inserted");
    let photo = document.stack().layers()[0].id();
    dab(&mut document, photo, 0, 0, 1024, 3);
    let untouched = document.stack().layers()[1].id();
    document
        .change("Fill", |stack| stack.fill_region(untouched, Rect::new(0, 0, 1024, 1024), rgba(1.0, 1.0, 1.0, 1.0)))
        .expect("filled");
    let start = document.memory();
    assert_eq!((start.pixel_tiles, start.solid_tiles), (1024, 1024));
    assert_eq!(start.pixel_bytes, 1024 * 32 * 32 * 8);

    // A 20-pixel dab inside one tile copies that tile and the photo's map; one across a corner copies four.
    dab(&mut document, photo, 40, 40, 20, 4);
    let one = document.memory();
    assert_eq!(one.pixel_tiles - start.pixel_tiles, 1);
    assert_eq!(one.map_entries - start.map_entries, 1024, "the photo's map, copied once; the other shared");
    dab(&mut document, photo, 90, 90, 20, 5);
    assert_eq!(document.memory().pixel_tiles - one.pixel_tiles, 4);

    // Undone, the steps' tiles are still held for redo; a new change lets them go.
    document.undo();
    document.undo();
    assert_eq!(document.memory().pixel_tiles, one.pixel_tiles + 4);
    document.change("Hide", |stack| stack.set_visible(untouched, false)).expect("hidden");
    let after = document.memory();
    assert_eq!(after.pixel_tiles, start.pixel_tiles, "no tile is copied for a change of a layer's properties");
    assert_eq!(after.map_entries, start.map_entries, "nor any map");
    assert_eq!(after.bytes(), after.pixel_bytes + after.map_bytes);
}

#[test]
fn a_hundred_brush_sized_steps_cost_the_tiles_they_touched_and_no_more() {
    // 100 dabs of 64 pixels at places of their own on a 2048-square photo of 64-pixel tiles: each touches 1, 2 or 4
    // tiles, and the history holds exactly those, once each, beside the photo's map once a step.
    let mut document = Document::new(stack(Format::F16, 64));
    document.change("New layer", |stack| stack.insert(0, "photo").map(|_| Rect::EMPTY)).expect("inserted");
    let photo = document.stack().layers()[0].id();
    dab(&mut document, photo, 0, 0, 2048, 9);
    let start = document.memory();
    let mut next = noise(11);
    let mut touched = 0;
    for i in 0..100 {
        let (x, y) = ((next() * 1984.0) as i32, (next() * 1984.0) as i32);
        let rect = dab(&mut document, photo, x, y, 64, 100 + i);
        touched += document.stack().layers()[0].pixels().tiles_reached(rect);
    }
    let memory: Memory = document.memory();
    assert_eq!(memory.stacks, 101);
    assert_eq!((memory.pixel_tiles - start.pixel_tiles) as u64, touched);
    assert_eq!(memory.pixel_bytes - start.pixel_bytes, touched * TileSize::new(64).expect("64").bytes() as u64);
    assert_eq!(memory.map_entries - start.map_entries, 100 * 32 * 32);
}
