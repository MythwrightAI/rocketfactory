//! CFF's DICTs: operands and operators, a step each, 48 operands at most in CFF and 513 in CFF2. A real costs a step more
//! for each of its bytes, however long its run of leading zeros. A real number is written in decimal digits, so it is
//! read as an exact decimal: `FontMatrix` is compared with 1 over the units per em in whole numbers, never through a
//! binary fraction.

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid};
use crate::kept::Steps;

/// The most operands an operator of a DICT or a charstring may be given in CFF.
pub(crate) const MOST_OPERANDS: usize = 48;
/// CFF2 shares its larger limit between DICTs and charstrings.
pub(super) const CFF2_OPERANDS: usize = 513;

/// A number as a DICT writes it: `mantissa` times ten to `exponent`, its digits as written. `exact` is false where it
/// has more digits than are kept, or an exponent past any sound value, and it is then never 1 over the units per em,
/// whatever it would compare as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Decimal {
    pub(crate) negative: bool,
    pub(crate) mantissa: u128,
    pub(crate) exponent: i64,
    pub(crate) exact: bool,
}

impl Decimal {
    pub(crate) const fn whole(value: i32) -> Self {
        Self { negative: value < 0, mantissa: value.unsigned_abs() as u128, exponent: 0, exact: true }
    }

    pub(crate) const fn is_zero(self) -> bool {
        self.mantissa == 0
    }

    /// The product of two, exactly, while it can be kept.
    pub(crate) fn times(self, other: Self) -> Self {
        let mantissa = self.mantissa.checked_mul(other.mantissa);
        Self {
            negative: self.negative != other.negative,
            mantissa: mantissa.unwrap_or(0),
            exponent: self.exponent + other.exponent,
            exact: self.exact && other.exact && mantissa.is_some(),
        }
    }

    /// Whether it is 1 over `units` to one part in 1,000, however many digits it is written with. In whole numbers,
    /// with `E` its digits after the point, that is `|m u − 10^E| ≤ ⌊10^E / 1000⌋`: the left side is whole, so the floor
    /// changes nothing. An inexact number is refused first, and an exponent below −36, which keeps `10^E` in `i128`.
    pub(crate) fn is_one_over(self, units: u16) -> bool {
        if !self.exact || self.negative || self.mantissa == 0 || self.exponent >= 0 || self.exponent < -36 {
            return false;
        }
        let ten = 10i128.pow(self.exponent.unsigned_abs() as u32);
        let Some(scaled) = i128::try_from(self.mantissa).ok().and_then(|m| m.checked_mul(i128::from(units))) else {
            return false;
        };
        (scaled - ten).abs() <= ten / 1000
    }
}

/// One operand of a DICT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operand {
    Whole(i32),
    Real(Decimal),
}

impl Operand {
    pub(crate) const fn decimal(self) -> Decimal {
        match self {
            Self::Whole(value) => Decimal::whole(value),
            Self::Real(decimal) => decimal,
        }
    }
}

/// Walks the DICT `at`, handing each operator, escaped ones as 1,200 and more, to `each` with its operands. Each
/// operator and operand is a step, and a real number a step more for each byte it reads.
pub(crate) fn walk(
    at: Cursor<'_>,
    steps: &mut Steps,
    store: Option<&crate::store::Store>,
    each: impl FnMut(u16, &[Operand]) -> Result<(), FontError>,
) -> Result<(), FontError> {
    match at.place() {
        Where::Table(tag) if tag == super::two::TAG => walk_with::<CFF2_OPERANDS>(at, steps, store, each),
        _ => walk_with::<MOST_OPERANDS>(at, steps, store, each),
    }
}

