//! Outlines written from values, for the tests: TrueType glyphs, simple and made of components, and CFF fonts, named or
//! CID-keyed, their charstrings written as words (`"100 200 rmoveto 50 0 rlineto endchar"`). And a pen that writes down
//! what it is given, so a drawing can be held to what the glyph was made to say.

use rocketfactory_font::{Fixed, Pen, Point};

use super::write::{END, Table, advances, by_delta, cmap, cmap4, head, line_header, maxp, name, post, u16s, utf16};

/// What a pen was given, in whole units where a point is whole and in 16.16 where it is not.
#[derive(Debug, Default)]
pub(crate) struct Drawing(pub(crate) Vec<String>);

fn said(point: Point) -> String {
    let one = |v: Fixed| if v.0 % 65_536 == 0 { format!("{}", v.0 / 65_536) } else { format!("{}/65536", v.0) };
    format!("{} {}", one(point.x), one(point.y))
}

impl Pen for Drawing {
    fn move_to(&mut self, to: Point) {
        self.0.push(format!("M {}", said(to)));
    }

    fn line_to(&mut self, to: Point) {
        self.0.push(format!("L {}", said(to)));
    }

    fn quad_to(&mut self, control: Point, to: Point) {
        self.0.push(format!("Q {} {}", said(control), said(to)));
    }

    fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.0.push(format!("C {} {} {}", said(first), said(second), said(to)));
    }

    fn close(&mut self) {
        self.0.push("Z".to_owned());
    }
}

impl Drawing {
    pub(crate) fn text(&self) -> String {
        self.0.join(" ")
    }
}

/// A simple glyph of `contours`, each point `(x, y, on the curve)`: a coordinate as a byte where it fits and none where
/// it repeats the one before, and a flag repeated where it is the same as the one before.
pub(crate) fn simple(contours: &[&[(i16, i16, bool)]]) -> Vec<u8> {
    let points: Vec<(i16, i16, bool)> = contours.iter().flat_map(|it| it.iter().copied()).collect();
    let (mut flags, mut xs, mut ys) = (Vec::new(), Vec::new(), Vec::new());
    let (mut x, mut y) = (0i16, 0i16);
    let (mut low, mut high) = ((0i16, 0i16), (0i16, 0i16));
    for &(px, py, on) in &points {
        let mut flag = u8::from(on);
        for (delta, out, short, same) in [(px - x, &mut xs, 0x02, 0x10), (py - y, &mut ys, 0x04, 0x20)] {
            if delta == 0 {
                flag |= same;
            } else if delta.unsigned_abs() <= 255 {
                flag |= short | if delta > 0 { same } else { 0 };
                out.push(delta.unsigned_abs() as u8);
            } else {
                out.extend_from_slice(&delta.to_be_bytes());
            }
        }
        flags.push(flag);
        (x, y) = (px, py);
        low = (low.0.min(px), low.1.min(py));
        high = (high.0.max(px), high.1.max(py));
    }
    let mut out = Vec::new();
    u16s(&mut out, &[contours.len() as u16, low.0 as u16, low.1 as u16, high.0 as u16, high.1 as u16]);
    let mut end = 0;
    for contour in contours {
        end += contour.len();
        u16s(&mut out, &[(end - 1) as u16]);
    }
    u16s(&mut out, &[0]);
    let mut i = 0;
    while i < flags.len() {
        let run = flags[i..].iter().take_while(|it| **it == flags[i]).count().min(256);
        if run > 2 {
            out.extend_from_slice(&[flags[i] | 0x08, (run - 1) as u8]);
        } else {
            out.extend(std::iter::repeat_n(flags[i], run));
        }
        i += run;
    }
    out.extend(xs);
    out.extend(ys);
    out
}

/// How a component is placed.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    /// By an offset in units, as bytes where both fit.
    By(i16, i16),
    /// By matching the glyph's point to the component's.
    Matching(u16, u16),
}

/// How a component is scaled, in F2Dot14.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Scale {
    None,
    One(i16),
    Two(i16, i16),
    Matrix(i16, i16, i16, i16),
}

