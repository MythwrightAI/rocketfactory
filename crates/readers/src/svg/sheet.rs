//! The file's style sheets: its rules by name, class and id, kept as places in one text, each sheet without its
//! comments and read by itself.
//!
//! What is kept is charged before it is ([`Kept`]): the text as it grows, and the rooms of the list of rules, of their
//! classes and of the index they are found by. Nothing is kept for a rule but numbers. Every sheet is read by the one
//! scanner of CSS ([`css`](super::css)), once, by itself: what it leaves open ends with it, and is named.

use std::cmp::Ordering;

use super::SvgLimits;
use super::css::{self, Piece, ident};
use super::style::says_nothing;
use crate::ReadError;
use crate::kept::Kept;

/// A place in the sheet's text: where it begins, and how long it is.
type Span = (u32, u32);

/// A rule of a style sheet, one for each selector: what it asks of an element, how closely, where its block is, and its
/// place among the rules as they were written.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rule {
    name: Option<Span>,
    id: Option<Span>,
    /// Its classes, a run of the sheet's list of them in the order of their words.
    classes: (u32, u32),
    /// The length of its selector, which bounds what telling whether it is for an element compares of it.
    asks: u32,
    /// How many declarations its block parts into.
    declarations: u32,
    closeness: (u8, u8, u8),
    written: u32,
    block: Span,
}

/// What an index entry finds a rule by: its id, its first class where it has no id, its name where it has neither, or
/// nothing it asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum By {
    Id,
    Class,
    Name,
    Rest,
}

/// The rules of a file, in the order they hold, the last over the first, and found by what they ask for.
#[derive(Debug, Default)]
pub(super) struct Rules {
    text: String,
    all: Vec<Rule>,
    classes: Vec<Span>,
    /// Each rule by what it is found by and that word, then by its place in `all`.
    index: Vec<(By, u32)>,
    /// The selectors met so far, those not read among them.
    met: u64,
}

impl Rules {
    fn text(&self, (at, len): Span) -> &str {
        &self.text[at as usize..(at + len) as usize]
    }

    /// The word rule `at` is found by.
    fn key(&self, (by, at): (By, u32)) -> (By, &str) {
        let rule = &self.all[at as usize];
        let span = match by {
            By::Id => rule.id,
            By::Class => self.classes.get(rule.classes.0 as usize).copied(),
            By::Name => rule.name,
            By::Rest => None,
        };
        (by, span.map_or("", |span| self.text(span)))
    }

    /// The rules found by `by` and `word`, as a run of the index.
    fn found(&self, by: By, word: &str) -> &[(By, u32)] {
        let first = self.index.partition_point(|&entry| self.key(entry) < (by, word));
        let after = self.index.partition_point(|&entry| self.key(entry) <= (by, word));
        &self.index[first..after]
    }

    /// The rules that may be for an element of this name, id and classes (from [`classes`]), in the order they hold, each
    /// once. Those that are for it are among them; what it costs to tell is the caller's to count, by how many there
    /// are. The list made is charged before it is.
    pub(super) fn near(
        &self,
        name: &str,
        id: Option<&str>,
        classes: &[&str],
        kept: &mut Kept,
    ) -> Result<Vec<u32>, ReadError> {
        let by_id = id.map_or(&[][..], |id| self.found(By::Id, id));
        let runs = [self.found(By::Rest, ""), self.found(By::Name, name), by_id];
        let total = runs.iter().map(|run| run.len()).sum::<usize>()
            + classes.iter().map(|class| self.found(By::Class, class).len()).sum::<usize>();
        kept.blocks::<u32>(total)?;
        let mut near = crate::error::buffer(total)?;
        let runs = runs.into_iter().chain(classes.iter().map(|class| self.found(By::Class, class)));
        runs.for_each(|run| near.extend(run.iter().map(|&(_, at)| at)));
        near.sort_unstable();
        Ok(near)
    }