fn walk_with<const LIMIT: usize>(
    mut at: Cursor<'_>,
    steps: &mut Steps,
    store: Option<&crate::store::Store>,
    mut each: impl FnMut(u16, &[Operand]) -> Result<(), FontError>,
) -> Result<(), FontError> {
    let place = at.place();
    let mut operands = [Operand::Whole(0); LIMIT];
    let mut count = 0;
    let mut vs = 0;
    let mut blended = false;
    let mut had_blend = false;
    while at.remaining() > 0 {
        steps.take(1, place)?;
        let b0 = at.u8("a DICT's operator or operand")?;
        if let Some(store) = store {
            // Private DICT blends can only feed hints. Keep their stack effect, never
            // their values, since no hint can change the unhinted geometry.
            if b0 == 23 {
                let Some(Operand::Whole(n)) = operands[..count].last().copied() else {
                    return invalid(place, "Private DICT blend count", 0);
                };
                let Some(regions) = store.regions(vs) else { return invalid(place, "Private DICT vsindex", vs as u64) };
                if n <= 0 || n as usize > (count - 1) / (regions.len() + 1) {
                    return invalid(place, "Private DICT blend count", n as u64);
                }
                count -= 1 + n as usize * regions.len();
                operands[count - n as usize..count].fill(Operand::Real(Decimal::whole(0)));
                blended = true;
                had_blend = true;
                continue;
            }
            if b0 == 22 {
                if had_blend {
                    return invalid(place, "vsindex after blend", 22);
                }
                if let [Operand::Whole(index)] = &operands[..count] {
                    vs = *index as usize;
                }
            }
            if blended && b0 < 28 {
                if !matches!(b0, 6..=12) {
                    return invalid(place, "a blended Private DICT control operand", b0.into());
                }
                blended = false;
            }
        }
        let operand = match b0 {
            22..=25 if place == Where::Table(super::two::TAG) => {
                each(b0.into(), &operands[..count])?;
                count = 0;
                continue;
            }
            0..=11 | 13..=21 => {
                each(b0.into(), &operands[..count])?;
                count = 0;
                continue;
            }
            12 => {
                let b1 = at.u8("a DICT's escaped operator")?;
                each(1200 + u16::from(b1), &operands[..count])?;
                count = 0;
                continue;
            }
            28 => Operand::Whole(at.i16("a DICT's operand")?.into()),
            29 => Operand::Whole(at.i32("a DICT's operand")?),
            30 => Operand::Real(real(&mut at, place, steps)?),
            32..=246 => Operand::Whole(i32::from(b0) - 139),
            247..=250 => Operand::Whole((i32::from(b0) - 247) * 256 + i32::from(at.u8("a DICT's operand")?) + 108),
            251..=254 => Operand::Whole(-(i32::from(b0) - 251) * 256 - i32::from(at.u8("a DICT's operand")?) - 108),
            _ => return invalid(place, "a DICT's byte, reserved", b0.into()),
        };
        if count == LIMIT {
            return invalid(place, "a DICT's count of operands to one operator", count as u64 + 1);
        }
        operands[count] = operand;
        count += 1;
    }
    if count > 0 {
        return invalid(place, "a DICT's count of operands left with no operator", count as u64);
    }
    Ok(())
}

/// A real number: its nibbles, digits with a point, an exponent and a sign where the format allows them, to 0xF. Each
/// byte is a step, taken before it is read: a run of zeros keeps no digit, so only its bytes bound its work, and a
/// Private DICT many Font DICTs name is walked again for each.
fn real(at: &mut Cursor<'_>, place: Where, steps: &mut Steps) -> Result<Decimal, FontError> {
    let mut decimal = Decimal { negative: false, mantissa: 0, exponent: 0, exact: true };
    let (mut digits, mut point, mut exponent, mut ten, mut minus, mut any) = (0u32, false, false, 0i64, false, false);
    loop {
        steps.take(1, place)?;
        let byte = at.u8("a real number")?;
        for nibble in [byte >> 4, byte & 0xF] {
            match nibble {
                0..=9 if exponent => ten = (ten * 10 + i64::from(nibble)).min(1 << 20),
                0..=9 => {
                    any = true;
                    if decimal.mantissa > 0 || nibble > 0 {
                        if digits < 19 {
                            decimal.mantissa = decimal.mantissa * 10 + u128::from(nibble);
                            digits += 1;
                        } else {
                            decimal.exact = false;
                        }
                    }
                    if point {
                        decimal.exponent -= 1;
                    }
                }
                0xA if !point && !exponent => point = true,
                0xB | 0xC if !exponent && any => {
                    exponent = true;
                    minus = nibble == 0xC;
                }
                0xE if !any && !point && !exponent && !decimal.negative => decimal.negative = true,
                0xF if any => {
                    decimal.exponent += if minus { -ten } else { ten };
                    decimal.exact &= ten < 1 << 20;
                    return Ok(decimal);
                }
                _ => return invalid(place, "a nibble of a real number, where the format allows none", nibble.into()),
            }
        }
    }
}
