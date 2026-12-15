//! The layer stack as a plain value, and every refusal.

use rocketfactory_core::{Limits, Rect, Refusal};
use rocketfactory_raster::{Format, LayerId, Stack, StackError, TileSize};

use super::{rgba, stack};

fn names(stack: &Stack) -> Vec<&str> {
    stack.layers().iter().map(|layer| layer.name()).collect()
}

#[test]
fn layers_are_inserted_moved_and_removed_bottom_first_and_keep_their_ids() {
    let mut stack = stack(Format::F16, 64);
    let background = stack.insert(0, "background").expect("inserted");
    let top = stack.insert(1, "top").expect("inserted");
    let middle = stack.insert(1, "middle").expect("inserted");
    assert_eq!(names(&stack), ["background", "middle", "top"]);
    assert_eq!([background, top, middle].map(|id| stack.place(id)), [Some(0), Some(2), Some(1)]);
    let layer = stack.layer(middle).expect("the layer");
    assert_eq!((layer.opacity(), layer.fill(), layer.visible(), layer.locked()), (1.0, 1.0, true, false));

    stack.fill_region(top, Rect::new(0, 0, 100, 100), rgba(1.0, 0.0, 0.0, 1.0)).expect("painted");
    // Moving says what looks different: the layer's tiles; moving to where it is changes nothing.
    assert_eq!(stack.move_to(top, 0), Ok(Rect::new(0, 0, 128, 128)));
    assert_eq!(names(&stack), ["top", "background", "middle"]);
    assert_eq!(stack.move_to(top, 0), Ok(Rect::EMPTY));
    assert_eq!(stack.move_to(middle, 1), Ok(Rect::EMPTY), "an empty layer has nothing to draw again");
    assert_eq!(names(&stack), ["top", "middle", "background"]);

    assert_eq!(stack.remove(top), Ok(Rect::new(0, 0, 128, 128)));
    assert_eq!(stack.layer(top), None);
    // An id is never given again by the same stack, even after its layer is gone.
    let again = stack.insert(2, "again").expect("inserted");
    assert!(![background, top, middle].contains(&again));
    assert_eq!(names(&stack), ["middle", "background", "again"]);
}

#[test]
fn opacity_fill_visibility_lock_and_name_are_set_and_held_to_their_ranges() {
    let mut stack = stack(Format::U16, 32);
    let id = stack.insert(0, "layer").expect("inserted");
    stack.set_opacity(id, 0.5).expect("set");
    stack.set_fill(id, 0.25).expect("set");
    stack.set_visible(id, false).expect("set");
    stack.rename(id, "renamed").expect("set");
    let layer = stack.layer(id).expect("the layer");
    assert_eq!((layer.opacity(), layer.fill(), layer.visible(), layer.name()), (0.5, 0.25, false, "renamed"));
    for bad in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(matches!(stack.set_opacity(id, bad), Err(StackError::NotAFraction { what: "opacity", .. })));
        assert!(matches!(stack.set_fill(id, bad), Err(StackError::NotAFraction { what: "fill", .. })));
    }
    assert_eq!(stack.layer(id).expect("the layer").opacity(), 0.5, "a refused change changes nothing");
}

#[test]
fn a_locked_layer_refuses_its_pixels_opacity_fill_and_removal_and_allows_the_rest() {
    let mut stack = stack(Format::F16, 32);
    let id = stack.insert(0, "locked").expect("inserted");
    stack.fill_region(id, Rect::new(0, 0, 10, 10), rgba(0.5, 0.5, 0.5, 1.0)).expect("painted before locking");
    stack.set_locked(id, true).expect("locked");
    let before = stack.clone();
    let refused = [
        stack.write(id, Rect::new(0, 0, 1, 1), &[rgba(1.0, 1.0, 1.0, 1.0)]),
        stack.fill_region(id, Rect::new(0, 0, 5, 5), rgba(1.0, 1.0, 1.0, 1.0)),
        stack.clear_region(id, Rect::new(0, 0, 5, 5)),
        stack.set_opacity(id, 0.5),
        stack.set_fill(id, 0.5),
        stack.remove(id),
    ];
    for result in refused {
        assert_eq!(result, Err(StackError::Locked(id)));
    }
    assert_eq!(stack, before, "nothing changed");
    let other = stack.insert(1, "other").expect("inserted");
    stack.set_visible(id, false).expect("hidden");
    stack.rename(id, "still locked").expect("renamed");
    stack.move_to(id, 1).expect("moved");
    assert_eq!(stack.place(other), Some(0));
    stack.set_locked(id, false).expect("unlocked");
    stack.remove(id).expect("removed once unlocked");
}

