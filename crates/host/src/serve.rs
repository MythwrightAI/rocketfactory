//! The loop that answers: requests read from the host's input, one at a time, each answered on its output from one
//! session that lives as long as the host.

use std::io::{self, Read, Write};

use rocketfactory_core::HandleRegistry;
use rocketfactory_raster::view::View;
use rocketfactory_session::{Session, register};

use crate::protocol::{MOST_REQUEST, Request, send_parts};

/// Answers the requests read from `input` on `output` until `input` closes or a request says `stop`. A request
/// claiming more than [`MOST_REQUEST`] is refused and passed over unread, and one cut short by the input closing ends
/// the host as its closing does.
///
/// # Errors
///
/// Where `input` or `output` fails: the starter is gone.
pub fn serve(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut session = Session::default();
    let mut audio = rocketfactory_player::Player::default();
    let mut message = Vec::new();
    loop {
        let mut length = [0u8; 4];
        match input.read_exact(&mut length) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > MOST_REQUEST {
            audio.interrupt();
            // Passed over a piece at a time, so it is never held, and the next request is read where it begins.
            let skipped = io::copy(&mut (&mut input).take(length as u64), &mut io::sink())?;
            if skipped < length as u64 {
                return Ok(());
            }
            let refused = format!(
                "A request of {length} bytes is more than the {MOST_REQUEST} one may hold: send a shorter one."
            );
            reply(&mut output, Err(refused))?;
            continue;
        }
        message.resize(length, 0);
        match input.read_exact(&mut message) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        }
        if message.first() == Some(&0) {
            send_parts(&mut output, &[&audio.answer(&message)])?;
            continue;
        }
        if audio.interrupt() && message != b"stop" {
            reply(&mut output, Err("OpenIncomplete: transfer interrupted.".into()))?;
            continue;
        }
        let line = String::from_utf8_lossy(&message).into_owned();
        let request = match Request::parse(&line) {
            Ok(request) => request,
            Err(refused) => {
                reply(&mut output, Err(refused))?;
                continue;
            }
        };
        if request == Request::Stop {
            return reply(&mut output, Ok(b"stopping".to_vec()));
        }
        let answered = answer(&mut session, request);
        reply(&mut output, answered)?;
    }
}

/// What the session answers to `request`.
fn answer(session: &mut Session, request: Request) -> Result<Vec<u8>, String> {
    match request {
        Request::Stop => Ok(b"stopping".to_vec()),
        Request::Manifest => {
            let mut registry = HandleRegistry::new();
            register(&mut registry)
                .and_then(|_| rocketfactory_player::register(&mut registry))
                .map(|()| registry.manifest().to_json().into_bytes())
                .map_err(|e| e.to_string())
        }
        Request::State => Ok(session.state_json().into_bytes()),
        Request::Command(line) => session.command(&line).map(|done| done.said.into_bytes()),
        Request::StrokeBegin(line) => session.stroke_begin(&line).map(|done| done.said.into_bytes()),
        Request::StrokeTo(samples) => session.stroke_to(&samples).map(|done| done.said.into_bytes()),
        Request::StrokeEnd => session.stroke_end().map(|done| done.said.into_bytes()),
        Request::Selection => Ok(session.selection_picture().map_or_else(
            || b"null\n".to_vec(),
            |picture| {
                let mut out = format!("{}\n", picture.json()).into_bytes();
                out.extend_from_slice(&picture.cells);
                out
            },
        )),
        Request::Make([x, y, scale], [width, height], most) => session
            .make(&View { x, y, scale, width, height }, most as usize)
            .map(|made| made.to_string().into_bytes())
            .map_err(|e| e.to_string()),
        Request::Frame([x, y, scale], [width, height]) => {
            let mut pixels = Vec::new();
            session
                .frame(&View { x, y, scale, width, height }, &mut pixels)
                .map(|stats| {
                    let mut out = format!(
                        "{{\"own\":{},\"stood_in\":{},\"blank\":{},\"sharp\":{},\"coarser\":{}}}\n",
                        stats.own, stats.stood_in, stats.blank, stats.sharp, stats.coarser
                    )
                    .into_bytes();
                    out.reserve(pixels.len() * 4);
                    for pixel in &pixels {
                        out.extend_from_slice(&pixel.to_le_bytes());
                    }
                    out
                })
                .map_err(|e| e.to_string())
        }
    }
}

fn reply(output: &mut impl Write, answered: Result<Vec<u8>, String>) -> io::Result<()> {
    let (status, payload) = match answered {
        Ok(payload) => (0u8, payload),
        Err(refused) => (1u8, refused.into_bytes()),
    };
    send_parts(output, &[&[status], &payload])
}
