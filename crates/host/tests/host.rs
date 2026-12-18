//! The native host driven as its starter drives it: a child process spoken to over its standard input and output,
//! nothing listening and no secret, what it answers the session's own, its request held to its size before it is
//! read, and the host ending when its input closes.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use rocketfactory_host::protocol::{MOST_MESSAGE, MOST_REQUEST};
use rocketfactory_host::{Client, Request};
use rocketfactory_raster::view::View;
use rocketfactory_session::Session;

/// The host started as its starter starts it, a child with its input and output piped, and a client over them.
fn started() -> (Child, Client<ChildStdout, ChildStdin>) {
    let mut host = Command::new(env!("CARGO_BIN_EXE_rocketfactory-host"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("started");
    let client = Client::new(host.stdout.take().expect("its output"), host.stdin.take().expect("its input"));
    (host, client)
}

/// Waits for the host to end, at most 20 s, and whether it ended well.
fn ended(mut host: Child) -> bool {
    let (done, waited) = std::sync::mpsc::channel();
    let pid = host.id();
    std::thread::spawn(move || done.send(host.wait()));
    match waited.recv_timeout(Duration::from_secs(20)) {
        Ok(status) => status.expect("waited").success(),
        Err(_) => {
            let _ = Command::new("kill").arg(pid.to_string()).status();
            panic!("the host went on for 20 s after its input closed");
        }
    }
}

#[test]
fn the_host_answers_commands_and_frames_as_the_session_does() {
    let (host, mut starter) = started();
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
    // A stroke of pointer samples, as the session lays it, one undo step.
    let samples: Vec<f32> =
        (0..20).flat_map(|i| [30.0 + i as f32 * 20.0, 200.0, 0.7, 10.0, 0.0, i as f32 * 8.0]).collect();
    let begin = "paint.brush radius=9 colour=#20a040";
    assert_eq!(
        starter.ask(&Request::StrokeBegin(begin.to_owned())).expect("asked").expect("begun"),
        b"Brush stroke begun."
    );
    starter.ask(&Request::StrokeTo(samples[..60].to_vec())).expect("asked").expect("drawn");
    starter.ask(&Request::StrokeTo(samples[60..].to_vec())).expect("asked").expect("drawn");
    let ended_stroke = starter.ask(&Request::StrokeEnd).expect("asked").expect("ended").to_vec();
    assert_eq!(ended_stroke, "Brush stroke of 20 samples.".as_bytes());
    here.stroke_begin(begin).expect("begun here");
    here.stroke_to(&samples).expect("drawn here");
    here.stroke_end().expect("ended here");
    let state = String::from_utf8(starter.ask(&Request::State).expect("asked").expect("done").to_vec()).expect("text");
    assert_eq!(state, here.state_json());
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
        .expect("done")
        .to_vec();
    let at = frame.iter().position(|b| *b == b'\n').expect("its statistics, then its pixels");
    let mut pixels = Vec::new();
    here.frame(&view, &mut pixels).expect("drawn here");
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
    assert!(frame[at + 1..] == bytes[..], "the host's stroke differs from the session's");
    assert!(Request::parse(&Request::StrokeTo(samples.clone()).line()) == Ok(Request::StrokeTo(samples)));
    // The selection as a host draws it: its numbers and edge, then its cells, as the session's own.
    let none = starter.ask(&Request::Selection).expect("asked").expect("done").to_vec();
    assert_eq!(none, b"null\n");
    starter
        .ask(&Request::Command("raster.select.marquee x0=10 y0=20 x1=110 y1=70".to_owned()))
        .expect("asked")
        .expect("done");
    here.command("raster.select.marquee x0=10 y0=20 x1=110 y1=70").expect("selected here");
    let drawn = starter.ask(&Request::Selection).expect("asked").expect("done").to_vec();
    let picture = here.selection_picture().expect("drawn here");
    let mut want = format!("{}\n", picture.json()).into_bytes();
    want.extend_from_slice(&picture.cells);
    assert!(drawn == want, "the host's selection differs from the session's");
    for line in ["stroke-to", "stroke-to 1 x", "stroke-end now", "stroke-begin", "selection now"] {
        assert!(Request::parse(line).is_err(), "{line}");
    }
    // Its input closed, the host ends, and well.
    drop(starter);
    assert!(ended(host));
}

/// A host started with its pipes kept raw, for requests a client would never send.
fn raw() -> (Child, ChildStdout, ChildStdin) {
    let mut host = Command::new(env!("CARGO_BIN_EXE_rocketfactory-host"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("started");
    let (output, input) = (host.stdout.take().expect("its output"), host.stdin.take().expect("its input"));
    (host, output, input)
}

/// One reply read raw: its status and its payload.
fn reply(output: &mut ChildStdout) -> (u8, Vec<u8>) {
    let mut length = [0u8; 4];
    output.read_exact(&mut length).expect("a reply");
    let mut bytes = vec![0u8; u32::from_le_bytes(length) as usize];
    output.read_exact(&mut bytes).expect("its bytes");
    (bytes[0], bytes[1..].to_vec())
}

#[test]
fn a_request_past_its_size_is_refused_unread_and_the_host_goes_on_with_its_document() {
    let (host, mut output, mut input) = raw();
    let send = |input: &mut ChildStdin, bytes: &[u8]| {
        input.write_all(&(bytes.len() as u32).to_le_bytes()).and_then(|()| input.write_all(bytes)).expect("sent");
    };
    send(&mut input, b"command raster.document.open-test-image width=300 height=200");
    assert_eq!(reply(&mut output).0, 0);
    // A request one byte past what one may hold, of zeros: refused in a sentence, passed over, and the next one read.
    let long = vec![0u8; MOST_REQUEST + 1];
    send(&mut input, &long);
    let (status, said) = reply(&mut output);
    let said = String::from_utf8(said).expect("text");
    assert!(status == 1 && said.contains(&format!("more than the {MOST_REQUEST}")) && said.ends_with('.'), "{said}");
    // A claim of the most a reply may hold, and its bytes: refused the same, never held.
    input.write_all(&(MOST_MESSAGE as u32).to_le_bytes()).expect("sent");
    let chunk = vec![b'x'; 1 << 20];
    let mut left = MOST_MESSAGE;
    while left > 0 {
        let n = left.min(chunk.len());
        input.write_all(&chunk[..n]).expect("sent");
        left -= n;
    }
    assert_eq!(reply(&mut output).0, 1);
    send(&mut input, b"state");
    let (status, state) = reply(&mut output);
    assert!(status == 0 && String::from_utf8(state).expect("text").contains(r#""width":300"#), "the document is kept");
    // Half a request, then the input closes: the host ends as its closing ends it.
    input.write_all(&100u32.to_le_bytes()).and_then(|()| input.write_all(b"state")).expect("sent");
    drop(input);
    assert!(ended(host));
}

#[test]
fn the_host_ends_when_its_starter_is_gone_and_opens_no_socket() {
    let (host, mut starter) = started();
    starter.ask(&Request::State).expect("asked").expect("answered");
    // On Linux its open files are its pipes and what a program holds anyway: no socket, nothing listening.
    #[cfg(target_os = "linux")]
    {
        let fds = std::fs::read_dir(format!("/proc/{}/fd", host.id())).expect("its files");
        let sockets: Vec<String> = fds
            .filter_map(|fd| std::fs::read_link(fd.ok()?.path()).ok())
            .map(|link| link.to_string_lossy().into_owned())
            .filter(|link| link.starts_with("socket:"))
            .collect();
        assert!(sockets.is_empty(), "the host holds sockets: {sockets:?}");
    }
    // The starter gone, crashed or not: the pipe it held closes, and the host ends.
    drop(starter);
    assert!(ended(host));
}

#[test]
fn audio_replies_preserve_order_and_distinguish_binary_from_framing_errors() {
    use rocketfactory_host::protocol::{receive, send_parts};
    let mut input = vec![];
    for (id, op) in [(9u64, 13), (7, 18)] {
        send_parts(&mut input, &[&[0, 1, op], &id.to_le_bytes(), &[0; 8]]).unwrap();
    }
    send_parts(&mut input, &[&vec![0; MOST_REQUEST + 1]]).unwrap();
    send_parts(&mut input, &[b"stop"]).unwrap();
    let mut output = vec![];
    rocketfactory_host::serve(&input[..], &mut output).unwrap();
    let mut replies = &output[..];
    let mut next = || receive(&mut replies).unwrap().unwrap();
    assert_eq!(&next()[..10], &[1, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&next()[..10], &[0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&next()[..2], &[1, b'A']);
    assert_eq!(next(), b"\0stopping");
    assert!(replies.is_empty());
}
