//! What a file can make a reader do is held to the file's size, counted in what the reader does and not by a clock.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Refusal;
use rocketfactory_formats::limits::Refused;
use rocketfactory_readers::{ReadError, inflate, read};

use super::built::{longs, short, tiff};
use super::options;

/// Bits put into bytes, the lowest first, as deflate has them.
#[derive(Default)]
pub(crate) struct Bits {
    pub(crate) bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    /// The `n` lowest bits of `value`, the lowest first.
    pub(crate) fn put(&mut self, value: u32, n: usize) {
        for i in 0..n {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().expect("just made") |= (((value >> i) & 1) as u8) << (self.count % 8);
            self.count += 1;
        }
    }
}

/// A zlib stream of `blocks` blocks of nothing, with the fixed codes or codes of their own, then one that stores `last`.
fn of_nothing(blocks: usize, dynamic: bool, last: &[u8]) -> Vec<u8> {
    let mut bits = Bits::default();
    for _ in 0..blocks {
        if dynamic {
            // A code for nothing but the end: 257 lengths, a distance, and 18 lengths of the lengths' own code, where 18
            // (a run of zeros) and 1 have a bit each, the fourth from last and the last of them.
            bits.put(0b100, 3);
            bits.put(0, 5 + 5);
            bits.put(14, 4);
            for i in 0..18 {
                bits.put(u32::from(i == 2 || i == 17), 3);
            }
            // 138 zeros and 118, then a 1 for the end and a 1 for the distance.
            bits.put(1, 1);
            bits.put(127, 7);
            bits.put(1, 1);
            bits.put(107, 7);
            bits.put(0, 2);
            bits.put(0, 1);
        } else {
            bits.put(0b010, 3);
            bits.put(0, 7);
        }
    }
    bits.put(0b001, 3);
    let mut out = vec![0x78, 0x01];
    out.extend(bits.bytes);
    out.extend((last.len() as u16).to_le_bytes());
    out.extend((!(last.len() as u16)).to_le_bytes());
    out.extend(last);
    out.extend(rocketfactory_formats::Adler32::new().update(last).value().to_be_bytes());
    out
}

#[test]
fn a_streams_work_grows_with_its_own_bytes_and_the_fixed_codes_are_not_made_again() {
    for blocks in [1, 100, 20_000] {
        let fixed = of_nothing(blocks, false, b"x");
        let made = inflate::zlib(&fixed, 1, "the test").expect("inflated");
        assert_eq!((made.bytes.as_slice(), made.taken, made.laid), (&b"x"[..], fixed.len(), 0), "{blocks} blocks");
        // Codes of a block's own are laid out again for each, which costs at most some 25 lengths a byte.
        let dynamic = of_nothing(blocks, true, b"x");
        let made = inflate::zlib(&dynamic, 1, "the test").expect("inflated");
        assert_eq!(made.laid, blocks as u64 * (19 + 257 + 1));
        assert!(made.laid <= 32 * dynamic.len() as u64, "{} lengths for {} bytes", made.laid, dynamic.len());
    }
}

/// A TIFF a pixel wide, each row a strip of its own, every strip the same deflated stream where they `share` it.
fn strips(rows: u32, blocks: usize, share: bool) -> Vec<u8> {
    let stream = of_nothing(blocks, false, &[90]);
    let (length, copies) = (stream.len() as u32, if share { 1 } else { rows });
    let at: Vec<u32> = (0..rows).map(|row| 8 + if share { 0 } else { row * length }).collect();
    let data = stream.repeat(copies as usize);
    tiff(
        &data,
        vec![
            longs(256, &[1]),
            longs(257, &[rows]),
            short(258, 8),
            short(259, 8),
            short(262, 1),
            longs(273, &at),
            longs(278, &[1]),
            longs(279, &vec![length; rows as usize]),
        ],
    )
}

#[test]
fn strips_that_lie_over_each_other_are_refused_before_any_is_inflated() {
    // Each strip in its own place: read, however many there are.
    let apart = strips(64, 50, false);
    assert!(read(&apart, &options(WorkingSpace::LinearSrgb)).is_ok());
    // The council's file: 1,024 strips that all point at one stream of blocks of nothing, 16 KB in all. The reader
    // inflated it 1,024 times, in seconds; at 65 KB it took a minute and a half.
    let shared = strips(1024, 6500, true);
    let error = read(&shared, &options(WorkingSpace::LinearSrgb)).expect_err("refused");
    let ReadError::Refused(Refused::Limit(Refusal::PastLimit { asked, limit, .. })) = &error else {
        panic!("refused for its work, not for {error}")
    };
    assert_eq!(*limit, shared.len() as u64, "the file's own size");
    assert!(asked.is_some_and(|asked| asked > 500 * shared.len() as u64), "{error}");
    assert!(shared == include_bytes!("../../fuzz/crashes/tiff/a-thousand-strips-over-one-stream-of-nothing.tif"));
    // Only just past the file's size is past it.
    let two = strips(2, 2000, true);
    assert!(matches!(
        read(&two, &options(WorkingSpace::LinearSrgb)),
        Err(ReadError::Refused(Refused::Limit(Refusal::PastLimit { .. })))
    ));
}
