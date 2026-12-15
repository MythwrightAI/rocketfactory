//! PackBits, the run-length code the layered format's rows use: a header byte `n`, then `n + 1` bytes as they are
//! for `n` from 0 to 127, or one byte repeated `1 − n` times for `n` from −127 to −1.

/// The most a row of `length` bytes can take coded: a header for each 128 bytes as they are.
pub(crate) const fn at_most(length: usize) -> usize {
    length + length.div_ceil(128)
}

/// `row` coded, onto `out`. A run of three or more of one byte is coded as a repeat; shorter ones go as they are.
pub(crate) fn pack(row: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < row.len() {
        let same = row[i..].iter().take(128).take_while(|b| **b == row[i]).count();
        if same >= 3 {
            out.push((1 - same as i16) as u8);
            out.push(row[i]);
            i += same;
            continue;
        }
        let start = i;
        while i < row.len() && i - start < 128 {
            if i + 2 < row.len() && row[i] == row[i + 1] && row[i] == row[i + 2] {
                break;
            }
            i += 1;
        }
        out.push((i - start - 1) as u8);
        out.extend_from_slice(&row[start..i]);
    }
}