    /// Whether rule `at` is for an element of this name, id and classes (from [`classes`]), adding to `compared` the
    /// bytes telling it compares. The rule's classes and the element's are both in order, so each step passes one of
    /// either, and what is compared is no more than the rule's selector and the element's classes with a byte for each.
    pub(super) fn is_for(&self, at: u32, name: &str, id: Option<&str>, classes: &[&str], compared: &mut u64) -> bool {
        let rule = &self.all[at as usize];
        let mut same = |asked: &str, one: &str| {
            *compared += asked.len().min(one.len()) as u64 + 1;
            asked == one
        };
        if !(rule.name.is_none_or(|span| same(self.text(span), name))
            && rule.id.is_none_or(|span| id.is_some_and(|id| same(self.text(span), id))))
        {
            return false;
        }
        let (first, count) = rule.classes;
        let mut theirs = classes.iter();
        let mut have = theirs.next();
        for span in &self.classes[first as usize..(first + count) as usize] {
            let asked = self.text(*span);
            loop {
                let Some(one) = have else { return false };
                *compared += asked.len().min(one.len()) as u64 + 1;
                match (*one).cmp(asked) {
                    Ordering::Less => have = theirs.next(),
                    Ordering::Equal => break,
                    Ordering::Greater => return false,
                }
            }
        }
        true
    }

    /// The block of rule `at`.
    pub(super) fn block(&self, at: u32) -> &str {
        self.text(self.all[at as usize].block)
    }

    /// What reading rule `at`'s block is counted as: its bytes, and 16 for each declaration, as for each attribute.
    pub(super) fn weight(&self, at: u32) -> u64 {
        let rule = &self.all[at as usize];
        u64::from(rule.block.1) + 16 * u64::from(rule.declarations)
    }

    /// The length of rule `at`'s selector.
    pub(super) fn asks(&self, at: u32) -> u64 {
        u64::from(self.all[at as usize].asks)
    }

    /// Adds the rules of one style sheet, `sheet`, after those of the sheets before it, reading it in one pass. Says
    /// whether any was passed over that may say something (one for elements by where they are, for some screens alone,
    /// in another file, within a block); and whether the sheet was whole, with nothing left open or over.
    ///
    /// Every selector is counted against the limit on rules, those not read too. Whether a block says anything is asked
    /// of it once, however many selectors share it, and it is counted as read against `left`, at its bytes and 16 for
    /// each declaration: so the work is bounded by the sheet's own length.
    pub(super) fn add(
        &mut self,
        sheet: &str,
        limits: &SvgLimits,
        left: &mut u64,
        kept: &mut Kept,
    ) -> Result<(bool, bool), ReadError> {
        kept.text_room(&mut self.text, sheet.len())?;
        let Self { text, all, classes, met, .. } = self;
        let mut whole = true;
        let closed = css::part(sheet, text, |text, piece| {
            let (prelude, block, declarations, nested) = match piece {
                Piece::At { from, to } => {
                    let name = text[from + 1..to].split(|c: char| !(c.is_alphanumeric() || c == '-')).next();
                    whole &= name.is_some_and(|name| {
                        name.eq_ignore_ascii_case("charset") || name.eq_ignore_ascii_case("font-face")
                    });
                    return Ok(());
                }
                Piece::Rule { prelude, block, declarations, nested } => (prelude, block, declarations, nested),
            };
            let span = |part: &str| ((part.as_ptr() as usize - text.as_ptr() as usize) as u32, part.len() as u32);
            let (selectors, block) = (&text[prelude.0..prelude.1], &text[block.0..block.1]);
            // A list of selectors with a `;` in it (a stray one before it, as after a block) is no list, and CSS drops the
            // rule whole; so it is here, with nothing to name, since no reader of CSS draws it.
            if css::find(selectors, b";").is_some() {
                return Ok(());
            }
            // A block that holds a block holds a rule nested in it, which is not read.
            whole &= !nested;
            let mut says = None;
            for one in selectors.split(',') {
                if *met == limits.rules {
                    return Err(ReadError::past("style rules", limits.rules));
                }
                *met += 1;
                let Some((name, id, words, closeness)) = selector(css::trim(one)) else {
                    // A selector of a kind not read changes the picture only where its block says something.
                    let says = match says {
                        Some(says) => says,
                        None => {
                            let weight = block.len() as u64 + 16 * u64::from(declarations);
                            *left =
                                left.checked_sub(weight).ok_or(ReadError::past("bytes of text read", limits.text))?;
                            *says.insert(css::declarations(block).any(|(name, ..)| !says_nothing(name)))
                        }
                    };
                    whole &= !says;
                    continue;
                };
                let first = classes.len();
                for (_, class) in self::words(words).filter(|(kind, _)| *kind == '.') {
                    kept.room(classes, 1)?;
                    classes.push(span(class));
                }
                // In the order of their words, so that telling whether the rule is for an element is one walk.
                classes[first..].sort_unstable_by_key(|&(at, len)| &text[at as usize..(at + len) as usize]);
                let classes = (first as u32, (classes.len() - first) as u32);
                let (name, id, block, asks) = (name.map(span), id.map(span), span(block), css::trim(one).len() as u32);
                let written = all.len() as u32;
                kept.room(all, 1)?;
                all.push(Rule { name, id, classes, asks, declarations, closeness, written, block });
            }
            Ok(())
        })?;
        Ok((whole, closed))
    }

