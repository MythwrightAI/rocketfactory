//! What the native host costs its starter (host M1): the 8k test picture opened, then raster 5's path of views at
//! 1920 × 1080 asked for over the socket, each frame tiles made within a budget and the frame read back whole.
//!
//! `cargo run --release --offline --locked -p rocketfactory-host --example through` (Unix only)

#[cfg(unix)]
fn main() {
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    use rocketfactory_host::{Client, Host, Request};

    let under = std::env::temp_dir();
    let host = Host::start(&under).unwrap_or_else(|e| panic!("{e}"));
    let (path, secret) = (host.path().to_owned(), host.secret().to_owned());
    let serving = std::thread::spawn(move || host.serve());
    let mut client = Client::new(UnixStream::connect(&path).expect("connected"), &secret);
    let ask = |client: &mut Client<UnixStream>, request: Request| {
        client.ask(&request).expect("asked").unwrap_or_else(|e| panic!("{e}")).to_vec()
    };
    let started = Instant::now();
    ask(&mut client, Request::Command("raster.document.open-test-image width=8192 height=8192 seed=7".to_owned()));
    println!("opened the 8k test picture in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);
    let (w, h) = (1920u32, 1080u32);
    // The path: the whole picture, actual size in the middle, a pan of 120 frames, a zoom out 6% a frame and back.
    let whole = 8192.0 / h as f32;
    let mut views = vec![("whole", [0.0f32, 0.0, whole]), ("actual size", [4096.0 - 960.0, 4096.0 - 540.0, 1.0])];
    for i in 1..=120 {
        views.push(("pan at 100%", [4096.0 - 960.0 + 24.0 * i as f32, 4096.0 - 540.0, 1.0]));
    }
    let mut scale = 1.0f32;
    while scale < whole {
        scale = (scale * 1.06).min(whole);
        views.push(("zoom out", [4096.0 - 960.0 * scale, 4096.0 - 540.0 * scale, scale]));
    }
    while scale > 1.0 {
        scale = (scale / 1.06).max(1.0);
        views.push(("zoom in", [4096.0 - 960.0 * scale, 4096.0 - 540.0 * scale, scale]));
    }
    // Each phase's frames: milliseconds making, milliseconds for the frame, and whether it was sharp.
    type Rows = Vec<(f64, f64, bool)>;
    let mut phases: Vec<(&str, Rows)> = Vec::new();
    for (phase, [x, y, s]) in views {
        // Tiles made for up to 8 ms, as the worker does, then the frame read back.
        let made_at = Instant::now();
        while made_at.elapsed().as_secs_f64() < 0.008 {
            let made = ask(&mut client, Request::Make([x, y, s], [w, h], 1));
            if made == b"0" {
                break;
            }
        }
        let make_ms = made_at.elapsed().as_secs_f64() * 1000.0;
        let at = Instant::now();
        let frame = ask(&mut client, Request::Frame([x, y, s], [w, h]));
        let frame_ms = at.elapsed().as_secs_f64() * 1000.0;
        let sharp = String::from_utf8_lossy(&frame[..frame.iter().position(|b| *b == b'\n').unwrap_or(0)])
            .contains("\"sharp\":true");
        match phases.last_mut() {
            Some((p, rows)) if *p == phase => rows.push((make_ms, frame_ms, sharp)),
            _ => phases.push((phase, vec![(make_ms, frame_ms, sharp)])),
        }
    }
    println!("| phase | frames | a frame read back: p50 | p95 | worst | making, a frame at most | sharp frames |");
    println!("|---|---|---|---|---|---|---|");
    for (phase, rows) in &phases {
        let mut times: Vec<f64> = rows.iter().map(|r| r.1).collect();
        times.sort_by(f64::total_cmp);
        let pick = |q: f64| times[((times.len() as f64 - 1.0) * q).round() as usize];
        let make = rows.iter().map(|r| r.0).fold(0.0, f64::max);
        let sharp = rows.iter().filter(|r| r.2).count();
        println!(
            "| {phase} | {} | {:.1} ms | {:.1} ms | {:.1} ms | {make:.1} ms | {sharp} |",
            rows.len(),
            pick(0.5),
            pick(0.95),
            times[times.len() - 1]
        );
    }
    drop(client);
    let mut stopper = Client::new(UnixStream::connect(&path).expect("connected"), &secret);
    ask(&mut stopper, Request::Stop);
    serving.join().expect("the host's thread").expect("served");
}

#[cfg(not(unix))]
fn main() {
    eprintln!("The native host is Unix only for now.");
}
