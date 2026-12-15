//! Bits written as deflate packs them: each value's least significant bit first, into bytes from their lowest bit.

/// A stream of bits becoming bytes.
#[derive(Debug, Default)]
pub(crate) struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// The low `count` bits of `value` (at most 32), lowest first.
    pub(crate) fn put(&mut self, value: u32, count: u32) {
        debug_assert!(count <= 32 && (count == 32 || value >> count == 0), "{value} in {count} bits");
        self.held |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// Fills the byte begun with zero bits.
    pub(crate) fn align(&mut self) {
        if self.count > 0 {
            self.out.push(self.held as u8);
            self.held = 0;
            self.count = 0;
        }
    }

    /// `bytes` as they are, after [`Bits::align`].
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        debug_assert_eq!(self.count, 0, "bytes are written on a byte's edge");
        self.out.extend_from_slice(bytes);
    }

    /// The whole bytes written so far, taken away.
    pub(crate) fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }
}
