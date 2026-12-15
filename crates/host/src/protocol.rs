//! What the host and its starter say to each other over the host's standard input and output: each message a
//! little-endian length of four bytes and then that many bytes. A request is one of the [`Request`]s as a line; a reply
//! is a status byte (0 done, 1 refused) and its payload: text, or for a frame its statistics as JSON, a line break, and
//! its pixels.

use std::io::{self, Read, Write};

/// The most bytes one message may hold: a frame of 8192 × 4096 pixels and a little more.
pub const MOST_MESSAGE: usize = (1 << 27) + 4096;

/// The most a request may hold: a command is a line, so a few KiB is plenty, and a request claiming more is refused
/// before it is read, so a starter's fault never makes the host hold more. [`MOST_MESSAGE`] is for replies.
pub const MOST_REQUEST: usize = 16 * 1024;

/// What a starter asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// The manifest of the handles it answers, as JSON.
    Manifest,
    /// A command: a handle's id and its parameters as `name=value` words.
    Command(String),
    /// The session's state as JSON.
    State,
    /// Make up to `most` tiles of a view: `x y scale width height`.
    Make([f32; 3], [u32; 2], u32),
    /// A frame of a view: `x y scale width height`.
    Frame([f32; 3], [u32; 2]),
    /// Begin a stroke: a brush's handle id and its parameters as `name=value` words.
    StrokeBegin(String),
    /// The stroke's pointer samples since the last, six numbers each: x, y, pressure, tilt across, tilt down, time.
    StrokeTo(Vec<f32>),
    /// End the stroke, one undo step.
    StrokeEnd,
    /// The selection as a host draws it: its numbers and edge as a line of JSON (`null` where nothing is selected),
    /// then its cells, a byte each.
    Selection,
    /// Stop serving.
    Stop,
}

impl Request {
    /// The request as its line.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Manifest => "manifest".to_owned(),
            Self::Command(line) => format!("command {line}"),
            Self::State => "state".to_owned(),
            Self::Make([x, y, s], [w, h], most) => format!("make {x} {y} {s} {w} {h} {most}"),
            Self::Frame([x, y, s], [w, h]) => format!("frame {x} {y} {s} {w} {h}"),
            Self::StrokeBegin(line) => format!("stroke-begin {line}"),
            Self::StrokeTo(samples) => {
                let mut line = "stroke-to".to_owned();
                for n in samples {
                    line.push(' ');
                    line.push_str(&n.to_string());
                }
                line
            }
            Self::StrokeEnd => "stroke-end".to_owned(),
            Self::Selection => "selection".to_owned(),
            Self::Stop => "stop".to_owned(),
        }
    }

    /// A request read from its line.
    ///
    /// # Errors
    ///
    /// A sentence where the line is no request.
    pub fn parse(line: &str) -> Result<Self, String> {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let numbers = |count: usize| -> Result<Vec<f64>, String> {
            let found: Vec<f64> = rest
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| format!("{verb} takes {count} numbers, and {rest:?} is not them."))?;
            if found.len() == count && found.iter().all(|v| v.is_finite()) {
                Ok(found)
            } else {
                Err(format!("{verb} takes {count} numbers, and {rest:?} is not them."))
            }
        };
        let whole = |v: f64| {
            if v >= 0.0 && v <= f64::from(u32::MAX) { Ok(v as u32) } else { Err(format!("{v} is not a size.")) }
        };
        match verb {
            "manifest" if rest.is_empty() => Ok(Self::Manifest),
            "state" if rest.is_empty() => Ok(Self::State),
            "stop" if rest.is_empty() => Ok(Self::Stop),
            "command" if !rest.is_empty() => Ok(Self::Command(rest.to_owned())),
            "stroke-begin" if !rest.is_empty() => Ok(Self::StrokeBegin(rest.to_owned())),
            "stroke-end" if rest.is_empty() => Ok(Self::StrokeEnd),
            "selection" if rest.is_empty() => Ok(Self::Selection),
            "stroke-to" => {
                let found: Option<Vec<f32>> =
                    rest.split_whitespace().map(|word| word.parse::<f32>().ok().filter(|v| v.is_finite())).collect();
                match found {
                    Some(samples) if !samples.is_empty() => Ok(Self::StrokeTo(samples)),
                    _ => Err(format!("stroke-to takes pointer samples, six numbers each, and {rest:?} is not them.")),
                }
            }
            "make" => {
                let n = numbers(6)?;
                Ok(Self::Make([n[0] as f32, n[1] as f32, n[2] as f32], [whole(n[3])?, whole(n[4])?], whole(n[5])?))
            }
            "frame" => {
                let n = numbers(5)?;
                Ok(Self::Frame([n[0] as f32, n[1] as f32, n[2] as f32], [whole(n[3])?, whole(n[4])?]))
            }
            _ => Err(format!("{verb:?} is no request the host answers.")),
        }
    }
}

