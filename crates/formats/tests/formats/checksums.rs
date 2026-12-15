//! CRC-32 and Adler-32 held to their published check values.

use rocketfactory_formats::{Adler32, Crc32};

#[test]
fn crc32_gives_the_published_check_values() {
    // The check value of the CRC catalogue's "123456789", and a pangram's.
    assert_eq!(Crc32::of(b"123456789"), 0xCBF4_3926);
    assert_eq!(Crc32::of(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    assert_eq!(Crc32::of(b""), 0);
    // Taken in pieces, the same.
    let whole = b"The quick brown fox jumps over the lazy dog";
    assert_eq!(Crc32::new().update(&whole[..10]).update(&whole[10..]).value(), Crc32::of(whole));
}

#[test]
fn adler32_gives_the_published_values_and_reduces_without_overflowing() {
    // RFC 1950's own example, and a long run of the largest byte, past the 5,552 bytes between reductions.
    assert_eq!(Adler32::of(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(Adler32::of(&[0xFF; 100_000]), 0x149A_302C);
    assert_eq!(Adler32::of(b""), 1);
    let data = [0xFFu8; 100_000];
    assert_eq!(Adler32::new().update(&data[..7_000]).update(&data[7_000..]).value(), Adler32::of(&data));
}
