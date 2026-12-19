//! The kept seeds and crashes, each listed by name: `./check` holds every file under `fuzz/corpus/` and
//! `fuzz/crashes/` to its line here, so none is kept and left out of the run. The seeds are files the writers made (a timeline's, the timeline crate), and two
//! layered documents of no layers built by hand, which no writer here makes, each a file its reader reads; a crash, once found, is kept here and read or refused on every run after.

/// PNG's seeds.
pub(crate) const PNG: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/png/rgb-16.png"),
    include_bytes!("../../fuzz/corpus/png/rgb-8-stored.png"),
    include_bytes!("../../fuzz/corpus/png/rgba-16.png"),
    include_bytes!("../../fuzz/corpus/png/rgba-8.png"),
];
/// PNG's kept crashes.
pub(crate) const PNG_CRASHES: &[&[u8]] =
    &[include_bytes!("../../fuzz/crashes/png/one-pixel-wide-a-tile-for-every-256-rows.png")];
/// TIFF's seeds.
pub(crate) const TIFF: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/tiff/rgb-16-linear-p3-raw.tif"),
    include_bytes!("../../fuzz/corpus/tiff/rgb-8-deflate.tif"),
    include_bytes!("../../fuzz/corpus/tiff/rgba-16-deflate.tif"),
    include_bytes!("../../fuzz/corpus/tiff/rgba-8-raw.tif"),
];
/// TIFF's kept crashes.
pub(crate) const TIFF_CRASHES: &[&[u8]] = &[
    include_bytes!("../../fuzz/crashes/tiff/a-thousand-strips-over-one-stream-of-nothing.tif"),
    include_bytes!("../../fuzz/crashes/tiff/four-billion-samples-and-no-depths.tif"),
];
/// The layered format's seeds.
pub(crate) const PSD: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/psd/composite-rgb-8-packed.psd"),
    include_bytes!("../../fuzz/corpus/psd/composite-rgb-8-raw.psd"),
    include_bytes!("../../fuzz/corpus/psd/layers-16.psd"),
    include_bytes!("../../fuzz/corpus/psd/layers-8.psd"),
];
/// The layered format's kept crashes.
pub(crate) const PSD_CRASHES: &[&[u8]] = &[
    include_bytes!("../../fuzz/crashes/psd/layer-no-wider-than-nothing-and-as-tall-as-the-plane.psd"),
    include_bytes!("../../fuzz/crashes/psd/mask-edges-the-whole-plane.psd"),
];
/// The timeline document's seeds.
pub(crate) const TIMELINE: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/timeline/everything.json"),
    include_bytes!("../../fuzz/corpus/timeline/three-clips.json"),
];
/// The timeline document's kept crashes.
pub(crate) const TIMELINE_CRASHES: &[&[u8]] =
    &[include_bytes!("../../fuzz/crashes/timeline/a-transition-before-the-least-beside-one-that-opens.json")];
/// SVG's seeds: written by hand as programs write them, and one the writer made.
pub(crate) const SVG: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/svg/paths.svg"),
    include_bytes!("../../fuzz/corpus/svg/shapes.svg"),
    include_bytes!("../../fuzz/corpus/svg/styles.svg"),
    include_bytes!("../../fuzz/corpus/svg/uses.svg"),
    include_bytes!("../../fuzz/corpus/svg/linear.svg"),
    include_bytes!("../../fuzz/corpus/svg/radial.svg"),
];
/// SVG's kept crashes.
pub(crate) const SVG_CRASHES: &[&[u8]] = &[
    include_bytes!("../../fuzz/crashes/svg/symbol-view-box-past-a-number.svg"),
    include_bytes!("../../fuzz/crashes/svg/a-height-of-its-box-shape-underflowing-to-nothing.svg"),
];
/// The seeds of a timeline in OpenTimelineIO's shape: two the timeline crate wrote, and one as another tool writes one.
pub(crate) const OTIO: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/otio/another-tool.otio"),
    include_bytes!("../../fuzz/corpus/otio/carried.otio"),
    include_bytes!("../../fuzz/corpus/otio/everything.otio"),
];
/// The kept crashes of a timeline in OpenTimelineIO's shape.
pub(crate) const OTIO_CRASHES: &[&[u8]] = &[
    include_bytes!("../../fuzz/crashes/otio/written-again-with-a-media-of-no-length.otio"),
    include_bytes!("../../fuzz/crashes/otio/a-start-of-two-to-the-61-at-a-rate-of-two-to-the-minus-62.otio"),
    include_bytes!("../../fuzz/crashes/otio/a-length-of-two-to-the-56-at-a-rate-of-two-to-the-minus-55.otio"),
    include_bytes!("../../fuzz/crashes/otio/a-media-of-two-to-the-61-at-a-rate-of-two-to-the-minus-62.otio"),
    include_bytes!("../../fuzz/crashes/otio/a-first-frame-of-minus-two-to-the-60-at-three-a-second.otio"),
    include_bytes!("../../fuzz/crashes/otio/a-start-written-at-its-own-rate-past-two-to-the-36.otio"),
];
/// The seeds of a movie, written by the readers' tests from values (`tests/readers/movies.rs`).
pub(crate) const MP4: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/mp4/b-frames-sync-and-an-edit.mp4"),
    include_bytes!("../../fuzz/corpus/mp4/sound-of-one-size.mp4"),
    include_bytes!("../../fuzz/corpus/mp4/co64-and-moov-after-mdat.mp4"),
    include_bytes!("../../fuzz/corpus/mp4/all-intra-and-mdat-to-the-end.mp4"),
    include_bytes!("../../fuzz/corpus/mp4/b-frames-of-signed-offsets.mp4"),
];
/// The kept crashes of a movie: none yet.
pub(crate) const MP4_CRASHES: &[&[u8]] = &[];
