//! Every file of the suite against its pinned line, and the files resvg draws at their own size through `picture`.

use std::collections::HashMap;

use rocketfactory_readers::svg;

use crate::manifest::{self, Entry};
use crate::outcomes::{self, Outcome, Pinned};
use crate::pictures::{self, options};
use crate::rule;

/// The name a file drawn through `picture` itself is pinned under.
fn through(name: &str) -> String {
    format!("{name} (through picture)")
}

/// What a file resvg draws at its own size comes to through `picture`, which lays in linear light, unencoded.
fn through_picture(entry: &Entry) -> Outcome {
    let (png, width, height) = entry.reference.expect("a file of extra/ with a reference");
    let stack = match svg::picture(entry.svg, &options()) {
        Ok(stack) => stack,
        Err(why) => return Outcome::Refused(outcomes::refused(&why)),
    };
    let size = svg::read(entry.svg, options().space, &options().svg).expect("read once already").drawing.size;
    let canvas = (size.0.ceil() as u32, size.1.ceil() as u32);
    if canvas != (width, height) {
        let figures = format!("size {}x{} against {width}x{height}", canvas.0, canvas.1);
        return Outcome::Differs { figures, sampling: Err("its size is not its reference's".into()) };
    }
    let (ours, reference) = (pictures::linear(&stack, width, height), pictures::reference(png, width, height));
    let figures = rule::compare(&ours, &reference);
    if figures.passes() {
        return Outcome::Drawn;
    }
    Outcome::Differs { figures: figures.to_string(), sampling: rule::sampling(&ours, &reference) }
}

fn pins() -> HashMap<String, Pinned> {
    outcomes::pinned().into_iter().map(|pin| (pin.name.to_string(), pin)).collect()
}

/// Natively, with `RF_SAY_OUTCOMES` set, every line as it now is, for the author to read (never written for them).
fn say(name: &str, pin: Option<&Pinned>, outcome: &Outcome) {
    if std::env::var_os("RF_SAY_OUTCOMES").is_some() {
        let kind = pin.and_then(|p| p.third.filter(|_| p.differs())).unwrap_or("<kind>");
        match outcome {
            Outcome::Differs { figures, sampling } => {
                let may = if sampling.is_ok() { "may be sampling" } else { "not sampling" };
                println!("{name}\tdiffers\t{kind}\t{figures}\t<sentence> ({may})");
            }
            other => println!("{name}\t{}", other.said()),
        }
    }
}

#[test]
fn every_file_of_the_suite_is_drawn_as_its_reference_or_refused_as_pinned() {
    let pins = pins();
    let (mut ran, mut wrong) = (0, Vec::new());
    for (index, entry) in manifest::entries().iter().enumerate() {
        let pin = pins.get(entry.name);
        if !manifest::drawn_here(index, pin.is_some_and(Pinned::differs)) {
            continue;
        }
        ran += 1;
        let outcome = outcomes::of_entry(entry);
        say(entry.name, pin, &outcome);
        let Some(pin) = pin else {
            wrong.push(format!("{} has no line in outcomes.txt; it is now `{}`", entry.name, outcome.said()));
            continue;
        };
        let linear = pin.third == Some("blending")
            && pictures::read(entry.svg).is_ok_and(|svg| pictures::gradients(&svg.drawing.items));
        if let Err(why) = outcomes::holds(pin, &outcome, entry.reference.is_some(), linear) {
            wrong.push(why);
        }
    }
    assert!(wrong.is_empty(), "{} of the {ran} files drawn are not as pinned:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn outcomes_pin_every_file_of_the_manifest_once_and_in_its_order() {
    let entries = manifest::entries();
    let extra: Vec<String> =
        entries.iter().filter(|e| e.own_size() && e.reference.is_some()).map(|e| through(e.name)).collect();
    let mut wanted: Vec<String> = entries.iter().map(|e| e.name.to_string()).collect();
    wanted.extend(extra);
    let pinned: Vec<String> = outcomes::pinned().iter().map(|p| p.name.to_string()).collect();
    for (i, (pin, want)) in pinned.iter().zip(&wanted).enumerate() {
        assert_eq!(pin, want, "line {} of outcomes.txt names {pin:?} where the manifest's order has {want:?}", i + 1);
    }
    assert_eq!(pinned.len(), wanted.len(), "outcomes.txt has {} lines for {} files", pinned.len(), wanted.len());
}

#[test]
fn the_manifest_holds_the_whole_suite_and_says_which_have_a_reference() {
    let entries = manifest::entries();
    let referenced = entries.iter().filter(|e| e.reference.is_some()).count();
    let own = entries.iter().filter(|e| e.own_size()).count();
    assert_eq!((entries.len(), referenced, own), (1862, 1856, 12), "files, those with a reference, those of extra/");
}

#[test]
fn picture_draws_the_suites_own_size_files_as_resvg_does() {
    let pins = pins();
    let (mut drawn, mut wrong) = (0, Vec::new());
    for entry in manifest::entries().iter().filter(|e| e.own_size() && e.reference.is_some()) {
        let name = through(entry.name);
        let outcome = through_picture(entry);
        drawn += usize::from(!matches!(outcome, Outcome::Refused(_)));
        let pin = pins.get(&name);
        say(&name, pin, &outcome);
        match pin {
            None => wrong.push(format!("{name} has no line in outcomes.txt; it is now `{}`", outcome.said())),
            Some(pin) => wrong.extend(outcomes::holds(pin, &outcome, true, true).err()),
        }
    }
    assert!(drawn > 0, "picture drew none of the files resvg draws at their own size, so this tests nothing");
    assert!(wrong.is_empty(), "through picture, not as pinned:\n{}", wrong.join("\n"));
}
