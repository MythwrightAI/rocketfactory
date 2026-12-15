//! Huffman codes no longer than a limit, and their canonical form.
//!
//! The lengths are found by package-merge (Larmore and Hirschberg, 1990), which gives the least total length any code
//! within the limit can, so the limit never costs more than it must. The codes are deflate's canonical ones (RFC 1951,
//! 3.2.2), reversed, since deflate sends a code from its most significant bit and [`Bits`](super::bits::Bits) puts
//! the least significant first.

/// One item of a package-merge list: a symbol, or two items of the list below joined.
#[derive(Clone, Copy)]
struct Item {
    weight: u64,
    leaf: Option<u16>,
    below: usize,
}

/// The length of each symbol's code for `frequencies`, none longer than `limit`; 0 for a symbol never used. The
/// caller gives two used symbols at least, as deflate's codes need.
pub(crate) fn lengths(frequencies: &[u32], limit: u32) -> Vec<u8> {
    let mut leaves: Vec<Item> = frequencies
        .iter()
        .enumerate()
        .filter(|(_, f)| **f > 0)
        .map(|(symbol, f)| Item { weight: u64::from(*f), leaf: Some(symbol as u16), below: 0 })
        .collect();
    leaves.sort_by_key(|item| (item.weight, item.leaf));
    let mut lengths = vec![0u8; frequencies.len()];
    if leaves.len() < 2 {
        leaves.iter().for_each(|item| lengths[usize::from(item.leaf.unwrap_or(0))] = 1);
        return lengths;
    }
    debug_assert!(leaves.len() <= 1 << limit, "more symbols than codes of the limit");
    let mut lists = vec![leaves.clone()];
    for _ in 1..limit {
        let previous = lists.last().expect("one list at least");
        let packages = previous.as_chunks::<2>().0.iter().enumerate().map(|(i, pair)| Item {
            weight: pair[0].weight + pair[1].weight,
            leaf: None,
            below: 2 * i,
        });
        let mut merged = Vec::with_capacity(leaves.len() + previous.len() / 2);
        let mut packages = packages.peekable();
        let mut symbols = leaves.iter().peekable();
        loop {
            match (symbols.peek(), packages.peek()) {
                (Some(s), Some(p)) if s.weight <= p.weight => merged.push(*symbols.next().expect("peeked")),
                (_, Some(_)) => merged.push(packages.next().expect("peeked")),
                (Some(_), None) => merged.push(*symbols.next().expect("peeked")),
                (None, None) => break,
            }
        }
        lists.push(merged);
    }
    // The first 2n − 2 items of the last list; each time a symbol is among them, at any depth, its code is a bit longer.
    let mut todo: Vec<(usize, usize)> = (0..2 * leaves.len() - 2).map(|i| (lists.len() - 1, i)).collect();
    while let Some((level, i)) = todo.pop() {
        let item = lists[level][i];
        match item.leaf {
            Some(symbol) => lengths[usize::from(symbol)] += 1,
            None => todo.extend([(level - 1, item.below), (level - 1, item.below + 1)]),
        }
    }
    lengths
}

/// Each symbol's canonical code for `lengths`, its bits reversed for sending lowest first.
pub(crate) fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u16; 16];
    lengths.iter().filter(|l| **l > 0).for_each(|l| count[usize::from(*l)] += 1);
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                return 0;
            }
            let code = next[usize::from(length)];
            next[usize::from(length)] += 1;
            code.reverse_bits() >> (16 - u16::from(length))
        })
        .collect()
}
