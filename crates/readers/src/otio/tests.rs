//! The interchange's reader charged exactly what it keeps.

use rocketfactory_timeline::{BLOCK, Clip, DISSOLVE, Item, Items, Marker, Media, MediaId, Sequence, Track};

use crate::timeline::{CHECKED, SHARED, TRACKED};

use std::sync::Arc;

use super::parse::Thing;
use super::*;

/// One clip on a track, with a marker and a reference, each saying `more` beside what it must.
fn charged(clip: &str, marker: &str, track: &str, reference: &str) -> u64 {
    let time = "{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":0.0}";
    let one = "{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":1.0}";
    let range = format!("{{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":{time},\"duration\":{one}}}");
    let text = format!(
        "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"children\":[{{\"OTIO_SCHEMA\":\"Track.1\",\
         \"kind\":\"Video\"{track},\"children\":[{{\"OTIO_SCHEMA\":\"Clip.2\"{clip},\"source_range\":{range},\
         \"markers\":[{{\"OTIO_SCHEMA\":\"Marker.2\",\"marked_range\":{range}{marker}}}],\
         \"media_references\":{{\"m\":{{\"OTIO_SCHEMA\":\"ExternalReference.1\"{reference}}}}}}}]}}]}}}}"
    );
    parts(text.as_bytes(), &TimelineLimits::DEFAULT).unwrap_or_else(|why| panic!("{why}\n{text}")).3
}

/// What a file leaves out costs what it costs said empty: a clip's name, a marker's name, comment and colour, a
/// track's name, and a reference's name and target. Each is made into the timeline the same way, empty or not, and
/// an empty text read is no block of its own.
#[test]
fn what_is_left_out_costs_what_is_said_empty() {
    let empty = |keys: &[&str]| keys.iter().map(|key| format!(",\"{key}\":\"\"")).collect::<String>();
    let base = charged("", "", "", "");
    assert_eq!(charged(&empty(&["name"]), "", "", ""), base);
    assert_eq!(charged("", &empty(&["name", "comment", "color"]), "", ""), base);
    assert_eq!(charged("", "", &empty(&["name"]), ""), base);
    assert_eq!(charged("", "", "", &empty(&["name", "target_url"])), base);
}

/// A file of one track of `items`, on a sequence at 24 frames and 48,000 samples.
fn track_of(items: &str) -> String {
    format!(
        "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"metadata\":{{\"rocketfactory\":{{\"rate\":\"24/1\",\"samples\":48000}}}},\
         \"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"children\":[{items}]}}}}"
    )
}

fn kept(text: &str) -> u64 {
    parts(text.as_bytes(), &TimelineLimits::DEFAULT).unwrap_or_else(|why| panic!("{why}\n{text}")).3
}

const RANGE: &str = "{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\
                     \"value\":0.0},\"duration\":{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":1.0}}";

fn clip() -> String {
    format!(
        "{{\"OTIO_SCHEMA\":\"Clip.2\",\"source_range\":{RANGE},\"media_references\":{{\"m\":\
         {{\"OTIO_SCHEMA\":\"ExternalReference.1\"}}}}}}"
    )
}

fn video(items: &[String]) -> String {
    format!("{{\"OTIO_SCHEMA\":\"Track.1\",\"kind\":\"Video\",\"children\":[{}]}}", items.join(","))
}

/// One clip more costs exactly what it keeps: its object as read and its texts, its reference and the room of the
/// list it is kept in, its item twice over and its ids, the clip, its name, its lists of effects and markers, and its
/// part of the checks' sets.
#[test]
fn a_clip_is_charged_exactly_what_it_keeps() {
    let (one, two) = (kept(&track_of(&video(&[clip()]))), kept(&track_of(&video(&[clip(), clip()]))));
    let thing = size_of::<Thing>() + BLOCK;
    let read = 2 * thing + ("Clip.2".len() + BLOCK) + ("ExternalReference.1".len() + BLOCK) + (1 + BLOCK);
    let references = 4 * size_of::<(String, Thing)>() + BLOCK;
    let item = 3 * size_of::<Item>() + 3 * size_of::<u64>();
    let made = size_of::<Clip>() + SHARED + BLOCK + (2 * size_of::<usize>() + BLOCK) + CHECKED + 2 * (SHARED + BLOCK);
    assert_eq!(two - one, (read + references + item + made) as u64);
}