/// One component: its glyph, its place, its scale and any more flags.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Component(pub(crate) u16, pub(crate) Place, pub(crate) Scale, pub(crate) u16);

/// A glyph of `components`, with `instructions` after the last where it has any.
pub(crate) fn composite(components: &[Component], instructions: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    u16s(&mut out, &[0xFFFF, 0, 0, 0, 0]);
    for (i, Component(glyph, place, scale, more)) in components.iter().enumerate() {
        let mut flags = *more;
        if i + 1 < components.len() {
            flags |= 0x20;
        } else if !instructions.is_empty() {
            flags |= 0x100;
        }
        let args: Vec<u8> = match *place {
            Place::By(x, y) if i8::try_from(x).is_ok() && i8::try_from(y).is_ok() => {
                flags |= 0x02;
                vec![x as u8, y as u8]
            }
            Place::By(x, y) => {
                flags |= 0x03;
                [x.to_be_bytes(), y.to_be_bytes()].concat()
            }
            Place::Matching(a, b) if a < 256 && b < 256 => vec![a as u8, b as u8],
            Place::Matching(a, b) => {
                flags |= 0x01;
                [a.to_be_bytes(), b.to_be_bytes()].concat()
            }
        };
        let scales: Vec<i16> = match *scale {
            Scale::None => vec![],
            Scale::One(s) => {
                flags |= 0x08;
                vec![s]
            }
            Scale::Two(x, y) => {
                flags |= 0x40;
                vec![x, y]
            }
            Scale::Matrix(a, b, c, d) => {
                flags |= 0x80;
                vec![a, b, c, d]
            }
        };
        u16s(&mut out, &[flags, *glyph]);
        out.extend(args);
        u16s(&mut out, &scales.iter().map(|s| *s as u16).collect::<Vec<_>>());
    }
    if !instructions.is_empty() {
        u16s(&mut out, &[instructions.len() as u16]);
        out.extend_from_slice(instructions);
    }
    out
}

/// `glyf` and `loca` of `glyphs`, each padded to an even length, its places long or short.
pub(crate) fn glyf(glyphs: &[Vec<u8>], long: bool) -> [Table; 2] {
    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    let place = |at: usize, loca: &mut Vec<u8>| {
        if long {
            loca.extend_from_slice(&(at as u32).to_be_bytes());
        } else {
            u16s(loca, &[(at / 2) as u16]);
        }
    };
    for glyph in glyphs {
        place(glyf.len(), &mut loca);
        glyf.extend_from_slice(glyph);
        glyf.resize(glyf.len().div_ceil(2) * 2, 0);
    }
    place(glyf.len(), &mut loca);
    [Table(*b"glyf", glyf), Table(*b"loca", loca)]
}

/// A TrueType face of `glyphs`, `A` mapped to glyph 1, its places long or short.
pub(crate) fn truetype(glyphs: &[Vec<u8>], long: bool) -> Vec<Table> {
    let count = glyphs.len() as u16;
    let mut head = head(1000);
    head.1[50..52].copy_from_slice(&u16::from(long).to_be_bytes());
    let [glyf, loca] = glyf(glyphs, long);
    vec![
        head,
        maxp(count),
        line_header(*b"hhea", 0x0001_0000, (800, -200, 0), 1),
        advances(*b"hmtx", &[600], count - 1),
        cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x41, 0xFFC0), END]))]),
        glyf,
        loca,
        name(&[(3, 1, 0x409, 1, utf16("Drawn")), (3, 1, 0x409, 2, utf16("Regular"))]),
    ]
}

