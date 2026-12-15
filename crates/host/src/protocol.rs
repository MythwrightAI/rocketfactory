//! What the host and its starter say to each other: each message a little-endian length of four bytes and then that
//! many bytes. A request is the secret, a line break, and one of the [`Request`]s as a line; a reply is a status byte
//! (0 done, 1 refused) and its payload: text, or for a frame its statistics as JSON, a line break, and its pixels.

use std::io::{self, Read, Write};

/// The most bytes one message may hold: a frame of 8192 × 4096 pixels and a little more.
pub const MOST_MESSAGE: usize = (1 << 27) + 4096;

/// The most a request may hold, read before its secret is checked: a command is a line, so a few KiB is plenty, and
/// a peer without the secret makes the host hold no more than this. [`MOST_MESSAGE`] is for replies.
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

/// A starter's side: a connection, the secret it sends with every request, and a buffer for the replies.
#[derive(Debug)]
pub struct Client<S> {
    stream: S,
    secret: String,
    reply: Vec<u8>,
}

impl<S: Read + Write> Client<S> {
    /// A client over `stream`, sending `secret` with every request.
    pub fn new(stream: S, secret: &str) -> Self {
        Self { stream, secret: secret.to_owned(), reply: Vec::new() }
    }

    /// Asks `request`: the payload, read into a buffer kept from one reply to the next, or the host's refusal as a
    /// sentence.
    ///
    /// # Errors
    ///
    /// Where the connection fails; a refusal is `Ok(Err(sentence))`.
    pub fn ask(&mut self, request: &Request) -> io::Result<Result<&[u8], String>> {
        send(&mut self.stream, format!("{}\n{}", self.secret, request.line()).as_bytes())?;
        if !receive_into(&mut self.stream, &mut self.reply)? {
            return Err(io::Error::other("the host closed the connection"));
        }
        match self.reply.split_first() {
            Some((0, payload)) => Ok(Ok(payload)),
            Some((_, payload)) => Ok(Err(String::from_utf8_lossy(payload).into_owned())),
            None => Err(io::Error::other("the host's reply was empty")),
        }
    }
}