/// Writes one message.
///
/// # Errors
///
/// Where it cannot be written, or holds more than [`MOST_MESSAGE`].
pub fn send(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    send_parts(to, &[bytes])
}

/// Writes one message made of `parts`, one after another, without gathering them first.
///
/// # Errors
///
/// As [`send`].
pub fn send_parts(to: &mut impl Write, parts: &[&[u8]]) -> io::Result<()> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    if length > MOST_MESSAGE {
        return Err(io::Error::other(format!(
            "a message of {length} bytes is more than the {MOST_MESSAGE} one may hold"
        )));
    }
    to.write_all(&(length as u32).to_le_bytes())?;
    for part in parts {
        to.write_all(part)?;
    }
    to.flush()
}

/// Reads one message: `None` where the other side closed before one began.
///
/// # Errors
///
/// Where it cannot be read, or says it holds more than [`MOST_MESSAGE`] (refused before anything is allocated).
pub fn receive(from: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    Ok(receive_into(from, &mut bytes)?.then_some(bytes))
}

/// Reads one message into `bytes`, kept from one message to the next: `false` where the other side closed before
/// one began.
///
/// # Errors
///
/// As [`receive`].
pub fn receive_into(from: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<bool> {
    receive_at_most(from, bytes, MOST_MESSAGE)
}

/// Reads one message of at most `most` bytes into `bytes`: `false` where the other side closed before one began.
///
/// # Errors
///
/// Where it cannot be read, or says it holds more than `most` (refused before anything is allocated).
pub fn receive_at_most(from: &mut impl Read, bytes: &mut Vec<u8>, most: usize) -> io::Result<bool> {
    let mut length = [0u8; 4];
    match from.read_exact(&mut length) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
        Err(error) => return Err(error),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > most {
        return Err(io::Error::other(format!("a message of {length} bytes is more than the {most} one may hold")));
    }
    bytes.resize(length, 0);
    from.read_exact(bytes)?;
    Ok(true)
}

/// A starter's side: the host's output to read replies from, its input to write requests to, and a buffer for the
/// replies.
#[derive(Debug)]
pub struct Client<R, W> {
    replies: R,
    requests: W,
    reply: Vec<u8>,
}

impl<R: Read, W: Write> Client<R, W> {
    /// A client reading the host's replies from `replies` (its standard output) and writing requests to `requests`
    /// (its standard input).
    pub const fn new(replies: R, requests: W) -> Self {
        Self { replies, requests, reply: Vec::new() }
    }

    /// Asks `request`: the payload, read into a buffer kept from one reply to the next, or the host's refusal as a
    /// sentence.
    ///
    /// # Errors
    ///
    /// Where the pipe fails or the host has ended; a refusal is `Ok(Err(sentence))`.
    pub fn ask(&mut self, request: &Request) -> io::Result<Result<&[u8], String>> {
        send(&mut self.requests, request.line().as_bytes())?;
        if !receive_into(&mut self.replies, &mut self.reply)? {
            return Err(io::Error::other("the host has ended"));
        }
        match self.reply.split_first() {
            Some((0, payload)) => Ok(Ok(payload)),
            Some((_, payload)) => Ok(Err(String::from_utf8_lossy(payload).into_owned())),
            None => Err(io::Error::other("the host's reply was empty")),
        }
    }

    /// The pipe requests are written to: closing it ends the host.
    pub fn into_requests(self) -> W {
        self.requests
    }
}