/// A charstring written as words: numbers (with a point, 16.16) and the operators by name.
pub(crate) fn charstring(words: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for word in words.split_whitespace() {
        if let Ok(value) = word.parse::<i32>() {
            match value {
                -107..=107 => out.push((value + 139) as u8),
                108..=1131 => out.extend_from_slice(&[(((value - 108) >> 8) + 247) as u8, (value - 108) as u8]),
                -1131..=-108 => out.extend_from_slice(&[(((-value - 108) >> 8) + 251) as u8, (-value - 108) as u8]),
                _ => {
                    out.push(28);
                    out.extend_from_slice(&(value as i16).to_be_bytes());
                }
            }
            continue;
        }
        if let Ok(value) = word.parse::<f64>() {
            out.push(255);
            out.extend_from_slice(&((value * 65_536.0).round() as i32).to_be_bytes());
            continue;
        }
        let op: &[u8] = match word {
            "hstem" => &[1],
            "vstem" => &[3],
            "vmoveto" => &[4],
            "rlineto" => &[5],
            "hlineto" => &[6],
            "vlineto" => &[7],
            "rrcurveto" => &[8],
            "callsubr" => &[10],
            "return" => &[11],
            "endchar" => &[14],
            "blend" => &[16],
            "hstemhm" => &[18],
            "hintmask" => &[19],
            "cntrmask" => &[20],
            "rmoveto" => &[21],
            "hmoveto" => &[22],
            "vstemhm" => &[23],
            "rcurveline" => &[24],
            "rlinecurve" => &[25],
            "vvcurveto" => &[26],
            "hhcurveto" => &[27],
            "callgsubr" => &[29],
            "vhcurveto" => &[30],
            "hvcurveto" => &[31],
            "dotsection" => &[12, 0],
            "add" => &[12, 10],
            "hflex" => &[12, 34],
            "flex" => &[12, 35],
            "hflex1" => &[12, 36],
            "flex1" => &[12, 37],
            mask if mask.starts_with("0x") => {
                out.extend(
                    mask.as_bytes()[2..]
                        .chunks(2)
                        .map(|it| u8::from_str_radix(std::str::from_utf8(it).expect("ascii"), 16).expect("hex")),
                );
                continue;
            }
            other => panic!("no operator {other}"),
        };
        out.extend_from_slice(op);
    }
    out
}

