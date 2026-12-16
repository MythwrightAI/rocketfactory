//! The table of boxes: well formed, and what the MP4 reader of card rocketfactory-76 names, parent by parent.

use rocketfactory_media::mp4::{BOXES, Fate, Holds, Need, Needed, Parent, needed, once, row};

#[test]
fn no_box_is_named_twice_under_one_parent() {
    for (at, it) in BOXES.iter().enumerate() {
        assert!(
            BOXES[at + 1..].iter().all(|other| (other.parent, other.name) != (it.parent, it.name)),
            "{:?} under {:?} is named twice",
            it.name,
            it.parent
        );
    }
}

#[test]
fn every_parent_of_a_row_is_a_box_of_the_table_that_holds_boxes_or_entries() {
    for it in BOXES {
        if let Parent::In(parent) = it.parent {
            let holder =
                BOXES.iter().find(|other| other.name == parent).unwrap_or_else(|| panic!("{parent:?} is no row"));
            assert_ne!(holder.holds, Holds::Fields, "{parent:?} holds fields, yet {:?} stands in it", it.name);
        }
    }
}

#[test]
fn a_box_refused_or_passed_over_is_never_needed_and_a_group_needed_is_of_boxes_under_one_parent() {
    for it in BOXES {
        if it.fate != Fate::Read {
            assert_eq!(it.need, Need::No, "{:?}", it.name);
        }
        if let Need::OneOf(group) = it.need {
            assert!(group.contains(&it.name));
            for name in group {
                assert_eq!(row(it.parent, *name).map(|other| other.need), Some(it.need));
            }
        }
    }
}

#[test]
fn a_full_box_names_the_versions_read() {
    for name in [b"mvhd", b"tkhd", b"elst", b"mdhd", b"ctts"] {
        assert_eq!(BOXES.iter().find(|it| &it.name == name).map(|it| it.versions), Some(&[0u8, 1][..]));
    }
    for name in [b"hdlr", b"dref", b"stsd", b"stts", b"stsc", b"stsz", b"stco", b"co64", b"stss", b"vmhd", b"smhd"] {
        assert_eq!(BOXES.iter().find(|it| &it.name == name).map(|it| it.versions), Some(&[0u8][..]));
    }
}

// What the reader of card rocketfactory-76 names under each parent, as its lane stands (its `track.rs` and `scan.rs`):
// these become the table's when the reader takes them from it, and must not change in that move.

#[test]
fn the_boxes_given_once_under_each_parent_are_the_readers() {
    let names = |parent| once(parent).collect::<Vec<_>>();
    assert_eq!(names(Parent::Top), [*b"ftyp", *b"moov"]);
    assert_eq!(names(Parent::In(*b"moov")), [*b"mvhd"]);
    assert_eq!(names(Parent::In(*b"trak")), [*b"tkhd", *b"mdia", *b"edts"]);
    assert_eq!(names(Parent::In(*b"edts")), [*b"elst"]);
    assert_eq!(names(Parent::In(*b"mdia")), [*b"mdhd", *b"hdlr", *b"minf"]);
    assert_eq!(names(Parent::In(*b"minf")), [*b"dinf", *b"stbl"]);
    assert_eq!(names(Parent::In(*b"dinf")), [*b"dref"]);
    assert_eq!(
        names(Parent::In(*b"stbl")),
        [*b"stsd", *b"stts", *b"ctts", *b"stsc", *b"stsz", *b"stco", *b"co64", *b"stss"]
    );
}

const CHUNKS: &[[u8; 4]] = &[*b"stco", *b"co64"];

#[test]
fn the_boxes_needed_under_each_parent_are_the_readers() {
    let names = |parent| needed(parent).collect::<Vec<_>>();
    assert_eq!(names(Parent::Top), [Needed::Box(*b"ftyp"), Needed::Box(*b"moov")]);
    assert_eq!(names(Parent::In(*b"moov")), [Needed::Box(*b"mvhd")]);
    assert_eq!(names(Parent::In(*b"trak")), [Needed::Box(*b"tkhd"), Needed::Box(*b"mdia")]);
    assert_eq!(names(Parent::In(*b"edts")), []);
    assert_eq!(names(Parent::In(*b"mdia")), [Needed::Box(*b"mdhd"), Needed::Box(*b"hdlr"), Needed::Box(*b"minf")]);
    assert_eq!(names(Parent::In(*b"minf")), [Needed::Box(*b"dinf"), Needed::Box(*b"stbl")]);
    assert_eq!(names(Parent::In(*b"dinf")), [Needed::Box(*b"dref")]);
    assert_eq!(
        names(Parent::In(*b"stbl")),
        [
            Needed::Box(*b"stsd"),
            Needed::Box(*b"stts"),
            Needed::Box(*b"stsc"),
            Needed::Box(*b"stsz"),
            Needed::OneOf(CHUNKS),
        ]
    );
}

#[test]
fn the_boxes_refused_by_name_are_the_readers_each_with_what_it_is() {
    let refused: Vec<_> = BOXES
        .iter()
        .filter_map(|it| match it.fate {
            Fate::Refused(what) => Some((it.name, it.parent, what)),
            Fate::Read | Fate::Passed => None,
        })
        .collect();
    assert_eq!(
        refused,
        [
            (*b"moof", Parent::Top, "part of a fragmented movie"),
            (*b"mfra", Parent::Top, "part of a fragmented movie"),
            (*b"mvex", Parent::In(*b"moov"), "part of a fragmented movie"),
            (*b"cmov", Parent::In(*b"moov"), "compressed movie header"),
            (*b"stz2", Parent::In(*b"stbl"), "table of sample sizes in fewer than 32 bits"),
            (*b"encv", Parent::In(*b"stsd"), "encrypted sample entry"),
            (*b"enca", Parent::In(*b"stsd"), "encrypted sample entry"),
            (*b"sinf", Parent::Entry, "protected sample entry"),
        ]
    );
}

#[test]
fn a_box_the_muxer_writes_for_players_is_passed_over_and_one_no_row_names_is_not_on_the_table() {
    assert_eq!(row(Parent::In(*b"minf"), *b"vmhd").map(|it| it.fate), Some(Fate::Passed));
    assert_eq!(row(Parent::In(*b"minf"), *b"smhd").map(|it| it.fate), Some(Fate::Passed));
    assert_eq!(row(Parent::In(*b"moov"), *b"udta"), None);
    assert_eq!(row(Parent::Top, *b"mvhd"), None);
}
