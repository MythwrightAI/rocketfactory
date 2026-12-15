//! Finding repeats: each position's longest earlier match within the window, along chains of positions whose next
//! three bytes hash alike, as zlib does (RFC 1951, 4). How many of a chain are tried, and whether a match waits a byte
//! for a longer one, is the level's.

/// The farthest back a match may reach.
pub(crate) const WINDOW: usize = 32_768;
/// The shortest match deflate codes, and the longest.
const SHORTEST: usize = 3;
const LONGEST: usize = 258;
const HASH_BITS: u32 = 15;

/// A literal byte (`length` 0, the byte in `value`) or a match of `length` bytes `value` back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) length: u16,
    pub(crate) value: u16,
}

/// How hard a level looks, in zlib's terms (its `configuration_table`, whose numbers these are).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Effort {
    /// With a match this long in hand, the look a byte later tries a quarter of the chain.
    pub(crate) good: usize,
    /// Lazy: a match shorter than this waits a byte to see if a longer one starts there. Not lazy: positions inside a
    /// match longer than this are not recorded.
    pub(crate) lazy: usize,
    /// A match this long is taken without trying further.
    pub(crate) nice: usize,
    /// Positions of a chain tried at most.
    pub(crate) chain: u32,
    /// Whether a match may wait a byte.
    pub(crate) waits: bool,
}

/// The tokens for `data[start..]`, `data[..start]` (at most [`WINDOW`] bytes) being what came before, to match into.
pub(crate) fn tokens(data: &[u8], start: usize, effort: Effort) -> Vec<Token> {
    let mut matcher = Matcher { data, head: vec![u32::MAX; 1 << HASH_BITS], chain: vec![u32::MAX; WINDOW], effort };
    for at in start.saturating_sub(WINDOW)..start {
        matcher.insert(at);
    }
    let mut out = Vec::with_capacity((data.len() - start) / 2 + 16);
    let mut at = start;
    while at < data.len() {
        let (mut length, mut distance) = matcher.longest(at, effort.chain);
        if effort.waits && length >= SHORTEST && length < effort.lazy && at + 1 < data.len() {
            matcher.insert(at);
            let chain = if length >= effort.good { effort.chain / 4 } else { effort.chain };
            let (next, next_distance) = matcher.longest(at + 1, chain.max(1));
            if next > length {
                out.push(Token { length: 0, value: u16::from(data[at]) });
                at += 1;
                (length, distance) = (next, next_distance);
            } else {
                // `at` is recorded already.
                out.push(Token { length: length as u16, value: distance as u16 });
                (at + 1..at + length).for_each(|p| matcher.insert(p));
                at += length;
                continue;
            }
        }
        if length >= SHORTEST {
            out.push(Token { length: length as u16, value: distance as u16 });
            if effort.waits || length <= effort.lazy {
                (at..at + length).for_each(|p| matcher.insert(p));
            } else {
                matcher.insert(at);
            }
            at += length;
        } else {
            out.push(Token { length: 0, value: u16::from(data[at]) });
            matcher.insert(at);
            at += 1;
        }
    }
    out
}

struct Matcher<'a> {
    data: &'a [u8],
    /// The latest position of each hash.
    head: Vec<u32>,
    /// For each position (modulo the window), the one before it of the same hash.
    chain: Vec<u32>,
    effort: Effort,
}

impl Matcher<'_> {
    fn hash(&self, at: usize) -> usize {
        let d = self.data;
        ((usize::from(d[at]) << 10) ^ (usize::from(d[at + 1]) << 5) ^ usize::from(d[at + 2])) & ((1 << HASH_BITS) - 1)
    }

    /// Records that the three bytes at `at` begin there.
    fn insert(&mut self, at: usize) {
        if at + SHORTEST > self.data.len() {
            return;
        }
        let h = self.hash(at);
        self.chain[at % WINDOW] = self.head[h];
        self.head[h] = at as u32;
    }

    /// The longest match for `at` and how far back it is; a length under [`SHORTEST`] where there is none.
    fn longest(&self, at: usize, chain: u32) -> (usize, usize) {
        let data = self.data;
        let most = (data.len() - at).min(LONGEST);
        if most < SHORTEST {
            return (0, 0);
        }
        let (mut best, mut distance) = (0, 0);
        let mut candidate = self.head[self.hash(at)];
        let mut tries = chain;
        while candidate != u32::MAX && tries > 0 {
            let from = candidate as usize;
            if from >= at || at - from > WINDOW {
                break;
            }
            if data[from + best] == data[at + best] {
                let length =
                    data[from..from + most].iter().zip(&data[at..at + most]).take_while(|(a, b)| a == b).count();
                if length > best {
                    (best, distance) = (length, at - from);
                    if length >= most || length >= self.effort.nice {
                        break;
                    }
                }
            }
            let next = self.chain[from % WINDOW];
            if next == u32::MAX || next as usize >= from {
                break;
            }
            candidate = next;
            tries -= 1;
        }
        (best, distance)
    }
}
