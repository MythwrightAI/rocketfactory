//! `raster.document.export`: the picture, its layers flattened, written as a TIFF or a PNG of the document's canvas,
//! handed to the page in numbered parts as it is written (the open-and-export design, *Export*, changes 4 to 6 and
//! conditions 2 and 4).
//!
//! An export is two steps, so that the panel can say what will happen before the press that starts it:
//!
//! - [`plan`] reads the line by the session's own rules ([`Line::parse`]), chooses a TIFF's compression where the line
//!   leaves it, refuses a raw TIFF known to pass the 1 GiB an export may be, and asks the readers' own limits whether
//!   this editor would open the file again: it will, it will not, or it may not, since a deflated size is known only
//!   once written.
//! - [`export`] writes it into [`Parts`] of 16 MiB, each handed on with its number, telling each row done. A writer
//!   that stops partway, for any reason, leaves its parts unfinished: the first part, which a whole file always
//!   includes and which is handed on last, never is, so the page never holds the parts of a file it could take for
//!   whole.

use std::io::{Error, ErrorKind, Result as IoResult, Seek, SeekFrom, Write};

use rocketfactory_core::Rect;
use rocketfactory_core::handle::{Cost, Handle, Kind, Param, Rung, Undo};
use rocketfactory_formats::{
    Depth, Encoding, Level, Parts, PngOptions, TiffCompression, TiffOptions, Written, png_header, png_watched,
    tiff_image, tiff_size, tiff_watched,
};
use rocketfactory_readers::{Header, reads_back};
use rocketfactory_session::{Line, Session};

use crate::opening::{FILE_CAP, MIB, read_options};

/// The export's handle, listed by the worker's manifest alone: the session never writes a file, and the native host
/// and the command line list the session's handles only.
pub const EXPORT: Handle = Handle {
    id: "raster.document.export",
    kind: Kind::Command,
    title: "Export",
    summary: "The picture, its layers flattened, as a TIFF or a PNG file of the canvas.",
    takes: &[],
    gives: None,
    params: &[
        Param::choice("format", "Format", &["tiff", "png"], 0),
        Param::scalar("depth", "Bits a sample", 8.0, 16.0, 8.0, 16.0),
        Param::choice("encoding", "Colours", &["srgb", "linear"], 0),
        Param::bool("alpha", "Alpha", true),
        Param::choice("compression", "Compression", &["auto", "raw", "deflate"], 0),
    ],
    rungs: &[Rung::Cpu],
    cost: Cost::PerPixel,
    undo: Undo::None,
    cases: &[],
};

/// The bytes of a part handed to the page.
pub const PART: usize = 16 << 20;

/// The most an export may be: past it the write fails as its destination fails, and a raw TIFF known to pass it is
/// refused before a byte is written.
pub const MOST_EXPORT: u64 = 1 << 30;

/// The samples below which every file our writers make of them stays under [`FILE_CAP`]: what they add (a header, a
/// directory, strip tables, a profile, deflate's worst growth) is under 8 MiB of the cap (the design's change 5).
pub const SAMPLES_THAT_FIT: u64 = 512 * MIB;

/// What a line asks to be written, its compression chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A TIFF.
    Tiff(TiffOptions),
    /// A PNG, always deflated.
    Png(PngOptions),
}

/// Whether this editor would open the file again, as the readers' own limits say before it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reopen {
    /// It will.
    Opens,
    /// It will not, and why: its samples or its tiles pass the readers' limits, or a raw file's known size passes the
    /// file cap.
    WillNot(String),
    /// Its size may pass the file cap, which only the finished size settles: a deflated TIFF or a PNG.
    MayNot(String),
}

/// An export, as the panel shows it before the press that starts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// What will be written.
    pub asked: Asked,
    /// The document's canvas, which is what is written.
    pub canvas: Rect,
    /// A raw TIFF's size, exactly, where a TIFF is asked for: the file written raw, or the size that chose deflate.
    pub raw: Option<u64>,
    /// How it is compressed, and why: "Raw, 512 MiB." or "Deflated: raw would be 923 MiB, past the 520 MiB this
    /// editor opens."
    pub compression: String,
    /// Whether it would open here again.
    pub reopen: Reopen,
}

/// What an export wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exported {
    /// The file's bytes, and the pixels with a sample clipped.
    pub written: Written,
    /// The parts handed on, numbered from 0.
    pub parts: u32,
    /// What the reply says: what was written, what was clipped, and whether it opens here again.
    pub said: String,
}

