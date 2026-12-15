//! Groups nested in the stack, the locks that hold them, the refusals, and every change undone.

use rocketfactory_core::{Limits, Rect};
use rocketfactory_raster::{BlendMode, Document, Entry, Format, LayerId, MaskDepth, Stack, StackError};

use super::{rgba, stack};

/// The stack's entries as names, groups opened in brackets, adjustment layers starred, bottom first.
fn outline(entries: &[Entry]) -> String {
    let names: Vec<String> = entries
        .iter()
        .map(|entry| match entry {
            Entry::Group(group) => format!("{}[{}]", group.name(), outline(group.children())),
            Entry::Adjustment(adjustment) => format!("{}*", adjustment.name()),
            Entry::Layer(layer) => layer.name().to_owned(),
        })
        .collect();
    names.join(" ")
}

/// A change to make as one step.
type Change = Box<dyn FnOnce(&mut Stack) -> Result<Rect, StackError>>;

/// background, then group a holding one and group b, which holds two.
fn nested() -> (Stack, [LayerId; 5]) {
    let mut stack = stack(Format::F16, 32);
    let background = stack.insert(0, "background").expect("inserted");
    let a = stack.insert_group(None, 1, "a").expect("inserted");
    let one = stack.insert_layer(Some(a), 0, "one").expect("inserted");
    let b = stack.insert_group(Some(a), 1, "b").expect("inserted");
    let two = stack.insert_layer(Some(b), 0, "two").expect("inserted");
    (stack, [background, a, one, b, two])
}

#[test]
fn groups_nest_and_entries_are_inserted_moved_and_removed_anywhere() {
    let (mut stack, [background, a, one, b, two]) = nested();
    assert_eq!(outline(stack.entries()), "background a[one b[two]]");
    assert_eq!(stack.layers().iter().map(|l| l.name()).collect::<Vec<_>>(), ["background", "one", "two"]);
    assert_eq!(
        [background, a, one, b, two].map(|id| stack.parent(id)),
        [None, None, Some(a), Some(a), Some(b)].map(Some)
    );
    assert_eq!(stack.place(two), Some(0));
    let group = stack.group(a).expect("a group");
    assert!(group.pass_through() && group.visible() && !group.locked() && group.mask().is_none());
    assert_eq!((group.opacity(), group.blend()), (1.0, BlendMode::Normal));
    assert_eq!(stack.layer(a), None, "a group is not a layer");

    stack.fill_region(two, Rect::new(0, 0, 10, 10), rgba(1.0, 0.0, 0.0, 1.0)).expect("painted");
    // Out of two groups to the top of the stack, then back into a, under one.
    assert_eq!(stack.move_into(two, None, 2), Ok(Rect::new(0, 0, 32, 32)));
    assert_eq!(outline(stack.entries()), "background a[one b[]] two");
    stack.move_into(two, Some(a), 0).expect("moved back");
    assert_eq!(outline(stack.entries()), "background a[two one b[]]");
    stack.move_to(b, 0).expect("moved within a");
    assert_eq!(outline(stack.entries()), "background a[b[] two one]");
    assert_eq!(stack.move_into(a, Some(b), 0), Err(StackError::IntoItself(a)));
    assert_eq!(stack.move_into(a, Some(a), 0), Err(StackError::IntoItself(a)));
    assert_eq!(stack.move_into(one, Some(a), 3), Err(StackError::NoSuchPlace { index: 3, places: 3 }));
    // A group taken away takes everything in it; its ids are never given again.
    assert_eq!(stack.remove(a), Ok(Rect::new(0, 0, 32, 32)));
    assert_eq!(outline(stack.entries()), "background");
    assert_eq!(stack.entry(two), None);
    let again = stack.insert_group(None, 1, "again").expect("inserted");
    assert!(again.0 > two.0);
}

#[test]
fn a_locked_group_holds_everything_in_it() {
    let (mut stack, [_, a, one, b, two]) = nested();
    stack.set_locked(a, true).expect("locked");
    let before = stack.clone();
    let refused = [
        stack.fill_region(two, Rect::new(0, 0, 4, 4), rgba(1.0, 1.0, 1.0, 1.0)),
        stack.set_opacity(a, 0.5),
        stack.set_blend(one, BlendMode::Screen),
        stack.add_mask(b, MaskDepth::U8, true),
        stack.set_pass_through(b, false),
        stack.move_to(one, 1),
        stack.move_into(two, None, 0),
        stack.remove(one),
        stack.remove(a),
        stack.insert_layer(Some(b), 0, "more").map(|_| Rect::EMPTY),
    ];
    for result in refused {
        assert_eq!(result, Err(StackError::Locked(a)));
    }
    assert_eq!(stack, before, "nothing changed");
    // What a lock leaves alone: showing, hiding, renaming, moving the locked group itself, unlocking.
    stack.set_visible(two, false).expect("hidden");
    stack.rename(one, "renamed").expect("renamed");
    stack.move_to(a, 0).expect("moved");
    stack.set_locked(a, false).expect("unlocked");
    // A group with a locked entry in it is not removed whole.
    stack.set_locked(two, true).expect("locked");
    assert_eq!(stack.remove(a), Err(StackError::Locked(two)));
    stack.set_locked(two, false).expect("unlocked");
    stack.remove(a).expect("removed");
}