#[test]
fn each_refusal_is_a_sentence_and_changes_nothing() {
    let mut stack =
        stack(Format::F16, 32).with_limits(Limits { layers: 2, pixels: 10_000, tiles: 8, ..Limits::DEFAULT });
    let a = stack.insert(0, "a").expect("inserted");
    let gone = LayerId(99);
    let before = stack.clone();
    let cases: Vec<(Result<Rect, StackError>, &str)> = vec![
        (stack.remove(gone), "Layer 99 is not in this stack: it was removed, or is another's."),
        (stack.move_to(a, 1), "There is no place 1 in the stack: the places run from 0 (the bottom) to 0."),
        (stack.set_opacity(a, 2.0), "A layer's opacity is a number from 0 to 1, and 2 is not."),
        (
            stack.write(a, Rect::new(0, 0, 3, 3), &[rgba(1.0, 1.0, 1.0, 1.0); 4]),
            "The region holds 9 pixels, and 4 were given: give one for each, row by row.",
        ),
        (
            // 101 × 100 pixels: past 10,000 in one change, refused before a tile is made.
            stack.fill_region(a, Rect::new(0, 0, 101, 100), rgba(1.0, 1.0, 1.0, 1.0)),
            "The change was not made: it asks for 10100 pixels, and the stack allows at most 10000.",
        ),
        (
            // 160 × 60 pixels reach 5 × 2 tiles of 32: past 8 in one layer.
            stack.fill_region(a, Rect::new(0, 0, 160, 60), rgba(1.0, 1.0, 1.0, 1.0)),
            "The change was not made: it asks for 10 tiles, and the stack allows at most 8.",
        ),
    ];
    for (result, sentence) in cases {
        assert_eq!(result.expect_err("refused").to_string(), sentence);
    }
    assert_eq!(stack, before);
    stack.insert(1, "b").expect("the second layer");
    let past = stack.insert(2, "c").expect_err("past two layers");
    assert_eq!(past, StackError::PastLimit(Refusal::PastLimit { what: "layers", asked: Some(3), limit: 2 }));
    assert_eq!(
        stack.insert(5, "d").expect_err("no such place").to_string(),
        "There is no place 5 in the stack: the places run from 0 (the bottom) to 2."
    );
    assert_eq!(
        TileSize::new(100).expect_err("not a power of two").to_string(),
        "A tile is a power of two from 32 to 1024 pixels a side, and 100 is not."
    );
    assert!(TileSize::new(16).is_err() && TileSize::new(2048).is_err() && TileSize::new(1024).is_ok());
    assert_eq!(TileSize::default(), TileSize::DEFAULT);
    assert_eq!(TileSize::DEFAULT.bytes(), 512 * 1024);
}

#[test]
fn a_stack_is_a_plain_value_that_a_change_to_a_copy_never_reaches() {
    let mut stack = stack(Format::F16, 64);
    let id = stack.insert(0, "layer").expect("inserted");
    stack.fill_region(id, Rect::new(0, 0, 300, 300), rgba(0.1, 0.2, 0.3, 1.0)).expect("filled");
    let copy = stack.clone();
    stack.write(id, Rect::new(5, 5, 6, 6), &[rgba(1.0, 0.0, 0.0, 1.0)]).expect("written");
    assert_ne!(stack, copy);
    assert_eq!(
        copy.layer(id).expect("the copy's layer").pixels().get(5, 5).r,
        Format::F16.decode(Format::F16.encode(0.1))
    );
    fn shared<T: Send + Sync + Clone + PartialEq>() {}
    shared::<Stack>();
}