/// Reads `line` against [`EXPORT`] and says what it would write of `session`'s document, before anything is written.
///
/// # Errors
///
/// A sentence: no document open, the line refused by the session's rules, linear light or a compression asked of a
/// PNG, a size the writer refuses, or a raw TIFF known to pass [`MOST_EXPORT`].
pub fn plan(session: &Session, line: &str) -> Result<Plan, String> {
    let document = session.document().ok_or_else(|| "No document is open: open one first.".to_owned())?;
    let space = document.stack().working_space();
    let line = Line::parse(&EXPORT, line)?;
    let (width, height) = session.size();
    let canvas = Rect::new(0, 0, width as i32, height as i32);
    let depth = if line.scalar("depth") > 8.0 { Depth::Sixteen } else { Depth::Eight };
    let alpha = line.flag("alpha");
    let encoding = if line.text("encoding") == "linear" { Encoding::WorkingLinear } else { Encoding::Srgb };
    let compression = line.text("compression");
    let raw = TiffOptions { depth, alpha, encoding, compression: TiffCompression::None };
    let (asked, raw_size, said) = if line.text("format") == "png" {
        if encoding != Encoding::Srgb {
            return Err("A PNG is written in sRGB: linear light is offered for a TIFF only.".to_owned());
        }
        if compression == "raw" {
            return Err("A PNG is always deflated: compression is chosen for a TIFF only.".to_owned());
        }
        (Asked::Png(PngOptions { depth, alpha, level: Level::DEFAULT }), None, "Deflated, as every PNG is.".to_owned())
    } else {
        let size = tiff_size(space, canvas, raw).map_err(|refused| refused.to_string())?.unwrap_or(u64::MAX);
        let deflated = TiffOptions { compression: TiffCompression::Deflate(Level::DEFAULT), ..raw };
        match compression {
            "raw" if size > MOST_EXPORT => {
                return Err(format!(
                    "A raw TIFF of this picture would be {}, past the {} an export may be here: choose deflate.",
                    mib(size),
                    mib(MOST_EXPORT)
                ));
            }
            "raw" => (Asked::Tiff(raw), Some(size), format!("Raw, {}.", mib(size))),
            "deflate" => (Asked::Tiff(deflated), Some(size), "Deflated, as asked.".to_owned()),
            _ if size <= FILE_CAP => (Asked::Tiff(raw), Some(size), format!("Raw, {}.", mib(size))),
            _ => (
                Asked::Tiff(deflated),
                Some(size),
                format!("Deflated: raw would be {}, past the {} this editor opens.", mib(size), mib(FILE_CAP)),
            ),
        }
    };
    let reopen = reopen(asked, canvas, raw_size);
    Ok(Plan { asked, canvas, raw: raw_size, compression: said, reopen })
}

/// Whether a file of `asked` over `canvas` opens here again: the readers' own limits, asked of the header the writer is
/// about to write, then the file cap.
fn reopen(asked: Asked, canvas: Rect, raw: Option<u64>) -> Reopen {
    let header = match asked {
        Asked::Tiff(options) => Header::Tiff(tiff_image(canvas, options)),
        Asked::Png(options) => Header::Png(png_header(canvas, options)),
    };
    const WILL_NOT: &str = "This editor will not be able to open this file again";
    if let Err(refused) = reads_back(&header, &read_options()) {
        return Reopen::WillNot(format!("{WILL_NOT}: {refused}"));
    }
    let (depth, alpha) = match asked {
        Asked::Tiff(options) => (options.depth, options.alpha),
        Asked::Png(options) => (options.depth, options.alpha),
    };
    let samples = canvas.area() * if alpha { 4 } else { 3 } * depth.bytes() as u64;
    match (asked, raw) {
        (Asked::Tiff(TiffOptions { compression: TiffCompression::None, .. }), Some(size)) if size > FILE_CAP => {
            Reopen::WillNot(format!(
                "{WILL_NOT}: it will be {}, past the {} a file may be here.",
                mib(size),
                mib(FILE_CAP)
            ))
        }
        (Asked::Tiff(TiffOptions { compression: TiffCompression::None, .. }), _) => Reopen::Opens,
        _ if samples > SAMPLES_THAT_FIT => Reopen::MayNot(format!(
            "This editor may not be able to open this file again: its {} of samples, deflated, may pass the {} a \
             file may be here, which its finished size will say.",
            mib(samples),
            mib(FILE_CAP)
        )),
        _ => Reopen::Opens,
    }
}