#[test]
fn a_change_for_the_other_kind_of_entry_or_past_a_limit_is_refused_in_a_sentence() {
    let limits = Limits { layers: 6, depth: 2, ..Limits::DEFAULT };
    let mut stack = stack(Format::U16, 32).with_limits(limits);
    let outer = stack.insert_group(None, 0, "outer").expect("inserted");
    let inner = stack.insert_group(Some(outer), 0, "inner").expect("inserted");
    let layer = stack.insert_layer(Some(inner), 0, "deep").expect("inserted");
    let cases: Vec<(Result<Rect, StackError>, &str)> = vec![
        (
            stack.set_fill(outer, 0.5),
            "Entry 1 is not a pixel layer: only a pixel layer has pixels or fill, and only a layer is clipped.",
        ),
        (
            stack.write(inner, Rect::new(0, 0, 1, 1), &[rgba(1.0, 1.0, 1.0, 1.0)]),
            "Entry 2 is not a pixel layer: only a pixel layer has pixels or fill, and only a layer is clipped.",
        ),
        (
            stack.set_clipped(outer, true),
            "Entry 1 is not a pixel layer: only a pixel layer has pixels or fill, and only a layer is clipped.",
        ),
        (
            stack.set_pass_through(layer, false),
            "Entry 3 is a layer, and only a group holds other entries or is pass-through.",
        ),
        (
            stack.insert_layer(Some(layer), 0, "inside a layer").map(|_| Rect::EMPTY),
            "Entry 3 is a layer, and only a group holds other entries or is pass-through.",
        ),
        (stack.fill_mask(layer, Rect::new(0, 0, 2, 2), 0.0), "Entry 3 has no mask: add one first."),
        (stack.remove_mask(inner), "Entry 2 has no mask: add one first."),
        (stack.move_into(outer, Some(inner), 0), "Group 1 cannot be moved into itself or into a group in it."),
        (
            stack.insert_group(Some(inner), 0, "too deep").map(|_| Rect::EMPTY),
            "Refused before anything was allocated: it asks for 3 levels of nesting, and the stack allows at most 2.",
        ),
        (
            stack.write_mask(layer, Rect::new(0, 0, 2, 2), &[1.0]),
            "The region holds 4 pixels, and 1 were given: give one for each, row by row.",
        ),
    ];
    for (result, sentence) in cases {
        assert_eq!(result.expect_err("refused").to_string(), sentence);
    }
    // Moving a group deeper counts its own depth: inner (one level) into a new group inside outer would be three.
    let side = stack.insert_group(Some(outer), 1, "side").expect("inserted");
    assert!(matches!(stack.move_into(inner, Some(side), 0), Err(StackError::PastLimit(_))));
    // Entries in groups count toward the stack's limit of layers.
    stack.insert(1, "five").expect("the fifth entry");
    stack.insert(2, "six").expect("the sixth entry");
    assert!(matches!(stack.insert(3, "seven"), Err(StackError::PastLimit(_))));
}

#[test]
fn every_change_to_groups_masks_and_clipping_is_one_step_undone_and_redone() {
    let (stack, [background, a, one, b, two]) = nested();
    let mut document = Document::new(stack);
    let mut seen = vec![document.stack().clone()];
    let changes: Vec<(&str, Change)> = vec![
        ("Paint", Box::new(move |s: &mut Stack| s.fill_region(one, Rect::new(0, 0, 40, 40), rgba(0.2, 0.4, 0.6, 1.0)))),
        ("Paint", Box::new(move |s: &mut Stack| s.fill_region(two, Rect::new(5, 5, 20, 20), rgba(0.9, 0.1, 0.1, 1.0)))),
        ("Isolate", Box::new(move |s: &mut Stack| s.set_pass_through(a, false))),
        ("Group mode", Box::new(move |s: &mut Stack| s.set_blend(a, BlendMode::Multiply))),
        ("Group opacity", Box::new(move |s: &mut Stack| s.set_opacity(b, 0.5))),
        ("Mask", Box::new(move |s: &mut Stack| s.add_mask(one, MaskDepth::U16, true))),
        ("Mask paint", Box::new(move |s: &mut Stack| s.fill_mask(one, Rect::new(0, 0, 8, 8), 0.25))),
        ("Mask write", Box::new(move |s: &mut Stack| s.write_mask(one, Rect::new(8, 0, 10, 1), &[0.5, 0.75]))),
        ("Group mask", Box::new(move |s: &mut Stack| s.add_mask(a, MaskDepth::U8, false))),
        ("Clip", Box::new(move |s: &mut Stack| s.set_clipped(two, true))),
        ("Out of b", Box::new(move |s: &mut Stack| s.move_into(two, Some(a), 1))),
        ("No mask", Box::new(move |s: &mut Stack| s.remove_mask(one))),
        ("Remove", Box::new(move |s: &mut Stack| s.remove(b))),
        ("Hide", Box::new(move |s: &mut Stack| s.set_visible(background, false))),
    ];
    let count = changes.len();
    for (label, change) in changes {
        document.change(label, change).unwrap_or_else(|e| panic!("{label}: {e}"));
        seen.push(document.stack().clone());
    }
    for expected in seen.iter().rev().skip(1) {
        let undone = document.undo().expect("a step");
        assert_eq!(document.stack(), expected, "after undoing {}", undone.label);
    }
    for expected in seen.iter().skip(1) {
        document.redo().expect("a step");
        assert_eq!(document.stack(), expected);
    }
    assert_eq!(document.undo_labels().count(), count);
}
