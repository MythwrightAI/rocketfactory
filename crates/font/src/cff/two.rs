//! CFF2 uses 32-bit INDEX counts, an unwrapped top DICT and implicit returns.
use super::*;
use crate::{
    store::Store,
    variation::{check, list},
};

pub(super) const TAG: Tag = Tag(*b"CFF2");

const P: Where = Where::Table(TAG);

#[derive(Clone, Debug)]
pub(crate) struct Two {
    pub(crate) font: Cff,
    store: Store,
    indices: Vec<usize>,
}

impl Two {
    pub(crate) fn read(
        mut at: Cursor<'_>,
        axes: usize,
        glyphs: u16,
        units: u16,
        limits: &FontLimits,
        k: &mut Kept,
        s: &mut Steps,
    ) -> Result<(Self, bool), FontError> {
        let version = at.u16("version")?;
        check(version == 512, P, "version", version)?;
        let header = at.u8("header")?;
        let len = at.u16("top length")?;
        check(header >= 5, P, "header", header)?;
        let top = said(at.part(header.into(), len.into(), "top DICT")?, s)?;
        let global = Index::two(&mut at.at(u64::from(header) + u64::from(len), "globals")?, s)?;
        let store = if let Some(off) = top.store {
            let mut v = at.rest_from(offset(off, "store")?, "variation store")?;
            let size = v.u16("size")?;
            let size = if size == 65535 { v.remaining() as u64 } else { size.into() };
            Store::read(v.part(2, size, "store")?, axes, k, s)?
        } else {
            Store::default()
        };
        let index = |off: Option<i32>, s: &mut Steps| {
            let off = off.ok_or_else(|| at.cut("required DICT offset"))?;
            Index::two(&mut at.at(offset(off, "INDEX")?, "INDEX")?, s)
        };
        let charstrings = index(top.charstrings, s)?;
        check(charstrings.count == u32::from(glyphs), P, "glyph count", charstrings.count)?;
        let fonts = index(top.fonts, s)?;
        check((1..=65536).contains(&fonts.count), P, "Font DICT count", fonts.count)?;
        let select = match top.select {
            Some(off) => Some(select_read(at, offset(off, "FDSelect")?, glyphs, fonts.count, s)?),
            None if fonts.count == 1 => None,
            None => return invalid(P, "missing FDSelect", fonts.count.into()),
        };
        let mut locals = list(fonts.count as usize, k)?;
        let mut indices = list(fonts.count as usize, k)?;
        for i in 0..fonts.count {
            let (a, b) = fonts.item(at.file(), i).ok_or_else(|| at.cut("Font DICT"))?;
            let fd = said(at.part((a - at.start()) as u64, (b - a) as u64, "Font DICT")?, s)?;
            matrix(top.matrix, fd.matrix, units)?;
            let mut local = None;
            let mut vs = 0;
            if let Some((len, off)) = fd.private {
                let base = offset(off, "private")?;
                let dict = read_dict(at.part(base, offset(len, "private size")?, "private")?, s, Some(&store))?;
                if let Some(v) = dict.vs {
                    vs = v as usize;
                    check(store.regions(vs).is_some(), P, "Private DICT vsindex", vs as u64)?;
                }
                if let Some(sub) = dict.subrs {
                    local = Some(Index::two(&mut at.at(base + offset(sub, "subrs")?, "subrs")?, s)?);
                }
            }
            indices.push(vs);
            locals.push(local);
        }
        k.things::<u32>(glyphs.into())?;
        let font = Cff {
            work: Vec::with_capacity(glyphs.into()),
            charstrings,
            global,
            locals: locals.into_boxed_slice(),
            select,
            charset: Charset::IsoAdobe,
            names: Box::default(),
        };
        let mut two = Self { font, store, indices };
        let mut hints = false;
        for g in 0..glyphs {
            let mut budget = Budget::new(limits.glyph_steps, s.left(), s.most(), Where::Glyph(TAG, g), P);
            two.run(at.file(), g, &[], &mut Counting::default(), &mut budget)?;
            s.take(budget.used, P)?;
            two.font.work.push(
                u32::try_from(budget.used)
                    .map_err(|_| FontError::Work { place: Where::Glyph(TAG, g), limit: u32::MAX.into() })?,
            );
            hints |= budget.hints;
        }
        Ok((two, hints))
    }

    fn run(
        &self,
        bytes: &[u8],
        g: u16,
        coords: &[i16],
        pen: &mut impl Pen,
        budget: &mut Budget,
    ) -> Result<(), FontError> {
        let here = Where::Glyph(TAG, g);
        let fd = self.font.font(bytes, g);
        let context = Context { bytes, global: self.font.global, local: self.font.locals[fd], here };
        let (a, b) = self
            .font
            .charstrings
            .item(bytes, g.into())
            .ok_or(FontError::Truncated { place: here, what: "charstring" })?;
        let mut machine = Machine::<_, { dict::CFF2_OPERANDS }>::new(context, pen, budget, Point::default(), false);
        machine.configure(&self.store, coords, self.indices[fd]);
        machine.glyph(Cursor::new(bytes, a as u64, (b - a) as u64, here, "charstring")?)?;
        let hints = machine.hints;
        budget.hints |= hints;
        Ok(())
    }

    pub(crate) fn draw(&self, bytes: &[u8], g: u16, coords: &[i16], pen: &mut impl Pen) -> Result<(), FontError> {
        self.run(
            bytes,
            g,
            coords,
            pen,
            &mut Budget::new(self.font.work[g as usize].into(), u64::MAX, u64::MAX, Where::Glyph(TAG, g), P),
        )
    }
}
