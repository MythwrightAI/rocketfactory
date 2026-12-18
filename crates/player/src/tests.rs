use super::*;
use rocketfactory_core::ContentHasher;
fn request(p: &mut Player, op: u8, id: u64, parts: &[&[u8]]) -> Vec<u8> {
    let mut msg = vec![0, 1, op];
    msg.extend(42u64.to_le_bytes());
    msg.extend(id.to_le_bytes());
    for part in parts {
        msg.extend(*part)
    }
    p.answer(&msg)
}
fn ok(p: &mut Player, op: u8, id: u64, parts: &[&[u8]]) -> Vec<u8> {
    let reply = request(p, op, id, parts);
    assert_eq!(reply[0], 0, "{}", String::from_utf8_lossy(&reply[18..]));
    reply[18..].to_vec()
}
fn read(buf: &[u8], index: usize) -> u64 {
    u64::from_le_bytes(buf[index..index + 8].try_into().unwrap())
}
fn begin(p: &mut Player, rate: u32, out: u32) {
    ok(
        p,
        1,
        8,
        &[
            &2u64.to_le_bytes(),
            &rate.to_le_bytes(),
            &out.to_le_bytes(),
            &[1],
            &3u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &[0; 32],
        ],
    );
}
fn source(p: &mut Player, rate: u32, reuse: bool) {
    let mut h = ContentHasher::new();
    h.u32(rate).u8(1).u64(256);
    for _ in 0..256 {
        h.u32(2f32.to_bits());
    }
    ok(
        p,
        if reuse { 4 } else { 2 },
        8,
        &[&1u64.to_le_bytes(), &rate.to_le_bytes(), &[1], &256u64.to_le_bytes(), h.finish().as_bytes()],
    );
}
fn open(p: &mut Player, rate: u32, out: u32, reuse: bool) {
    begin(p, rate, out);
    source(p, rate, reuse);
    if !reuse {
        ok(p, 3, 8, &[&1u64.to_le_bytes(), &[0; 8], &1024u32.to_le_bytes(), &2f32.to_le_bytes().repeat(256)]);
    }
    ok(p, 5, 8, &[&2u64.to_le_bytes(), &rate.to_le_bytes()]);
    ok(p, 6, 8, &[&3u64.to_le_bytes()]);
    ok(
        p,
        7,
        8,
        &[
            &4u64.to_le_bytes(),
            &[0],
            &1u64.to_le_bytes(),
            &[0; 8],
            &rate.to_le_bytes(),
            &256u64.to_le_bytes(),
            &1u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &[0; 16],
        ],
    );
    ok(p, 11, 8, &[]);
}
fn play(p: &mut Player, start: u64, count: u32) -> Vec<u8> {
    let reply = ok(p, 13, p.generation, &[&start.to_le_bytes(), &count.to_le_bytes()]);
    assert_eq!(read(&reply, 48), read(&reply, 56) + read(&reply, 64));
    reply[reply.len() - 4 * count as usize..].to_vec()
}
#[test]
fn parts_are_contiguous_verified_and_charged_until_release() {
    assert_eq!(stage::finish_cost(65536, 65536), 125829120);
    assert!(stage::finish_cost(65536, 65536) <= rocketfactory_mix::units::BUDGET);
    let mut p = Player::default();
    for offset in [1u64, 0] {
        begin(&mut p, 48000, 48000);
        source(&mut p, 48000, false);
        assert_eq!(p.held.kept(), 1024);
        let reply =
            request(&mut p, 3, 8, &[&1u64.to_le_bytes(), &offset.to_le_bytes(), &1024u32.to_le_bytes(), &[0; 1024]]);
        assert!(String::from_utf8_lossy(&reply).contains(if offset == 0 { "hash mismatch" } else { "noncontiguous" }));
        assert_eq!(p.held.kept(), 0);
    }
    let mut large = vec![0; 16385];
    large[1] = 1;
    assert!(String::from_utf8_lossy(&p.answer(&large)).contains("bounded binary"));
    begin(&mut p, 48000, 48000);
    source(&mut p, 48000, false);
    ok(&mut p, 12, 8, &[]);
    assert_eq!(p.held.kept(), 0);
    assert_eq!(request(&mut p, 11, 8, &[])[0], 1);
}
#[test]
fn replacement_shares_one_limit_and_refusal_preserves_active_cursor() {
    let mut p = Player { held: Held::new(1024), ..Default::default() };
    open(&mut p, 48000, 48000, false);
    play(&mut p, 0, 1);
    begin(&mut p, 48000, 48000);
    assert_eq!(
        request(&mut p, 2, 8, &[&1u64.to_le_bytes(), &48000u32.to_le_bytes(), &[1], &256u64.to_le_bytes(), &[0; 32]])
            [0],
        1
    );
    begin(&mut p, 48000, 48000);
    assert_eq!(request(&mut p, 13, 1, &[])[0], 1);
    play(&mut p, 1, 1);
    open(&mut p, 48000, 48000, true);
    assert_eq!(p.held.kept(), 1024);
    ok(&mut p, 18, 2, &[]);
    assert_eq!(p.held.kept(), 0);
}
#[test]
fn splits_and_preroll_match_the_entire_generation() {
    let mut p = Player::default();
    open(&mut p, 44100, 48000, false);
    let all = play(&mut p, 0, 400);
    assert_eq!(p.active.as_ref().unwrap().stream.next, 445);
    assert!(all.iter().any(|&x| x != 0));
    ok(&mut p, 14, 1, &[&0u64.to_le_bytes()]);
    assert_eq!([play(&mut p, 0, 23), play(&mut p, 23, 377)].concat(), all);
    ok(&mut p, 14, 2, &[&91u64.to_le_bytes()]);
    assert_eq!(play(&mut p, 91, 309), &all[364..]);
    assert_eq!(request(&mut p, 13, 3, &[&[0; 8], &1u32.to_le_bytes()])[0], 1);
}
#[test]
fn measurement_survives_seek_and_command_but_not_replacement() {
    let mut p = Player::default();
    open(&mut p, 48000, 48000, false);
    let start = ok(&mut p, 16, 1, &[&[0; 8], &65537u64.to_le_bytes()]);
    assert_eq!(read(&start, 8), 65536);
    play(&mut p, 0, 4);
    let reply = ok(&mut p, 15, 1, &[b"audio.master.gain gain=-6"]);
    assert_eq!(read(&reply, 32), 4);
    ok(&mut p, 14, 1, &[&7u64.to_le_bytes()]);
    begin(&mut p, 48000, 48000);
    assert_eq!(request(&mut p, 11, 8, &[])[0], 1);
    assert_eq!(request(&mut p, 17, 2, &[&1u64.to_le_bytes(), &0u64.to_le_bytes()])[0], 1);
    let last = ok(&mut p, 17, 2, &[&1u64.to_le_bytes(), &1u64.to_le_bytes()]);
    assert_eq!(read(&last, 0), 65536);
    assert_eq!(read(&last, 8), 1);
    ok(&mut p, 16, 2, &[&[0; 8], &65537u64.to_le_bytes()]);
    open(&mut p, 48000, 48000, true);
    assert!(
        String::from_utf8_lossy(&request(&mut p, 17, 2, &[&2u64.to_le_bytes(), &1u64.to_le_bytes()]))
            .contains("MeasurementReplaced")
    );
}
#[test]
fn budget_refusal_preserves_cursor_and_reports_retryable_prefix() {
    let mut p = Player::default();
    open(&mut p, 384000, 24000, false);
    let reply = request(&mut p, 13, 1, &[&[0; 8], &65536u32.to_le_bytes()]);
    let text = std::str::from_utf8(&reply[18..]).unwrap();
    let n = text.strip_prefix("PastBudget: ").unwrap().split_once(' ').unwrap().0.parse::<u32>().unwrap();
    assert!(n > 0 && n <= (1 << 27) / 4992);
    assert_eq!(play(&mut p, 0, n).len(), n as usize * 4);
}

#[test]
fn a_hot_mix_is_not_limited_as_source_pcm_and_measurement_can_be_cancelled() {
    let mut p = Player::default();
    open(&mut p, 24000, 48000, false);
    ok(&mut p, 15, 1, &[b"audio.master.gain gain=24"]);
    ok(&mut p, 15, 1, &[b"audio.desk.gain track=3 gain=24"]);
    ok(&mut p, 14, 1, &[&0u64.to_le_bytes()]);
    let samples = play(&mut p, 0, 256);
    assert!(f32::from_le_bytes(samples[800..804].try_into().unwrap()) > 300.);
    let report = ok(&mut p, 16, 2, &[&[0; 8], &65537u64.to_le_bytes()]);
    assert_eq!(read(&report, 8), 65536);
    ok(&mut p, 19, 2, &[&1u64.to_le_bytes()]);
    assert!(p.job.is_none());
    assert_eq!(request(&mut p, 17, 2, &[&1u64.to_le_bytes(), &1u64.to_le_bytes()])[0], 1);
}