/// An INDEX of `items`, its offsets in as few bytes as hold them.
pub(crate) fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    u16s(&mut out, &[items.len() as u16]);
    if items.is_empty() {
        return out;
    }
    let last = 1 + items.iter().map(Vec::len).sum::<usize>();
    let size = (1..=4).find(|size| last < 1 << (8 * size)).expect("fits");
    out.push(size as u8);
    let mut at = 1;
    for offset in std::iter::once(0).chain(items.iter().map(Vec::len)) {
        at += offset;
        out.extend_from_slice(&(at as u32).to_be_bytes()[4 - size..]);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

/// A DICT operand: a whole number in five bytes, so a DICT's length never depends on the places it gives.
pub(crate) fn whole(value: i32) -> Vec<u8> {
    let mut out = vec![29];
    out.extend_from_slice(&value.to_be_bytes());
    out
}

/// A DICT operand written as a real number, from its decimal digits.
pub(crate) fn real(digits: &str) -> Vec<u8> {
    let mut nibbles: Vec<u8> = Vec::new();
    let mut chars = digits.chars().peekable();
    while let Some(c) = chars.next() {
        nibbles.push(match c {
            '0'..='9' => c as u8 - b'0',
            '.' => 0xA,
            'E' if chars.peek() == Some(&'-') => {
                chars.next();
                0xC
            }
            'E' => 0xB,
            '-' => 0xE,
            _ => panic!("no nibble for {c}"),
        });
    }
    nibbles.push(0xF);
    if nibbles.len() % 2 == 1 {
        nibbles.push(0xF);
    }
    let mut out = vec![30];
    out.extend(nibbles.chunks(2).map(|it| (it[0] << 4) | it[1]));
    out
}

/// A matrix as six reals.
pub(crate) fn matrix(values: [&str; 6]) -> Vec<u8> {
    let mut out: Vec<u8> = values.iter().flat_map(|it| real(it)).collect();
    out.extend_from_slice(&[12, 7]);
    out
}

/// How a CFF font's glyphs are named.
#[derive(Clone, Debug)]
pub(crate) enum Names {
    /// A charset at a predefined place.
    Predefined(i32),
    /// Format 0, a string id for each glyph but the first.
    Each(Vec<u16>),
    /// Format 1, ranges of a first string id and how many more.
    Ranges(Vec<(u16, u8)>),
    /// Format 2, likewise with a count of two bytes.
    Wide(Vec<(u16, u16)>),
}

/// A CID font's FDSelect.
#[derive(Clone, Debug)]
pub(crate) enum Select {
    /// Format 0, a Font DICT for each glyph.
    Each(Vec<u8>),
    /// Format 3, ranges of a first glyph and its Font DICT, then the sentinel.
    Ranges(Vec<(u16, u8)>, u16),
}

/// A Font DICT: its matrix, where it writes one, and its subroutines.
pub(crate) type FontDict = (Option<[&'static str; 6]>, Vec<Vec<u8>>);

/// A CID font's parts: its Font DICTs' matrices and subroutines, and which glyph takes which.
#[derive(Clone, Debug)]
pub(crate) struct Cid {
    pub(crate) select: Select,
    pub(crate) fonts: Vec<FontDict>,
}

/// A CFF font from values.
#[derive(Clone, Debug)]
pub(crate) struct Cff {
    pub(crate) glyphs: Vec<Vec<u8>>,
    pub(crate) global: Vec<Vec<u8>>,
    pub(crate) local: Vec<Vec<u8>>,
    pub(crate) names: Names,
    pub(crate) strings: u16,
    pub(crate) matrix: Option<[&'static str; 6]>,
    pub(crate) cid: Option<Cid>,
    /// More of the top DICT, as written.
    pub(crate) top: Vec<u8>,
    /// More of each Private DICT, as written, before what it gives of its subroutines.
    pub(crate) private: Vec<u8>,
    /// Whether every Font DICT of a CID font names the first's Private DICT, rather than one of its own.
    pub(crate) shared: bool,
}

impl Cff {
    /// A name-keyed font of `glyphs`, named by format 0 from string id 1 up.
    pub(crate) fn named(glyphs: Vec<Vec<u8>>) -> Self {
        let names = Names::Each((1..glyphs.len() as u16).collect());
        let (top, private) = (vec![], vec![]);
        Self {
            glyphs,
            global: vec![],
            local: vec![],
            names,
            strings: 0,
            matrix: None,
            cid: None,
            top,
            private,
            shared: false,
        }
    }
}

/// A Private DICT, `more` first, whose subroutines come right after it, where it has any.
fn private(more: &[u8], subrs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = more.to_vec();
    out.extend(whole(0));
    out.push(20);
    if !subrs.is_empty() {
        out.extend(whole((more.len() + 6 + 5 + 1) as i32));
        out.push(19);
    }
    out
}

/// The `CFF ` table of `font`.
pub(crate) fn cff(font: &Cff) -> Vec<u8> {
    let names = index(&[b"Font".to_vec()]);
    let strings = index(&(0..font.strings).map(|i| format!("s{i}").into_bytes()).collect::<Vec<_>>());
    let global = index(&font.global);
    let charset: Vec<u8> = match &font.names {
        Names::Predefined(_) => vec![],
        Names::Each(ids) => [vec![0], ids.iter().flat_map(|it| it.to_be_bytes()).collect()].concat(),
        Names::Ranges(ranges) => [
            vec![1],
            ranges.iter().flat_map(|(first, more)| [first.to_be_bytes().to_vec(), vec![*more]].concat()).collect(),
        ]
        .concat(),
        Names::Wide(ranges) => [
            vec![2],
            ranges.iter().flat_map(|(first, more)| [first.to_be_bytes(), more.to_be_bytes()].concat()).collect(),
        ]
        .concat(),
    };
    let select: Vec<u8> = match font.cid.as_ref().map(|cid| &cid.select) {
        None => vec![],
        Some(Select::Each(fonts)) => [vec![0], fonts.clone()].concat(),
        Some(Select::Ranges(ranges, sentinel)) => {
            let mut out = vec![3];
            u16s(&mut out, &[ranges.len() as u16]);
            for (first, fd) in ranges {
                u16s(&mut out, &[*first]);
                out.push(*fd);
            }
            u16s(&mut out, &[*sentinel]);
            out
        }
    };
    let charstrings = index(&font.glyphs);
    // Every place is written in five bytes, so the top DICT's length is known before the places are.
    let top = |places: [i32; 5]| -> Vec<u8> {
        let mut out = Vec::new();
        if font.cid.is_some() {
            out.extend([whole(1), whole(2), whole(0)].concat());
            out.extend_from_slice(&[12, 30]);
        }
        if let Some(values) = font.matrix {
            out.extend(matrix(values));
        }
        out.extend_from_slice(&font.top);
        if let Names::Predefined(at) = font.names {
            out.extend(whole(at));
        } else {
            out.extend(whole(places[0]));
        }
        out.push(15);
        out.extend(whole(places[1]));
        out.push(17);
        match &font.cid {
            Some(_) => {
                out.extend(whole(places[2]));
                out.extend_from_slice(&[12, 36]);
                out.extend(whole(places[3]));
                out.extend_from_slice(&[12, 37]);
            }
            None => {
                out.extend([whole(private(&font.private, &font.local).len() as i32), whole(places[4])].concat());
                out.push(18);
            }
        }
        out
    };
    let head = 4 + names.len() + index(&[top([0; 5])]).len() + strings.len() + global.len();
    let charset_at = head;
    let select_at = charset_at + charset.len();
    let charstrings_at = select_at + select.len();
    let fonts_at = charstrings_at + charstrings.len();
    // A CID font's Font DICTs, each its matrix and a Private DICT, which follow them with their subroutines.
    let fonts = font.cid.as_ref().map_or(vec![], |cid| cid.fonts.clone());
    let dict_of = |matrix_of: Option<[&str; 6]>, size: usize, at: usize| {
        let mut out = matrix_of.map_or(vec![], matrix);
        out.extend([whole(size as i32), whole(at as i32)].concat());
        out.push(18);
        out
    };
    let fonts_len = index(&fonts.iter().map(|(m, _)| dict_of(*m, 0, 0)).collect::<Vec<_>>()).len();
    let mut tail = Vec::new();
    let mut dicts = Vec::new();
    let privates_at = fonts_at + if font.cid.is_some() { fonts_len } else { 0 };
    let parts: Vec<FontDict> = if font.cid.is_some() { fonts } else { vec![(None, font.local.clone())] };
    let mut first = None;
    for (matrix_of, subrs) in &parts {
        if let (true, Some((size, at))) = (font.shared, first) {
            dicts.push(dict_of(*matrix_of, size, at));
            continue;
        }
        let at = privates_at + tail.len();
        let dict = private(&font.private, subrs);
        dicts.push(dict_of(*matrix_of, dict.len(), at));
        first = Some((dict.len(), at));
        tail.extend(dict);
        tail.extend(index(subrs));
    }
    let mut out = vec![1, 0, 4, 4];
    out.extend(names);
    out.extend(index(&[top([
        charset_at as i32,
        charstrings_at as i32,
        fonts_at as i32,
        select_at as i32,
        privates_at as i32,
    ])]));
    out.extend(strings);
    out.extend(global);
    out.extend(charset);
    out.extend(select);
    out.extend(charstrings);
    if font.cid.is_some() {
        out.extend(index(&dicts));
    }
    out.extend(tail);
    out
}

/// The version of a face whose outlines are CFF's.
pub(crate) const OTTO: u32 = u32::from_be_bytes(*b"OTTO");

/// A CFF face of `font`, `A` mapped to glyph 1, with `units` per em.
pub(crate) fn opentype(font: &Cff, units: u16) -> Vec<u8> {
    counted(font, units, font.glyphs.len() as u16)
}

/// The same, `maxp` giving `count` glyphs.
pub(crate) fn counted(font: &Cff, units: u16, count: u16) -> Vec<u8> {
    let mut maxp = maxp(count);
    maxp.1 = [0x0000_5000u32.to_be_bytes().to_vec(), count.to_be_bytes().to_vec()].concat();
    super::write::sfnt(
        OTTO,
        &[
            head(units),
            maxp,
            line_header(*b"hhea", 0x0001_0000, (800, -200, 0), 1),
            advances(*b"hmtx", &[600], count - 1),
            cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x41, 0xFFC0), END]))]),
            Table(*b"CFF ", cff(font)),
            name(&[(3, 1, 0x409, 1, utf16("Drawn")), (3, 1, 0x409, 2, utf16("Regular"))]),
            post(0x0003_0000, 0, (-100, 50), count),
        ],
    )
}

