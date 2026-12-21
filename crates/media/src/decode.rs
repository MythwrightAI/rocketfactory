//! A video decoder behind a single asynchronous boundary. A backend may await a browser or an isolated helper.
//! No system codec runs in the engine. The backend must bound its own work, picture storage and in-flight queue.

use crate::mp4::Description;
use std::fmt;

/// One compressed access unit. The number, unique even at equal presentation times, travels back with the picture.
#[derive(Debug)]
pub struct Packet {
    /// Zero-based sample in decode order.
    pub number: u64,
    /// Presentation time in track ticks.
    pub presentation: i64,
    /// Whether this is a random access point.
    pub sync: bool,
    /// Just this sample's bytes.
    pub bytes: Vec<u8>,
}

/// One output. Dropping the last owner of the frame must release its resources.
#[derive(Debug)]
pub struct Picture<F> {
    /// The input packet's number.
    pub number: u64,
    /// Bytes to charge for retaining this frame, including storage outside Rust.
    pub bytes: u64,
    /// Backend-specific picture or handle.
    pub frame: F,
}

/// A decoder of independent runs of samples, one picture per sample.
pub trait Decoder {
    /// An owned picture, usable after the next reset.
    type Frame;

    /// Start clean even after cancellation or failure. Consume the packets once in order, starting at a sync
    /// sample. Drain delayed pictures before returning. Output order is free. A backend can use the packet
    /// number as an opaque codec timestamp. Pull packets only as queue space permits.
    ///
    /// # Errors
    ///
    /// Propagate input and output errors immediately. Report codec failures even during drain.
    fn decode(
        &mut self,
        description: &Description,
        packets: &mut dyn Iterator<Item = Result<Packet, DecodeError>>,
        output: &mut dyn FnMut(Picture<Self::Frame>) -> Result<(), DecodeError>,
    ) -> impl Future<Output = Result<(), DecodeError>>;
}

/// Why a seek or decode failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// No picture covers the request.
    Outside,
    /// No random access point precedes or equals the target.
    NoSync,
    /// Unsupported track, description or change of configuration within a run.
    Unsupported,
    /// Index, compressed input or decoder resource limit.
    Limit,
    /// A read failed.
    Source,
    /// The codec rejected the bitstream.
    Corrupt,
    /// The decoder or its device failed.
    Failed,
    /// The operation was cancelled.
    Cancelled,
    /// Missing, duplicate, uncharged or unexpected output.
    Output,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Outside => "No picture covers that position.",
            Self::NoSync => "There is no sync sample from which to decode that picture.",
            Self::Unsupported => "The decoder cannot use this track or sample description.",
            Self::Limit => "The seek exceeds a resource limit.",
            Self::Source => "The compressed sample could not be read.",
            Self::Corrupt => "The decoder rejected the compressed data.",
            Self::Failed => "The decoder failed.",
            Self::Cancelled => "Decoding was cancelled.",
            Self::Output => "The decoder did not return one measured picture per input sample.",
        })
    }
}

impl std::error::Error for DecodeError {}
