//! The checksums the formats carry: CRC-32 (PNG's chunks) and Adler-32 (zlib's streams).

/// CRC-32 as PNG and zlib's gzip use it: the polynomial `0xEDB88320` (reflected), the register started at all ones and
/// inverted at the end. Its table is made by the compiler.
#[derive(Clone, Copy, Debug)]
pub struct Crc32(u32);

const TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

impl Crc32 {
    /// A checksum of nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(0xFFFF_FFFF)
    }

    /// The checksum with `bytes` taken in.
    #[must_use]
    pub fn update(self, bytes: &[u8]) -> Self {
        Self(bytes.iter().fold(self.0, |c, b| TABLE[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8)))
    }

    /// The checksum of what was taken in.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }

    /// The checksum of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> u32 {
        Self::new().update(bytes).value()
    }
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

/// Adler-32 (RFC 1950): two sums modulo 65521, the second of the first.
#[derive(Clone, Copy, Debug)]
pub struct Adler32 {
    a: u32,
    b: u32,
}

impl Adler32 {
    /// A checksum of nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { a: 1, b: 0 }
    }

    /// The checksum with `bytes` taken in. The sums are reduced every 5,552 bytes, the most that cannot overflow.
    #[must_use]
    pub fn update(self, bytes: &[u8]) -> Self {
        let (mut a, mut b) = (self.a, self.b);
        for run in bytes.chunks(5552) {
            for byte in run {
                a += u32::from(*byte);
                b += a;
            }
            a %= 65521;
            b %= 65521;
        }
        Self { a, b }
    }

    /// The checksum of what was taken in.
    #[must_use]
    pub const fn value(self) -> u32 {
        (self.b << 16) | self.a
    }

    /// The checksum of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> u32 {
        Self::new().update(bytes).value()
    }
}

impl Default for Adler32 {
    fn default() -> Self {
        Self::new()
    }
}
