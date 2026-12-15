//! The native host driven as its starter drives it, over its socket: only the starter's secret is answered, the
//! folder and the socket are the person's alone, and what it answers is the session's own.
//!
//! Unix only: on Windows the host's pipe is not built yet, and there it refuses to start.
#![cfg(unix)]

use std::io::{BufRead, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rocketfactory_host::protocol::{MOST_MESSAGE, MOST_REQUEST};
use rocketfactory_host::{Client, Host, Request};
use rocketfactory_raster::session::Session;
use rocketfactory_raster::view::View;

/// A host started in a folder of the test's own, serving on a thread; its socket, its secret, and the thread.
fn started(name: &str) -> (PathBuf, String, JoinHandle<std::io::Result<()>>) {
    let under = std::env::temp_dir().join(format!("rocketfactory-host-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&under);
    std::fs::create_dir_all(&under).expect("a folder for the test");
    let host = Host::start(&under).expect("started");
    let (path, secret) = (host.path().to_owned(), host.secret().to_owned());
    (path, secret, std::thread::spawn(move || host.serve()))
}

fn client(path: &PathBuf, secret: &str) -> Client<UnixStream> {
    Client::new(UnixStream::connect(path).expect("connected"), secret)
}

fn stop(path: &PathBuf, secret: &str, serving: JoinHandle<std::io::Result<()>>) {
    let mut stopper = client(path, secret);
    let said = stopper.ask(&Request::Stop).expect("asked").expect("stopping");
    assert_eq!(said, b"stopping");
    serving.join().expect("the host's thread").expect("served");
    assert!(!path.exists(), "the socket is taken away when the host stops");
}

#[test]
fn only_the_person_may_open_its_folder_and_socket_and_only_its_secret_is_answered() {
    let (path, secret, serving) = started("secret");
    let mode = |p: &std::path::Path| std::fs::metadata(p).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().expect("its folder")), 0o700);
    assert_eq!(mode(&path), 0o600);
    assert_eq!(secret.len(), 64);
    // No part of the secret is in the address: no eight of its digits in a row.
    let address = path.to_string_lossy();
    for at in 0..=secret.len() - 8 {
        assert!(!address.contains(&secret[at..at + 8]), "the secret's digits {at}.. are in {address}");
    }
    // A wrong secret, or none, is refused in a sentence and the connection closed.
    for wrong in ["", "0", &"0".repeat(64)] {
        let mut stranger = client(&path, wrong);
        let refused = stranger.ask(&Request::State).expect("asked").expect_err("refused");
        assert!(refused.contains("secret"), "{refused}");
        assert!(stranger.ask(&Request::State).is_err(), "the connection is closed after a refusal");
    }
    stop(&path, &secret, serving);
}

#[test]
fn the_host_answers_commands_and_frames_as_the_session_does() {
    let (path, secret, serving) = started("session");
    let mut starter = client(&path, &secret);
    let manifest =
        String::from_utf8(starter.ask(&Request::Manifest).expect("asked").expect("done").to_vec()).expect("text");
    assert!(manifest.contains("\"raster.layer.add\"") && manifest.starts_with("{\n  \"manifest\": 1"), "{manifest}");
    let open = "raster.document.open-test-image width=600 height=400 seed=5";
    let said = starter.ask(&Request::Command(open.to_owned())).expect("asked").expect("done");
    assert_eq!(said, "Opened a test picture, 600 × 400.".as_bytes());
    // The same view made whole and drawn by the host and by a session here, to the byte.
    let mut here = Session::default();
    here.command(open).expect("opened here");
    let view = View { x: -20.0, y: 10.0, scale: 1.5, width: 300, height: 200 };
    while starter
        .ask(&Request::Make([view.x, view.y, view.scale], [view.width, view.height], 4))
        .expect("asked")
        .expect("done")
        != b"0"
    {}
    while here.make(&view, 4).expect("made") > 0 {}
    let frame = starter
        .ask(&Request::Frame([view.x, view.y, view.scale], [view.width, view.height]))
        .expect("asked")
        .expect("done");
    let at = frame.iter().position(|b| *b == b'\n').expect("its statistics, then its pixels");
    assert_eq!(&frame[..at], br#"{"own":4,"stood_in":0,"blank":0,"sharp":true,"coarser":0}"#);
    let mut pixels = Vec::new();
    here.frame(&view, &mut pixels).expect("drawn here");
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
    assert!(frame[at + 1..] == bytes[..], "the host's frame differs from the session's");
    // A layer added and undone; a request it does not know, and a refused command, said in sentences.
    starter.ask(&Request::Command("raster.layer.add".to_owned())).expect("asked").expect("added");
    starter.ask(&Request::Command("raster.history.undo".to_owned())).expect("asked").expect("undone");
    let state = String::from_utf8(starter.ask(&Request::State).expect("asked").expect("done").to_vec()).expect("text");
    assert!(state.contains(r#""redo":["New layer"]"#), "{state}");
    let refused =
        starter.ask(&Request::Command("raster.history.undo".to_owned())).expect("asked").expect_err("nothing to undo");
    assert_eq!(refused, "There is nothing to undo.");
    for line in ["paint", "make 1 2", "frame 0 0 1 a 2"] {
        assert!(Request::parse(line).is_err(), "{line}");
    }
    // One connection is answered at a time: the starter's is closed before another asks the host to stop.
    drop(starter);
    stop(&path, &secret, serving);
}

/// Whether the host still answers its starter: the state, asked on a new connection.
fn answers(path: &PathBuf, secret: &str) -> bool {
    let mut starter = client(path, secret);
    starter.ask(&Request::State).is_ok_and(|done| done.is_ok())
}

#[test]
fn a_peer_that_fails_closes_its_own_connection_and_the_host_goes_on_with_its_document() {
    let (path, secret, serving) = started("peers");
    let mut starter = client(&path, &secret);
    let open = "raster.document.open-test-image width=600 height=400";
    starter.ask(&Request::Command(open.to_owned())).expect("asked").expect("opened");
    drop(starter);
    // Half a message, then a hang-up.
    let mut half = UnixStream::connect(&path).expect("connected");
    half.write_all(&100u32.to_le_bytes()).and_then(|()| half.write_all(b"0123")).expect("written");
    drop(half);
    assert!(answers(&path, &secret), "after half a message");
    // A wrong secret, and a hang-up before the refusal is read, twenty times.
    for _ in 0..20 {
        let mut wrong = UnixStream::connect(&path).expect("connected");
        let request = b"nope\nstate";
        wrong.write_all(&(request.len() as u32).to_le_bytes()).and_then(|()| wrong.write_all(request)).expect("sent");
        drop(wrong);
    }
    assert!(answers(&path, &secret), "after twenty wrong secrets hung up on");
    // Four bytes claiming the largest message a reply may be: refused before anything is read or held.
    for claim in [MOST_MESSAGE as u32, u32::MAX, MOST_REQUEST as u32 + 1] {
        let mut greedy = UnixStream::connect(&path).expect("connected");
        greedy.write_all(&claim.to_le_bytes()).expect("written");
        let mut rest = Vec::new();
        assert_eq!(greedy.read_to_end(&mut rest).expect("closed"), 0, "a claim of {claim} bytes is closed unanswered");
    }
    assert!(answers(&path, &secret), "after claims past a request's size");
    // The starter hanging up before it reads a frame: the document is still there.
    let mut starter = client(&path, &secret);
    let mut frame = UnixStream::connect(&path).expect("connected");
    drop(starter.ask(&Request::State));
    drop(starter);
    let request = format!("{secret}\n{}", Request::Frame([0.0, 0.0, 1.0], [600, 400]).line());
    frame
        .write_all(&(request.len() as u32).to_le_bytes())
        .and_then(|()| frame.write_all(request.as_bytes()))
        .expect("sent");
    drop(frame);
    let mut starter = client(&path, &secret);
    let state = String::from_utf8(starter.ask(&Request::State).expect("asked").expect("done").to_vec()).expect("text");
    assert!(state.contains(r#""width":600"#), "the document is kept: {state}");
    drop(starter);
    stop(&path, &secret, serving);
}

#[test]
fn a_peer_that_shows_no_secret_is_let_go_after_its_wait_and_a_starter_that_pauses_is_not() {
    let (path, secret, serving) = started("waits");
    // A starter that has shown its secret pauses longer than a stranger is given, and is still answered.
    let mut starter = client(&path, &secret);
    starter.ask(&Request::State).expect("asked").expect("done");
    let mut paused = Some(starter);
    // A stranger connected and silent while the starter's connection is open waits its turn, and is then let go
    // within the wait a stranger is given.
    let stranger = std::thread::spawn({
        let path = path.clone();
        move || {
            let mut silent = UnixStream::connect(&path).expect("connected");
            let started = Instant::now();
            let mut rest = Vec::new();
            let _ = silent.read_to_end(&mut rest);
            started.elapsed()
        }
    });
    let mut starter = paused.take().expect("the starter");
    // The pause: the stranger's connection is queued meanwhile, unanswered.
    std::thread::sleep(Duration::from_secs(3));
    starter.ask(&Request::State).expect("asked").expect("answered after a pause longer than a stranger's wait");
    drop(starter);
    let waited = stranger.join().expect("the stranger");
    assert!(waited < Duration::from_secs(10), "the stranger was let go after {waited:?}");
    assert!(answers(&path, &secret), "the starter is answered after the stranger is let go");
    stop(&path, &secret, serving);
}

#[test]
fn the_program_ends_when_its_starter_is_gone_and_takes_its_socket_with_it() {
    let under = std::env::temp_dir().join(format!("rocketfactory-host-test-program-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&under);
    std::fs::create_dir_all(&under).expect("a folder for the test");
    let mut host = Command::new(env!("CARGO_BIN_EXE_rocketfactory-host"))
        .env("XDG_RUNTIME_DIR", &under)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("started");
    let mut lines = std::io::BufReader::new(host.stdout.take().expect("its output")).lines();
    let mut said = |word: &str| {
        let line = lines.next().expect("a line").expect("read");
        line.strip_prefix(&format!("{word} ")).expect("the line it says").to_owned()
    };
    let (path, secret) = (PathBuf::from(said("socket")), said("secret"));
    assert!(answers(&path, &secret), "it answers its starter");
    // The starter gone: its end of the program's standard input closes.
    drop(host.stdin.take());
    let (done, waited) = std::sync::mpsc::channel();
    let pid = host.id();
    std::thread::spawn(move || done.send(host.wait()));
    let Ok(status) = waited.recv_timeout(Duration::from_secs(20)) else {
        let _ = Command::new("kill").arg(pid.to_string()).status();
        panic!("the host went on for 20 s after its starter was gone");
    };
    assert!(status.expect("waited").success());
    assert!(!path.exists() && !path.parent().expect("its folder").exists(), "its socket and folder are taken away");
    let _ = std::fs::remove_dir_all(&under);
}
