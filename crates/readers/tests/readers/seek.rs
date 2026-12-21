//! Independently known sample bytes and presentation order, through real MP4 tables.

use crate::movies::{Mv, Tk};
use rocketfactory_media::decode::{DecodeError as Error, Decoder, Packet, Picture};
use rocketfactory_readers::mp4::{
    self, Description,
    seek::{Limits, Player},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::{Context, Poll, Waker},
};

fn ready<T>(future: impl Future<Output = T>) -> T {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the test decoder never waits"),
    }
}

#[derive(Default)]
struct Fake {
    inputs: RefCell<Vec<u64>>,
    fault: Cell<Option<Error>>,
}

impl Decoder for &Fake {
    type Frame = u8;

    async fn decode(
        &mut self,
        description: &Description,
        packets: &mut dyn Iterator<Item = Result<Packet, Error>>,
        output: &mut dyn FnMut(Picture<u8>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        assert_eq!(description.code, *b"avc1");
        assert_eq!(description.boxes[0].name, *b"avcC");
        let mut delayed = Vec::new();
        for packet in packets {
            let packet = packet?;
            assert_eq!(packet.sync, delayed.is_empty());
            let number = packet.number;
            self.inputs.borrow_mut().push(number);
            assert_eq!(packet.bytes, [31 + number as u8, 32 + number as u8]);
            delayed.push(Picture { number, bytes: 4, frame: packet.bytes[0] });
        }
        let fault = self.fault.take();
        if fault == Some(Error::Output) {
            delayed.remove(0);
        }
        for picture in delayed.into_iter().rev() {
            output(picture)?;
        }
        match fault {
            Some(Error::Output) | None => Ok(()),
            Some(error) => Err(error),
        }
    }
}

// DTS 0, 2, 5, 9, 10. PTS -1, 5, 1, 9, 10. Display lengths 2, 4, 4, 1, 6.
fn video() -> Tk {
    let mut tk = Tk::video(1, vec![2; 5], vec![2, 3], vec![(1, 2), (1, 3), (1, 4), (1, 1), (1, 6)]);
    tk.ctts = Some((1, vec![(1, -1), (1, 3), (1, -4), (2, 0)]));
    tk.stss = Some(vec![1, 4]);
    tk
}

#[test]
fn every_tick_and_reverse_frame_seek_follow_presentation_order() {
    let bytes = Mv::of(vec![video()]).bytes();
    let movie = mp4::read(&bytes[..]).unwrap();
    let fake = Fake::default();
    let mut player = Player::new(&movie.tracks[0], &bytes[..], &fake, Limits::default()).unwrap();
    assert_eq!(player.at(-2), Err(Error::Outside));
    assert_eq!(player.at(16), Err(Error::Outside));
    assert_eq!(player.plan(5), Err(Error::Outside));
    for (tick, sample) in (-1..16).zip([0, 0, 2, 2, 2, 2, 1, 1, 1, 1, 3, 4, 4, 4, 4, 4, 4]) {
        assert_eq!(ready(player.seek(tick)).unwrap().frame, 31 + sample);
    }
    assert_eq!(*fake.inputs.borrow(), [0, 0, 1, 2, 0, 1, 3, 3, 4]);
    for (frame, sample) in [0, 2, 1, 3, 4].into_iter().enumerate().rev() {
        assert_eq!(ready(player.frame(frame)).unwrap().number, sample);
    }
    assert_eq!(fake.inputs.borrow().len(), 9);
}

#[test]
fn empty_edits_fractional_scale_and_equal_starts() {
    let mut tk = video();
    tk.timescale = 1500;
    tk.elst = Some((0, vec![(2, -1), (4, 1)]));
    tk.ctts = Some((1, vec![(1, 0), (1, 3), (3, 0)]));
    let bytes = Mv::of(vec![tk]).bytes();
    let movie = mp4::read(&bytes[..]).unwrap();
    let fake = Fake::default();
    let player = Player::new(&movie.tracks[0], &bytes[..], &fake, Limits::default()).unwrap();
    let at = |t| player.movie_at(t, movie.timescale).map(|plan| plan.frame);
    assert_eq!(at(1), Err(Error::Outside));
    assert_eq!(at(2), Ok(0));
    assert_eq!(at(4), Ok(0));
    assert_eq!(at(5), Ok(2));
    assert_eq!(at(6), Err(Error::Outside));
    assert_eq!(player.plan(1).unwrap().presentation, 5);
    assert_eq!(player.at(5).unwrap().samples, 0..=2);
}

#[test]
fn least_recently_used_is_evicted_and_oversize_is_returned_uncached() {
    let bytes = Mv::of(vec![video()]).bytes();
    let movie = mp4::read(&bytes[..]).unwrap();
    for cache in [0, 3, 8] {
        let fake = Fake::default();
        let mut player =
            Player::new(&movie.tracks[0], &bytes[..], &fake, Limits { cache, ..Limits::default() }).unwrap();
        let first = ready(player.frame(0)).unwrap();
        let second = ready(player.frame(1)).unwrap();
        ready(player.frame(0)).unwrap();
        ready(player.frame(2)).unwrap();
        assert_eq!(player.cached_bytes(), if cache == 8 { 8 } else { 0 });
        assert_eq!(Rc::ptr_eq(&first, &ready(player.frame(0)).unwrap()), cache == 8);
        assert!(!Rc::ptr_eq(&second, &ready(player.frame(1)).unwrap()));
    }
}

#[test]
fn missing_output_and_late_errors_never_cache_a_partial_result() {
    let bytes = Mv::of(vec![video()]).bytes();
    let movie = mp4::read(&bytes[..]).unwrap();
    let fake = Fake::default();
    let mut player = Player::new(&movie.tracks[0], &bytes[..], &fake, Limits::default()).unwrap();
    for error in [Error::Failed, Error::Cancelled, Error::Corrupt, Error::Unsupported, Error::Output] {
        fake.fault.set(Some(error));
        assert_eq!(ready(player.seek(1)).unwrap_err(), error);
        assert_eq!(player.cached_bytes(), 0);
    }
    assert_eq!(ready(player.seek(1)).unwrap().number, 2);
}

#[test]
fn missing_sync_read_failure_and_limits_are_distinct() {
    let mut tk = video();
    tk.stss = Some(vec![4]);
    let bytes = Mv::of(vec![tk]).bytes();
    let movie = mp4::read(&bytes[..]).unwrap();
    let fake = Fake::default();
    let open = |limits| Player::new(&movie.tracks[0], &bytes[..], &fake, limits);
    assert!(matches!(open(Limits { frames: 4, ..Limits::default() }), Err(Error::Limit)));
    let mut player = open(Limits { run: 1, ..Limits::default() }).unwrap();
    assert_eq!(ready(player.frame(0)).unwrap_err(), Error::NoSync);
    assert_eq!(ready(player.frame(4)).unwrap_err(), Error::Limit);
    assert!(fake.inputs.borrow().is_empty());
    let mut player = open(Limits { input: 3, ..Limits::default() }).unwrap();
    assert_eq!(ready(player.frame(4)).unwrap_err(), Error::Limit);
    assert_eq!(*fake.inputs.borrow(), [3]);
    let mut player = Player::new(&movie.tracks[0], &bytes[..0], &fake, Limits::default()).unwrap();
    assert_eq!(ready(player.frame(3)).unwrap_err(), Error::Source);
}
