//! The host on Unix: its folder and socket, its secret, and the loop that answers.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use rocketfactory_core::HandleRegistry;
use rocketfactory_raster::session::{Session, register};
use rocketfactory_raster::view::View;

use crate::Host;
use crate::protocol::{MOST_REQUEST, Request, receive_at_most, send_parts};

/// How long a connection may take to send its first request with the secret: a peer that sends nothing holds the
/// host up no longer than this. Once the secret is shown, the starter may pause as long as it likes.
pub(crate) const UNPROVEN_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn start(under: &Path) -> io::Result<Host> {
    // The secret and the folder's name from separate random bytes: no part of the secret is in the address.
    let mut bytes = [0u8; 40];
    File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|e| io::Error::other(format!("the host could not make its secret from /dev/urandom: {e}")))?;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (secret, name) = (hex(&bytes[..32]), hex(&bytes[32..]));
    let folder = under.join(format!("rocketfactory-host-{}-{name}", std::process::id()));
    DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .map_err(|e| io::Error::other(format!("the host could not make its folder {}: {e}", folder.display())))?;
    let path = folder.join("host.sock");
    let listener = UnixListener::bind(&path)
        .map_err(|e| io::Error::other(format!("the host could not listen on {}: {e}", path.display())))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    Ok(Host { listener, path, secret })
}

pub(crate) fn serve(host: Host) -> io::Result<()> {
    let mut session = Session::default();
    let result = (|| {
        for stream in host.listener.incoming() {
            // A connection's failure (a peer gone mid-message, a request too long, a wait run out) closes that
            // connection alone; the host and its document go on.
            if let Ok(true) = answer(&mut session, stream?, &host.secret) {
                break;
            }
        }
        Ok(())
    })();
    let _ = fs::remove_file(&host.path);
    if let Some(folder) = host.path.parent() {
        let _ = fs::remove_dir(folder);
    }
    result
}

/// Answers one connection's requests until it closes; whether it asked to stop.
fn answer(session: &mut Session, mut stream: UnixStream, secret: &str) -> io::Result<bool> {
    let mut message = Vec::new();
    let mut proven = false;
    stream.set_read_timeout(Some(UNPROVEN_WAIT))?;
    while receive_at_most(&mut stream, &mut message, MOST_REQUEST)? {
        let text = String::from_utf8_lossy(&message);
        let (given, line) = text.split_once('\n').unwrap_or((&text, ""));
        if !same(given.as_bytes(), secret.as_bytes()) {
            reply(
                &mut stream,
                Err("The request did not carry the host's secret: only its starter may ask it anything.".to_owned()),
            )?;
            return Ok(false);
        }
        if !proven {
            proven = true;
            stream.set_read_timeout(None)?;
        }
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err(refused) => {
                reply(&mut stream, Err(refused))?;
                continue;
            }
        };
        let answered = match request {
            Request::Stop => {
                reply(&mut stream, Ok(b"stopping".to_vec()))?;
                return Ok(true);
            }
            Request::Manifest => {
                let mut registry = HandleRegistry::new();
                register(&mut registry).map(|()| registry.manifest().to_json().into_bytes()).map_err(|e| e.to_string())
            }
            Request::State => Ok(session.state_json().into_bytes()),
            Request::Command(line) => session.command(&line).map(|done| done.said.into_bytes()),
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
        };
        reply(&mut stream, answered)?;
    }
    Ok(false)
}

fn reply(stream: &mut UnixStream, answered: Result<Vec<u8>, String>) -> io::Result<()> {
    let (status, payload) = match answered {
        Ok(payload) => (0u8, payload),
        Err(refused) => (1u8, refused.into_bytes()),
    };
    send_parts(stream, &[&[status], &payload])
}

/// Whether `a` and `b` are the same, in time that depends only on their lengths.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |differ, (x, y)| differ | (x ^ y)) == 0
}