/// One empty track more costs exactly what it keeps: its object as read and its texts, the track, its name, its list
/// of runs, and its part of the checks' sets.
#[test]
fn a_track_is_charged_exactly_what_it_keeps() {
    let (one, two) = (kept(&track_of(&video(&[]))), kept(&track_of(&[video(&[]), video(&[])].join(","))));
    let read = size_of::<Thing>() + BLOCK + ("Track.1".len() + BLOCK) + ("Video".len() + BLOCK);
    let made = size_of::<Track>() + SHARED + BLOCK + (2 * size_of::<usize>() + BLOCK) + TRACKED + Items::cost(0);
    assert_eq!(two - one, (read + made) as u64);
}

/// One clip more that is a stack of its own costs exactly what it keeps: the stack as read, with its texts and the
/// room of its list; the track and the clip inside it, as one more of each costs; the sequence it is made, its name,
/// its list of markers and the room of its list of tracks; and the clip that shows it, with its name of two bytes.
#[test]
fn a_nested_sequence_is_charged_exactly_what_it_keeps() {
    let stack = format!(
        "{{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":\"ab\",\"source_range\":{RANGE},\
         \"metadata\":{{\"rocketfactory\":{{\"rate\":\"24/1\",\"samples\":48000}}}},\"children\":[{}]}}",
        video(&[clip()])
    );
    let (one, two) =
        (kept(&track_of(&video(std::slice::from_ref(&stack)))), kept(&track_of(&video(&[stack.clone(), stack]))));
    let (thing, name) = (size_of::<Thing>() + BLOCK, 2 * size_of::<usize>() + BLOCK);
    let room = 4 * size_of::<Thing>() + BLOCK;
    let read = thing + ("Stack.1".len() + BLOCK) + (2 + BLOCK) + ("24/1".len() + BLOCK) + room;
    let track = thing + ("Track.1".len() + BLOCK) + ("Video".len() + BLOCK) + room;
    let track = track + size_of::<Track>() + SHARED + BLOCK + name + TRACKED + Items::cost(1);
    // The block its items are tidied into, charged per item as they are read.
    let items = BLOCK;
    let clip = 2 * thing + ("Clip.2".len() + BLOCK) + ("ExternalReference.1".len() + BLOCK) + (1 + BLOCK);
    let clip = clip + 4 * size_of::<(String, Thing)>() + BLOCK + 3 * size_of::<Item>() + 3 * size_of::<u64>();
    let made = size_of::<Clip>() + SHARED + BLOCK + CHECKED + 2 * (SHARED + BLOCK);
    let sequence = size_of::<Sequence>() + SHARED + BLOCK + (name + 2) + (SHARED + BLOCK);
    let tracks = 4 * size_of::<Arc<Track>>() + BLOCK;
    let shows = 3 * size_of::<Item>() + 3 * size_of::<u64>() + made + (name + 2);
    // The clip inside, with its empty name.
    let inner = made + name;
    let all = read + track + items + clip + inner + sequence + tracks + shows;
    assert_eq!(two - one, all as u64);
}

/// One marker more costs exactly what it keeps: its object as read, its marker twice over (as made and as sorted
/// into its clip's list), and its three texts as names of their own, each block with its rounding.
#[test]
fn a_marker_is_charged_exactly_what_it_keeps() {
    let marker = "{\"OTIO_SCHEMA\":\"Marker.2\",\"marked_range\":{\"OTIO_SCHEMA\":\"TimeRange.1\",\
                  \"start_time\":{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":0.0},\
                  \"duration\":{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":0.0}}}";
    let one = charged("", "", "", "");
    let two = charged("", &format!("}},{}", &marker[..marker.len() - 1]), "", "");
    let name = 2 * size_of::<usize>() + BLOCK;
    let expected = size_of::<Thing>() + BLOCK + 2 * size_of::<Marker>() + 3 * name + "Marker.2".len() + BLOCK;
    assert_eq!(two - one, expected as u64);
}

/// A clip of `target`, as `clip()` but with a place of its own.
fn clip_of(target: &str) -> String {
    clip().replace("\"ExternalReference.1\"", &format!("\"ExternalReference.1\",\"target_url\":\"{target}\""))
}

