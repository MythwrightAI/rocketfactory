//! What a reader keeps, charged before it is kept against a most of its own: each block with what the allocator may
//! round it up to, and each list's room as it grows, the whole of each new room, so what is let go of on the way is
//! counted too. Every reader that holds what a file says beside its pixels (a document, an interchange, a drawing, a
//! movie's tables) charges each block through this one helper, so none is charged another way.

use rocketfactory_timeline::BLOCK;

use crate::ReadError;
use crate::error::within;

/// The bytes charged so far, and the most there may be; and the steps a reader has taken, which a test holds to the
/// bytes.
#[derive(Debug)]
pub(crate) struct Kept {
    kept: u64,
    most: u64,
    /// What the most is of, as a refusal says it.
    what: &'static str,
    steps: u64,
}

impl Kept {
    pub(crate) const fn new(most: u64, what: &'static str) -> Self {
        Self { kept: 0, most, what, steps: 0 }
    }

    /// Charges a block about to be kept, of a thing and `more` bytes beside it, with its rounding ([`Kept::block`]).
    pub(crate) fn keeps<T>(&mut self, more: usize) -> Result<(), ReadError> {
        self.block(size_of::<T>().saturating_add(more))
    }

    /// Charges a list of `len` things of `T` made at exactly that room, as one block. It is counted in 64 bits on every
    /// target, so a list too long for a 32-bit address space is charged what it asks there too, never 4 GiB.
    pub(crate) fn list<T>(&mut self, len: u64) -> Result<(), ReadError> {
        let bytes = len.checked_mul(size_of::<T>() as u64).and_then(|it| it.checked_add(BLOCK as u64));
        self.kept = within(self.what, bytes.and_then(|it| self.kept.checked_add(it)), self.most)?;
        Ok(())
    }

    /// Counts `steps` taken: an entry read, a box visited, a chunk held to the media, a probe of a search.
    pub(crate) const fn step(&mut self, steps: u64) {
        self.steps = self.steps.saturating_add(steps);
    }

    /// The steps counted so far.
    pub(crate) const fn steps(&self) -> u64 {
        self.steps
    }

    /// The bytes charged so far.
    pub(crate) const fn kept(&self) -> u64 {
        self.kept
    }

    /// Charges `bytes` about to be kept.
    pub(crate) fn charge(&mut self, bytes: usize) -> Result<(), ReadError> {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.kept = within(self.what, self.kept.checked_add(bytes), self.most)?;
        Ok(())
    }

    /// Charges a block of `bytes` about to be kept, and what the allocator may round it up to: every block kept is
    /// charged through this, so none is charged without it.
    pub(crate) fn block(&mut self, bytes: usize) -> Result<(), ReadError> {
        self.charge(bytes.saturating_add(BLOCK))
    }

    /// Charges a block of `count` things of `T`.
    pub(crate) fn blocks<T>(&mut self, count: usize) -> Result<(), ReadError> {
        self.block(count.saturating_mul(size_of::<T>()))
    }

    /// Charges a text of `len` bytes kept behind a shared pointer: a block of its counts beside its bytes.
    pub(crate) fn name(&mut self, len: usize) -> Result<(), ReadError> {
        self.block(2 * size_of::<usize>() + len)
    }

    /// Makes room in `list` for `more` things beside those it has, charging the room it grows into, as a list grows:
    /// twice what it had, or what it needs where that is more, and four at the least.
    pub(crate) fn room<T>(&mut self, list: &mut Vec<T>, more: usize) -> Result<(), ReadError> {
        let need = list.len().saturating_add(more);
        if need > list.capacity() {
            let room = grown(list.capacity(), need);
            self.blocks::<T>(room)?;
            list.reserve_exact(room - list.len());
        }
        Ok(())
    }

    /// The same for a text, whose bytes grow as a list's do, eight at the least.
    pub(crate) fn text_room(&mut self, text: &mut String, more: usize) -> Result<(), ReadError> {
        let need = text.len().saturating_add(more);
        if need > text.capacity() {
            let room = (2 * text.capacity()).max(need).max(8);
            self.block(room)?;
            text.reserve_exact(room - text.len());
        }
        Ok(())
    }

    /// Charges the rooms a list that some other code grows a thing at a time takes, from `room` until it holds `need`,
    /// and says the room it comes to.
    pub(crate) fn rooms<T>(&mut self, mut room: usize, need: usize) -> Result<usize, ReadError> {
        while room < need {
            room = grown(room, room + 1);
            self.blocks::<T>(room)?;
        }
        Ok(room)
    }
}

/// The room a list of room `room` grows into to hold `need`.
const fn grown(room: usize, need: usize) -> usize {
    let twice = room.saturating_mul(2);
    let room = if twice > need { twice } else { need };
    if room > 4 { room } else { 4 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list is counted in 64 bits on every target: one of 2^30 things of 8 bytes is charged 8 GiB in WebAssembly as
    /// natively, and refused below that; one past any address space is refused, never charged less.
    #[test]
    fn a_list_is_counted_in_64_bits_on_every_target() {
        let mut kept = Kept::new(u64::MAX, "bytes of what it says");
        kept.list::<u64>(1 << 30).expect("charged");
        assert_eq!(kept.kept(), (8 << 30) + BLOCK as u64);
        let mut kept = Kept::new(8 << 30, "bytes of what it says");
        assert!(kept.list::<u64>(1 << 30).is_err(), "8 GiB and a block, past 8 GiB");
        let mut kept = Kept::new(u64::MAX, "bytes of what it says");
        assert!(kept.list::<u64>(u64::MAX / 4).is_err(), "past what 64 bits count");
    }
}
