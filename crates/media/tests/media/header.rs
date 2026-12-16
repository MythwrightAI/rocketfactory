//! Box headers: eight bytes, sixteen for a 64-bit size, and what is refused.

use rocketfactory_media::mp4::{Header, HeaderError, Size, Small};

fn head(bytes: &[u8]) -> [u8; 8] {
    bytes.try_into().unwrap()
}

#[test]
fn an_ordinary_header_is_eight_bytes_with_its_size_and_letters() {
    assert_eq!(
        Header::small(head(b"\0\0\0\x18ftyp")),
        Ok(Small::Whole(Header { name: *b"ftyp", size: Size::Of(24), length: 8 }))
    );
    assert_eq!(
        Header::small(head(b"\0\0\0\x08free")),
        Ok(Small::Whole(Header { name: *b"free", size: Size::Of(8), length: 8 }))
    );
}

#[test]
fn a_size_of_zero_runs_to_the_end_and_a_size_of_one_asks_for_the_next_eight_bytes() {
    assert_eq!(
        Header::small(head(b"\0\0\0\0mdat")),
        Ok(Small::Whole(Header { name: *b"mdat", size: Size::ToEnd, length: 8 }))
    );
    assert_eq!(Header::small(head(b"\0\0\0\x01mdat")), Ok(Small::Large(*b"mdat")));
    assert_eq!(
        Header::large(*b"mdat", (1u64 << 33).to_be_bytes()),
        Ok(Header { name: *b"mdat", size: Size::Of(1 << 33), length: 16 })
    );
    assert_eq!(Header::large(*b"mdat", 16u64.to_be_bytes()).map(|it| it.size), Ok(Size::Of(16)));
}

#[test]
fn a_size_smaller_than_its_header_is_refused() {
    for size in 2u32..=7 {
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&size.to_be_bytes());
        bytes[4..].copy_from_slice(b"moov");
        assert_eq!(Header::small(bytes), Err(HeaderError::Size { name: *b"moov", size: u64::from(size) }));
    }
    for size in [0u64, 1, 8, 15] {
        assert_eq!(Header::large(*b"moov", size.to_be_bytes()), Err(HeaderError::Size { name: *b"moov", size }));
    }
    assert_eq!(
        HeaderError::Size { name: *b"moov", size: 7 }.to_string(),
        "The box 'moov' says its size is 7 bytes, less than its own header."
    );
}

#[test]
fn the_placeholder_is_a_64_bit_size_of_zero_which_its_own_reading_refuses() {
    let placeholder = Header::PLACEHOLDER;
    assert_eq!(&placeholder, b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0");
    assert_eq!(Header::small(placeholder[..8].try_into().unwrap()), Ok(Small::Large(*b"mdat")));
    assert_eq!(
        Header::large(*b"mdat", placeholder[8..].try_into().unwrap()),
        Err(HeaderError::Size { name: *b"mdat", size: 0 })
    );
}

#[test]
fn a_header_is_written_small_where_its_size_fits_and_wide_where_it_does_not_and_reads_back_the_same() {
    let mut out = [0; 16];
    assert_eq!(Header::write(*b"moov", 108, &mut out), Ok(8));
    assert_eq!(&out[..8], b"\0\0\0\x6cmoov");
    assert_eq!(
        Header::small(out[..8].try_into().unwrap()),
        Ok(Small::Whole(Header { name: *b"moov", size: Size::Of(108), length: 8 }))
    );

    let mut out = [0; 16];
    assert_eq!(Header::write(*b"mdat", u64::from(u32::MAX), &mut out), Ok(8));
    assert_eq!(&out[..8], b"\xff\xff\xff\xffmdat");

    let big = u64::from(u32::MAX) + 1;
    let mut out = [0; 16];
    assert_eq!(Header::write(*b"mdat", big, &mut out), Ok(16));
    assert_eq!(Header::small(out[..8].try_into().unwrap()), Ok(Small::Large(*b"mdat")));
    assert_eq!(
        Header::large(*b"mdat", out[8..].try_into().unwrap()),
        Ok(Header { name: *b"mdat", size: Size::Of(big), length: 16 })
    );

    let mut out = [0; 16];
    assert_eq!(Header::write_wide(*b"mdat", 16, &mut out), Ok(16));
    assert_eq!(&out, b"\0\0\0\x01mdat\0\0\0\0\0\0\0\x10");
}

#[test]
fn a_header_is_never_written_smaller_than_itself() {
    let mut out = [0; 16];
    assert_eq!(Header::write(*b"free", 7, &mut out), Err(HeaderError::Short { name: *b"free", size: 7 }));
    assert_eq!(Header::write_wide(*b"mdat", 15, &mut out), Err(HeaderError::Short { name: *b"mdat", size: 15 }));
    assert_eq!(out, [0; 16]);
    assert_eq!(Header::write(*b"free", 8, &mut out), Ok(8));
}