/// One media more costs exactly what it keeps: its place kept twice while media are found and once as a name in the
/// timeline, its empty name as a name, its entries here and among the parts, each in a list that grows by doubling.
#[test]
fn a_media_is_charged_exactly_what_it_keeps() {
    let one = kept(&track_of(&video(&[clip_of("a"), clip_of("a")])));
    let two = kept(&track_of(&video(&[clip_of("a"), clip_of("b")])));
    let name = |len| 2 * size_of::<usize>() + len + BLOCK;
    let key = 2 * (1 + BLOCK) + name(1) + name(0) + 2 * size_of::<build::Key>();
    let media = 2 * size_of::<(MediaId, Media)>() + 2 * size_of::<build::Found>();
    assert_eq!(two - one, (key + media) as u64);
}

/// A thing not read costs what is read of it, its place on the track, and what is said of it: the saying and its text.
#[test]
fn what_is_said_of_a_thing_not_read_is_charged() {
    let one = kept(&track_of(&video(&[clip()])));
    let two = kept(&track_of(&video(&[clip(), "{\"OTIO_SCHEMA\":\"Foo.1\"}".to_owned()])));
    let read = size_of::<Thing>() + BLOCK + ("Foo.1".len() + BLOCK);
    let item = 3 * size_of::<Item>() + 3 * size_of::<u64>();
    let said = 2 * size_of::<Unread>() + ("Foo.1".len() + BLOCK);
    assert_eq!(two - one, (read + item + said) as u64);
}

/// What is said of a dissolve's name, a time warp switched off and the stack switched off is charged, its text too:
/// each file differs from the one beside it only in what is said, the texts read being of one length.
#[test]
fn what_is_said_of_a_switch_or_a_dissolves_name_is_charged() {
    let said = |own: usize| (2 * size_of::<Unread>() + own + BLOCK) as u64;
    let stack = |enabled: &str| {
        kept(&format!(
            "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"metadata\":{{\"rocketfactory\":{{\"rate\":\"24/1\",\"samples\":48000}}}},\
             \"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":\"abc\",\"enabled\":{enabled},\"children\":[]}}}}"
        ))
    };
    assert_eq!(stack("false") - stack("true"), said(3));
    let warp = |enabled: &str| {
        let effect = format!(
            ",\"name\":\"abc\",\"effects\":[{{\"OTIO_SCHEMA\":\"LinearTimeWarp.1\",\"time_scalar\":2.0,\"enabled\":{enabled}}}]"
        );
        kept(&track_of(&video(&[clip().replacen("\"Clip.2\"", &format!("\"Clip.2\"{effect}"), 1)])))
    };
    assert_eq!(warp("false") - warp("true"), said(3));
    let dissolve = |name: &str| {
        let turn = format!(
            "{{\"OTIO_SCHEMA\":\"Transition.1\",\"name\":\"{name}\",\"transition_type\":\"SMPTE_Dissolve\",\
             \"in_offset\":{{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":0.0}},\
             \"out_offset\":{{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":24.0,\"value\":0.0}}}}"
        );
        kept(&track_of(&video(&[clip(), turn, clip()])))
    };
    let other = "x".repeat(DISSOLVE.len());
    assert_eq!(dissolve(&other) - dissolve(DISSOLVE), said(DISSOLVE.len()));
}

/// Every step of a fraction past what its numbers hold gives nothing, never a number wrapped; and a rate is held to the
/// most a frame rate may be however a file lists it.
#[test]
fn a_fraction_past_its_numbers_is_nothing() {
    use super::numbers::{Q, exact, fraction};
    let (most, least, one) = (Q { num: i128::MAX, den: 1 }, Q { num: i128::MIN + 1, den: 1 }, Q { num: 1, den: 1 });
    assert_eq!(most.plus(one), None);
    assert_eq!(least.minus(one.plus(one).expect("two")), None);
    assert_eq!(most.times(most), None);
    assert_eq!(one.over(Q { num: 1, den: i128::MAX }).and_then(|it| it.times(most)), None);
    assert_eq!(one.over(Q::ZERO), None);
    assert_eq!(Q::new(i128::MIN, -1), None);
    assert_eq!(most.steps(Q { num: 1, den: 2 }), None);
    assert_eq!(exact(1e300), None);
    assert_eq!(fraction("1/4611686018427387904"), None);
    assert_eq!(fraction("2199023255552/1"), None);
    assert!(fraction("24000/1001").is_some());
}

