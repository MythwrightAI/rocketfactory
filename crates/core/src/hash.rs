//! What a piece of content is, by its bytes: [`ContentHash`].
//!
//! Argo keyed its caches by a 64-bit hash from the standard library's hasher, enough "while everything is in one
//! process", and said a persisted cache would want a wider one. rocketfactory's are persisted from the start: a
//! document version is a manifest of hashes, chunks are carried between linked devices, and the hashed bytes come
//! from files that are hostile. So a content hash here is SHA-256 (FIPS 180-4): 256 bits, the same on every system
//! and in every release, and not open to a chosen collision. It is written here because no dependency is fetched;
//! the published test vectors hold it.
//!
//! Its text form names the algorithm, `sha256:` and 64 lowercase hex digits, so a later algorithm is told apart
//! rather than mistaken for this one.

use std::fmt;
use std::str::FromStr;

/// The identity of a piece of content: equal hashes mean interchangeable content.
///
/// Made by [`ContentHash::of`] for plain bytes, or by a [`ContentHasher`] for a value written field by field.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// The prefix of the text form, naming the algorithm.
    pub const PREFIX: &str = "sha256:";

    /// The hash of `bytes`, as they are.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        let mut sha = Sha256::new();
        sha.update(bytes);
        Self(sha.finish())
    }

    /// The hash's own 32 bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The 32 bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for ContentHash {
    /// `sha256:` and 64 lowercase hex digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Self::PREFIX)?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Why a text is not a content hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentHashParseError;

impl fmt::Display for ContentHashParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("A content hash is written as sha256: and 64 lowercase hex digits.")
    }
}

impl std::error::Error for ContentHashParseError {}

impl FromStr for ContentHash {
    type Err = ContentHashParseError;

    /// The text form back, and only it: the prefix, then exactly 64 lowercase hex digits.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let hex = text.strip_prefix(Self::PREFIX).ok_or(ContentHashParseError)?.as_bytes();
        if hex.len() != 64 {
            return Err(ContentHashParseError);
        }
        let digit = |c: u8| match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            _ => Err(ContentHashParseError),
        };
        let mut bytes = [0u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(hex.as_chunks::<2>().0) {
            *byte = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Ok(Self(bytes))
    }
}

/// A value written into a [`ContentHasher`] field by field.
///
/// Each write is framed, so two different sequences of fields cannot spell the same bytes: integers and floats
/// are fixed width and little-endian, text and byte runs carry their length first, and a value starts with a tag
/// naming what it is. Floats are written by their bits, so `-0.0` and `0.0` (and two NaNs) are told apart: a hash
/// may tell apart what is equal, never join what is not.
pub trait HashContent {
    /// Writes this value's content into `hasher`.
    fn hash_content(&self, hasher: &mut ContentHasher);

    /// This value's content hash, on its own.
    fn content_hash(&self) -> ContentHash {
        let mut hasher = ContentHasher::new();
        self.hash_content(&mut hasher);
        hasher.finish()
    }
}

/// Builds a [`ContentHash`] from fields; see [`HashContent`] for how they are framed.
#[derive(Clone)]
pub struct ContentHasher(Sha256);

impl ContentHasher {
    /// An empty hasher.
    #[must_use]
    pub fn new() -> Self {
        Self(Sha256::new())
    }

    /// A tag naming what follows: a value's kind, as its stable name.
    pub fn tag(&mut self, name: &str) -> &mut Self {
        self.str(name)
    }

    /// Raw bytes, length first.
    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.u64(bytes.len() as u64);
        self.0.update(bytes);
        self
    }

    /// Text, length first.
    pub fn str(&mut self, text: &str) -> &mut Self {
        self.bytes(text.as_bytes())
    }

    /// One byte.
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.0.update(&[value]);
        self
    }

    /// A boolean, as one byte.
    pub fn bool(&mut self, value: bool) -> &mut Self {
        self.u8(u8::from(value))
    }

    /// A `u32`, little-endian.
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.0.update(&value.to_le_bytes());
        self
    }

    /// An `i32`, little-endian.
    pub fn i32(&mut self, value: i32) -> &mut Self {
        self.0.update(&value.to_le_bytes());
        self
    }

    /// A `u64`, little-endian.
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.0.update(&value.to_le_bytes());
        self
    }

    /// An `i64`, little-endian.
    pub fn i64(&mut self, value: i64) -> &mut Self {
        self.0.update(&value.to_le_bytes());
        self
    }

    /// An `f32`, by its bits.
    pub fn f32(&mut self, value: f32) -> &mut Self {
        self.u32(value.to_bits())
    }

    /// An `f64`, by its bits.
    pub fn f64(&mut self, value: f64) -> &mut Self {
        self.u64(value.to_bits())
    }

    /// Another hash, as its 32 bytes.
    pub fn hash(&mut self, hash: ContentHash) -> &mut Self {
        self.0.update(&hash.0);
        self
    }

    /// Any value that writes itself.
    pub fn value(&mut self, value: &impl HashContent) -> &mut Self {
        value.hash_content(self);
        self
    }

    /// The hash of everything written.
    #[must_use]
    pub fn finish(&self) -> ContentHash {
        ContentHash(self.0.clone().finish())
    }
}