    /// The rules put in the order they hold, and found by what they ask for: done once, after the last sheet.
    pub(super) fn finish(&mut self, kept: &mut Kept) -> Result<(), ReadError> {
        self.all.sort_unstable_by_key(|rule| (rule.closeness, rule.written));
        kept.blocks::<(By, u32)>(self.all.len())?;
        let mut index = crate::error::buffer(self.all.len())?;
        for (at, rule) in (0u32..).zip(&self.all) {
            let by = match (rule.id, rule.classes.1, rule.name) {
                (Some(_), ..) => By::Id,
                (None, 1.., _) => By::Class,
                (None, 0, Some(_)) => By::Name,
                (None, 0, None) => By::Rest,
            };
            index.push((by, at));
        }
        index.sort_unstable_by(|a, b| self.key(*a).cmp(&self.key(*b)).then(a.1.cmp(&b.1)));
        self.index = index;
        Ok(())
    }
}

/// An element's classes, in order and each once, to find the rules near it and tell which are for it; charged first.
pub(super) fn classes<'c>(class: Option<&'c str>, kept: &mut Kept) -> Result<Vec<&'c str>, ReadError> {
    let count = class.map_or(0, |class| class.split_ascii_whitespace().count());
    kept.blocks::<&str>(count)?;
    let mut classes: Vec<&str> = crate::error::buffer(count)?;
    classes.extend(class.unwrap_or("").split_ascii_whitespace());
    classes.sort_unstable();
    classes.dedup();
    Ok(classes)
}

/// `text` (a `style` attribute) with its comments taken out, each a space; charged at the length of `text`, which it is
/// no longer than. Says too whether it was whole, and how many declarations it parts into.
pub(super) fn uncommented(text: &str, kept: &mut Kept) -> Result<(String, bool, u32, bool), ReadError> {
    kept.block(text.len())?;
    let mut plain = crate::error::text(text.len())?;
    let (whole, parts, block) = css::uncomment(text, &mut plain);
    Ok((plain, whole, parts, block))
}

/// `name`, `.class`, `#id`, `*` or these run together: its name, its id, its run of classes and id as written, and how
/// closely it asks.
type Selector<'a> = (Option<&'a str>, Option<&'a str>, &'a str, (u8, u8, u8));

fn selector(text: &str) -> Option<Selector<'_>> {
    let plain = |word: &str| ident(word);
    let mut close = (0u8, 0u8, 0u8);
    let first = text.find(['.', '#']).unwrap_or(text.len());
    let (name, run) = text.split_at(first);
    let name = match name {
        "" if run.is_empty() => return None,
        "" | "*" => None,
        name if plain(name) => {
            close.2 = 1;
            Some(name)
        }
        _ => return None,
    };
    let mut id = None;
    for (kind, word) in words(run) {
        if !plain(word) {
            return None;
        }
        if kind == '#' {
            if id.replace(word).is_some() {
                return None;
            }
            close.0 = 1;
        } else {
            close.1 = close.1.saturating_add(1);
        }
    }
    Some((name, id, run, close))
}

/// The words of a run of `.class` and `#id`, each with its mark.
fn words(mut rest: &str) -> impl Iterator<Item = (char, &str)> {
    std::iter::from_fn(move || {
        let kind = rest.chars().next()?;
        let end = rest[1..].find(['.', '#']).map_or(rest.len(), |at| at + 1);
        let word = &rest[1..end];
        rest = &rest[end..];
        Some((kind, word))
    })
}