/// The rates a file lists are charged the list they are kept in, as long as the list it said.
#[test]
fn the_rates_listed_are_charged() {
    let with = |rates: &str| {
        kept(&format!(
            "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"metadata\":{{\"rocketfactory\":{{\"rate\":\"24/1\",\"samples\":48000,\
             \"rates\":[{rates}]}}}},\"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"children\":[]}}}}"
        ))
    };
    let (none, three) = (with(""), with("\"1/1\",\"2/1\",\"3/1\""));
    let read = 3 * ("1/1".len() + BLOCK) + (4 * size_of::<String>() + BLOCK);
    assert_eq!(three - none, (read + 3 * size_of::<rocketfactory_core::time::FrameRate>() + BLOCK) as u64);
}

/// The steps a file of `text` takes, and its bytes.
fn steps(text: &str) -> (u64, u64) {
    let read = parts(text.as_bytes(), &TimelineLimits::DEFAULT).unwrap_or_else(|why| panic!("{why}"));
    (read.4, text.len() as u64)
}

/// A file of one video track of `items`, its metadata saying `meta` beside a rate and samples.
fn file_of(meta: &str, items: &[String]) -> String {
    format!(
        "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"metadata\":{{\"rocketfactory\":{{\"rate\":\"24/1\",\"samples\":48000{meta}}}}},\
         \"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"children\":[{}]}}}}",
        video(items)
    )
}

/// Files of `n` things made to take the most steps a thing: clips of one name each a media of its own rate, so each
/// is joined past all before it; stacks whose range is null, each found among the sequences made; and times at rates
/// a long list holds, each found in it.
fn shaped(shape: &str, n: usize) -> String {
    // A second long, at any rate.
    let range = |rate: &str| {
        format!(
            "{{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":{{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":{rate},\
             \"value\":0.0}},\"duration\":{{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":{rate},\"value\":{rate}}}}}"
        )
    };
    let clip = |rate: &str| {
        format!(
            "{{\"OTIO_SCHEMA\":\"Clip.2\",\"source_range\":{},\"media_references\":{{\"m\":\
             {{\"OTIO_SCHEMA\":\"ExternalReference.1\"}}}}}}",
            range(rate)
        )
    };
    match shape {
        "media" => file_of("", &(0..n).map(|k| clip(&format!("{}.0", k + 1))).collect::<Vec<_>>()),
        "nested" => file_of(
            "",
            &(0..n)
                .map(|_| {
                    format!(
                        "{{\"OTIO_SCHEMA\":\"Stack.1\",\"source_range\":null,\"metadata\":{{\"rocketfactory\":\
                         {{\"rate\":\"24/1\"}}}},\"children\":[{}]}}",
                        video(&[clip("24.0")])
                    )
                })
                .collect::<Vec<_>>(),
        ),
        _ => {
            let rates: Vec<String> = (0..n).map(|k| format!("\"{}/1001\"", 24_000 + k)).collect();
            let clips: Vec<String> = (0..n).map(|k| clip(&format!("{:?}", (24_000 + k) as f64 / 1001.0))).collect();
            file_of(&format!(",\"rates\":[{}]", rates.join(",")), &clips)
        }
    }
}

/// The work a file asks is held to its bytes: its steps, a thing visited, a step of the media's cursor, a sequence or
/// a listed rate looked at, are fewer than half its bytes, and no more than twice as many a byte at ten times the
/// things. A path that walked all before it for each thing (the cursor, the sequences, the rates) would take ten times
/// as many a byte at ten times the things, and is refused here: each such path is a planted fault.
#[test]
fn the_steps_a_file_takes_are_held_to_its_bytes() {
    for shape in ["media", "nested", "rates"] {
        let (small, small_bytes) = steps(&shaped(shape, 200));
        let (large, large_bytes) = steps(&shaped(shape, 2_000));
        eprintln!("{shape}: {small} steps for {small_bytes} bytes; {large} for {large_bytes}");
        assert!(large < large_bytes / 2, "{shape}: {large} steps for {large_bytes} bytes");
        // A rate found by halving takes a few steps more at ten times the rates; a walk would take ten times as many.
        let (a, b) = (large as f64 / large_bytes as f64, small as f64 / small_bytes as f64);
        assert!(a <= 2.0 * b, "{shape}: {a} steps a byte at 2,000 things, {b} at 200");
    }
}