impl Default for ContentHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// SHA-256's round constants: the first 32 bits of the fractional parts of the cube roots of the first 64 primes.
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// SHA-256's initial state: the first 32 bits of the fractional parts of the square roots of the first 8 primes.
const H0: [u32; 8] =
    [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];

/// SHA-256 over a stream of bytes (FIPS 180-4, section 6.2).
#[derive(Clone)]
struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    length: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self { state: H0, block: [0; 64], filled: 0, length: 0 }
    }

    fn update(&mut self, mut bytes: &[u8]) {
        self.length = self.length.wrapping_add(bytes.len() as u64);
        while !bytes.is_empty() {
            let take = (64 - self.filled).min(bytes.len());
            self.block[self.filled..self.filled + take].copy_from_slice(&bytes[..take]);
            self.filled += take;
            bytes = &bytes[take..];
            if self.filled == 64 {
                compress(&mut self.state, &self.block);
                self.filled = 0;
            }
        }
    }

    fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        // A one bit, zeros to 56 bytes into a block, then the length in bits, big-endian.
        self.block[self.filled] = 0x80;
        self.block[self.filled + 1..].fill(0);
        if self.filled >= 56 {
            compress(&mut self.state, &self.block);
            self.block = [0; 64];
        }
        self.block[56..].copy_from_slice(&bits.to_be_bytes());
        compress(&mut self.state, &self.block);
        let mut out = [0u8; 32];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *chunk = word.to_be_bytes();
        }
        out
    }
}

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (word, chunk) in w.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*chunk);
    }
    for t in 16..64 {
        let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
        let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
        w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (k, w) in K.iter().zip(w) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let t1 = h.wrapping_add(s1).wrapping_add(choose).wrapping_add(*k).wrapping_add(w);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(majority);
        (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
    }
    for (word, add) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(add);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(hash: ContentHash) -> String {
        hash.to_string().trim_start_matches(ContentHash::PREFIX).to_owned()
    }

    /// The test vectors FIPS 180-4's examples and NIST's validation system publish.
    #[test]
    fn sha256_gives_the_published_answers() {
        let cases: [(&[u8], &str); 4] = [
            (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(hex(ContentHash::of(input)), want, "{:?}", String::from_utf8_lossy(input));
        }
        assert_eq!(
            hex(ContentHash::of(&vec![b'a'; 1_000_000])),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    /// The padding's edges: a message that leaves exactly room for the length, and one that leaves one byte too few.
    #[test]
    fn streaming_in_pieces_is_hashing_in_one() {
        for length in [0usize, 1, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 1000] {
            let message: Vec<u8> = (0..length).map(|i| (i * 31 % 251) as u8).collect();
            let whole = ContentHash::of(&message);
            for piece in [1usize, 3, 63, 64, 65] {
                let mut sha = Sha256::new();
                message.chunks(piece).for_each(|chunk| sha.update(chunk));
                assert_eq!(ContentHash(sha.finish()), whole, "length {length} in pieces of {piece}");
            }
        }
    }

    #[test]
    fn the_text_form_round_trips_and_refuses_anything_else() {
        let hash = ContentHash::of(b"abc");
        let text = hash.to_string();
        assert_eq!(text, "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(text.parse::<ContentHash>(), Ok(hash));
        assert_eq!(format!("{hash:?}"), text);
        for bad in [
            "",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015a",
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015add",
            "sha256:ga7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "sha1:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ] {
            assert_eq!(bad.parse::<ContentHash>(), Err(ContentHashParseError), "{bad:?}");
        }
        assert_eq!(ContentHash::from_bytes(*hash.as_bytes()), hash);
    }

    /// Framing: two fields cannot run together into the same bytes as two others.
    #[test]
    fn fields_are_framed_so_they_cannot_run_together() {
        let ab_c = ContentHasher::new().str("ab").str("c").finish();
        let a_bc = ContentHasher::new().str("a").str("bc").finish();
        assert_ne!(ab_c, a_bc);
        assert_ne!(ContentHasher::new().f64(0.0).finish(), ContentHasher::new().f64(-0.0).finish());
        assert_ne!(ContentHasher::new().finish(), ContentHasher::new().bytes(b"").finish());
        assert_eq!(ContentHasher::new().i64(7).u8(1).finish(), ContentHasher::new().i64(7).bool(true).finish());
    }
}