/// The seed `composite.ttf`: simple glyphs with points off the curve, and components placed by offset, scale, both
/// scales, a matrix with its offset scaled, matching points, nested, and rounded to the grid with instructions, its
/// places short.
pub(crate) fn composite_seed() -> Vec<u8> {
    let square: &[(i16, i16, bool)] = &[(0, 0, true), (100, 0, true), (100, 100, true), (0, 100, true)];
    let curved: &[(i16, i16, bool)] = &[(0, 0, false), (300, 0, true), (300, 300, false), (0, 300, false)];
    let glyphs = vec![
        vec![],
        simple(&[square, curved]),
        composite(&[Component(1, Place::By(10, 20), Scale::None, 0)], &[]),
        composite(&[Component(1, Place::By(300, -40), Scale::One(0x2000), 0)], &[]),
        composite(&[Component(1, Place::By(0, 0), Scale::Two(0x4000, 0x3000), 0)], &[]),
        composite(&[Component(1, Place::By(10, 10), Scale::Matrix(0x4000, 0x1000, 0, 0x4000), 0x0800)], &[]),
        composite(
            &[Component(1, Place::By(0, 0), Scale::None, 0), Component(1, Place::Matching(2, 0), Scale::None, 0)],
            &[],
        ),
        composite(
            &[Component(6, Place::By(1000, 0), Scale::None, 0x4), Component(2, Place::By(0, 0), Scale::None, 0)],
            &[0xB0, 0x01],
        ),
    ];
    super::write::font(&truetype(&glyphs, false))
}

