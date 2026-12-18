//! Timing for ordinary Opus packets from our encoder (RFC 6716 §3).
//! Checks framing, not the compressed contents. Never used to inspect external files.
//! The track's edit handles pre-skip once, so the first packet starts at zero.

use crate::mp4::Unit;

/// A continuous encoder stream on the 48 kHz media clock.
#[derive(Default, Debug)]
pub struct PacketClock {
    next: i64,
}

impl PacketClock {
    /// Time one packet for the muxer. A refused packet leaves the clock unchanged.
    pub fn packet<'a>(&mut self, bytes: &'a [u8]) -> Result<Unit<'a>, &'static str> {
        let duration = samples(bytes)?;
        let presentation = self.next;
        self.next = presentation.checked_add(i64::from(duration)).ok_or("The Opus track is too long.")?;
        Ok(Unit { bytes, presentation, duration, sync: true, description: 1 })
    }
}

fn byte(data: &mut &[u8]) -> Result<u8, &'static str> {
    let (&first, rest) = data.split_first().ok_or("The Opus packet header is incomplete.")?;
    *data = rest;
    Ok(first)
}

/// Each 255 consumes one length byte and reserves 254 trailing bytes.
fn unpad(data: &mut &[u8]) -> Result<(), &'static str> {
    loop {
        let n = byte(data)?;
        let end = data.len().checked_sub(usize::from(n.min(254))).ok_or("The Opus padding exceeds the packet.")?;
        *data = &data[..end];
        if n != 255 {
            return Ok(());
        }
    }
}

/// Return the decoded sample count per channel at 48 kHz, including any priming.
/// Zero-byte frames are legal. The final frame's size is always implicit.
pub fn samples(mut data: &[u8]) -> Result<u32, &'static str> {
    let toc = byte(&mut data)?;
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => 480 << (config % 2),
        _ => 120 << (config % 4),
    };
    let (count, variable, padded) = match toc & 3 {
        0 => (1, false, false),
        1 => (2, false, false),
        2 => (2, true, false),
        _ => {
            let flags = byte(&mut data)?;
            (flags & 63, flags & 128 != 0, flags & 64 != 0)
        }
    };
    let duration = frame * u32::from(count);
    if count == 0 || duration > 5760 {
        return Err("An Opus packet must contain at least one frame and at most 120 ms of sound.");
    }
    if padded {
        unpad(&mut data)?;
    }
    let size = if variable {
        // All explicit lengths precede the frames. Deduct them from the
        // remaining space without walking or copying the frame payloads.
        let mut used = 0;
        for _ in 1..count {
            let first = usize::from(byte(&mut data)?);
            used += if first < 252 { first } else { first + 4 * usize::from(byte(&mut data)?) };
        }
        data.len().checked_sub(used).ok_or("The Opus frames exceed the packet.")?
    } else {
        if !data.len().is_multiple_of(usize::from(count)) {
            return Err("The Opus packet cannot be divided into equal frames.");
        }
        data.len() / usize::from(count)
    };
    if size > 1275 {
        return Err("An Opus frame exceeds 1275 bytes.");
    }
    Ok(duration)
}
