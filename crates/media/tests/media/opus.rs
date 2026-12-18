use rocketfactory_media::opus::{PacketClock, samples};

#[test]
fn every_toc_and_frame_count_including_the_120_ms_boundary() {
    // Table 2, in tenths of a millisecond, independent of the sample arithmetic.
    let lengths = [
        100, 200, 400, 600, 100, 200, 400, 600, 100, 200, 400, 600, 100, 200, 100, 200, 25, 50, 100, 200, 25, 50, 100,
        200, 25, 50, 100, 200, 25, 50, 100, 200,
    ];
    for toc in 0..=255u8 {
        let ticks = lengths[usize::from(toc >> 3)];
        for flags in 0..=255u8 {
            let mut packet = vec![toc];
            let count = match toc & 3 {
                0 => 1,
                1 => 2,
                2 => {
                    packet.push(1);
                    2
                }
                _ => {
                    packet.push(flags);
                    if flags & 64 != 0 {
                        packet.push(0);
                    }
                    if flags & 128 != 0 {
                        packet.extend(std::iter::repeat_n(1, usize::from(flags & 63).saturating_sub(1)));
                    }
                    flags & 63
                }
            };
            packet.extend(std::iter::repeat_n(42, usize::from(count)));
            let time = ticks * u32::from(count);
            let want = (1..=1200).contains(&time).then_some(time * 48 / 10);
            assert_eq!(samples(&packet).ok(), want, "{toc} {flags}");
            if toc & 3 != 3 {
                break;
            }
        }
    }
}

#[test]
fn variable_lengths_and_padding_are_excluded_from_frame_sizes() {
    for size in 0..=1275 {
        let mut packet = vec![2];
        if size < 252 {
            packet.push(size as u8);
        } else {
            packet.extend([252 + (size % 4) as u8, ((size - 252) / 4) as u8]);
        }
        packet.resize(packet.len() + size, 9);
        assert_eq!(samples(&packet), Ok(960));
        if size > 0 {
            assert!(samples(&packet[..packet.len() - 1]).is_err());
        }
        packet.extend([0; 1275]);
        assert_eq!(samples(&packet), Ok(960));
        packet.push(0);
        assert!(samples(&packet).is_err());
    }
    let mut packet = vec![3, 0xc3, 255, 255, 2, 1, 252, 0];
    packet.extend([0; 1 + 252 + 1275 + 510]);
    assert_eq!(samples(&packet), Ok(1440));
    packet.push(0);
    assert!(samples(&packet).is_err());
    for packet in [&[0][..], &[1], &[2, 0], &[3, 0x82, 0]] {
        assert!(samples(packet).is_ok());
    }
}

#[test]
fn malformed_framing_never_advances_the_clock() {
    let mut clock = PacketClock::default();
    assert_eq!(clock.packet(&[0xfc]).unwrap().presentation, 0);
    for bad in [
        &[][..],
        &[1, 0],
        &[2],
        &[2, 252],
        &[2, 2, 1],
        &[3],
        &[3, 0],
        &[3, 13],
        &[3, 0x41],
        &[3, 0x41, 255],
        &[3, 0x41, 2, 0],
        &[3, 0x42, 1, 2, 3],
        &[3, 0x83, 0],
        &[3, 0x83, 1, 1, 0],
        &[3, 0x82, 255],
        &[0; 1277],
        &[1; 2553],
    ] {
        assert!(clock.packet(bad).unwrap_err().ends_with('.'));
    }
    assert_eq!(clock.packet(&[0x80]).unwrap().presentation, 960);
    assert_eq!(clock.packet(&[0]).unwrap().presentation, 1080);
}
