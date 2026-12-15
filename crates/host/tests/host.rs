//! The native host driven as its starter drives it, over its socket: only the starter's secret is answered, the
//! folder and the socket are the person's alone, and what it answers is the session's own.
//!
//! Unix only: on Windows the host's pipe is not built yet, and there it refuses to start.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread::JoinHandle;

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
    assert!(!path.to_string_lossy().contains(&secret), "the secret is never in the address");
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
    assert_eq!(&frame[..at], br#"{"own":4,"stood_in":0,"blank":0,"sharp":true}"#);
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