/// Writes `plan` of `session`'s document into parts of `part` bytes, each handed to `hand` with its number, telling
/// `rows` each row done and the rows in all. Part 0 is handed on last. The file may be `most` bytes at most, which the
/// worker gives as [`MOST_EXPORT`].
///
/// # Errors
///
/// A sentence: no document open, the writer refusing or its destination failing (a part `hand` could not take, or
/// the file passing `most`). Whatever was handed on before is then no file: part 0 never was, and the page
/// lets the parts go.
pub fn export(
    session: &Session,
    plan: &Plan,
    part: usize,
    most: u64,
    hand: impl FnMut(u32, Vec<u8>) -> IoResult<()>,
    rows: &mut dyn FnMut(u32, u32),
) -> Result<Exported, String> {
    let document = session.document().ok_or_else(|| "No document is open: open one first.".to_owned())?;
    let stack = document.stack();
    let mut to = Capped { parts: Parts::new(part, hand), most };
    let written = match plan.asked {
        Asked::Tiff(options) => tiff_watched(stack, plan.canvas, options, &mut to, rows),
        Asked::Png(options) => png_watched(stack, plan.canvas, options, &mut to, rows),
    };
    // The parts are finished only after the writer's own `Ok`: on any failure they are dropped unfinished.
    let written = written.map_err(|refused| format!("The export failed, and no file was made: {refused}"))?;
    let parts = to.parts.finish().map_err(|refused| format!("The export failed, and no file was made: {refused}"))?;
    let said = said(plan, written, stack.entries().len());
    Ok(Exported { written, parts, said })
}

/// The reply: what was written, how many pixels had a colour clipped, and, where its size passes the file cap,
/// that it will not open here again.
fn said(plan: &Plan, written: Written, layers: usize) -> String {
    let (what, depth) = match plan.asked {
        Asked::Tiff(options) => {
            (if options.encoding == Encoding::Srgb { "TIFF" } else { "TIFF in linear light" }, options.depth)
        }
        Asked::Png(options) => ("PNG", options.depth),
    };
    let mut said = format!(
        "Exported {} × {} as {} {}-bit {what}: the picture, its {layers} layer{} flattened.",
        plan.canvas.width(),
        plan.canvas.height(),
        if depth == Depth::Eight { "an" } else { "a" },
        depth.bits(),
        if layers == 1 { "" } else { "s" }
    );
    match written.clipped {
        0 => said.push_str(" No colour was clipped."),
        1 => said.push_str(" 1 pixel had a colour clipped to what the file holds."),
        n => said.push_str(&format!(" {n} pixels had a colour clipped to what the file holds.")),
    }
    if written.bytes > FILE_CAP {
        said.push_str(&format!(
            " At {} it is past the {} a file may be here, so this editor will not open it again.",
            mib(written.bytes),
            mib(FILE_CAP)
        ));
    }
    said
}

/// `bytes` as a person reads them: in bytes below a mebibyte, then in mebibytes, whole or to a tenth below ten, and in
/// gibibytes where whole.
fn mib(bytes: u64) -> String {
    let mib = bytes as f64 / MIB as f64;
    if bytes < MIB {
        format!("{bytes} bytes")
    } else if bytes >= 1 << 30 && bytes.is_multiple_of(1 << 30) {
        format!("{} GiB", bytes >> 30)
    } else if mib < 10.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{} MiB", mib.round() as u64)
    }
}

/// Parts that refuse to grow past `most` bytes: a write that would end past it fails as the destination failing.
struct Capped<F: FnMut(u32, Vec<u8>) -> IoResult<()>> {
    parts: Parts<F>,
    most: u64,
}

impl<F: FnMut(u32, Vec<u8>) -> IoResult<()>> Write for Capped<F> {
    fn write(&mut self, bytes: &[u8]) -> IoResult<usize> {
        let at = self.parts.stream_position()?;
        if at + bytes.len() as u64 > self.most {
            return Err(Error::new(
                ErrorKind::FileTooLarge,
                format!("the file would pass the {} an export may be here", mib(self.most)),
            ));
        }
        self.parts.write(bytes)
    }

    fn flush(&mut self) -> IoResult<()> {
        self.parts.flush()
    }
}

impl<F: FnMut(u32, Vec<u8>) -> IoResult<()>> Seek for Capped<F> {
    fn seek(&mut self, to: SeekFrom) -> IoResult<u64> {
        self.parts.seek(to)
    }
}