/// The seed `cff.otf`: a name-keyed CFF font drawing with every operator, local and global subroutines, a `seac`, its
/// glyphs named by ranges, and its matrix written.
pub(crate) fn cff_seed() -> Vec<u8> {
    let mut font = Cff::named(
        [
            "endchar",
            "0 0 rmoveto 100 0 rlineto 0 100 rlineto endchar",
            "0 0 rmoveto 10 10 rlineto endchar",
            "300 400 65 194 endchar",
            "0 0 rmoveto -107 callsubr -107 callgsubr endchar",
            super::cff::EVERY,
        ]
        .iter()
        .map(|it| charstring(it))
        .collect(),
    );
    font.names = Names::Ranges(vec![(34, 0), (125, 0), (1, 2)]);
    font.local = vec![charstring("50 0 rlineto return")];
    font.global = vec![charstring("0 50 rlineto -107 callsubr return")];
    font.matrix = Some(["0.001", "0", "0", "0.001", "0", "0"]);
    opentype(&font, 1000)
}

/// The seed `cid.otf`: a CID font of two Font DICTs, one with its matrix, each with its own subroutines, chosen by
/// FDSelect format 3.
pub(crate) fn cid_seed() -> Vec<u8> {
    let mut font = Cff::named(
        ["endchar", "0 0 rmoveto -107 callsubr endchar", "0 0 rmoveto -107 callsubr 5 5 rlineto endchar"]
            .iter()
            .map(|it| charstring(it))
            .collect(),
    );
    font.names = Names::Wide(vec![(1, 1)]);
    font.cid = Some(Cid {
        select: Select::Ranges(vec![(0, 0), (2, 1)], 3),
        fonts: vec![
            (Some(["0.001", "0", "0", "0.001", "0", "0"]), vec![charstring("10 0 rlineto return")]),
            (None, vec![charstring("0 10 rlineto return")]),
        ],
    });
    opentype(&font, 1000)
}
