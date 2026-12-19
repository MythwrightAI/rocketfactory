use super::{Axis, glyphs::Drawing, read};
use rocketfactory_font::{FontError, Tag};

#[test]
fn ubuntu() {
    let f = read(include_bytes!("../fonts/Ubuntu[wdth,wght].ttf")).unwrap();
    let g = f.glyph('A').unwrap().unwrap();
    assert_eq!(f.coords(&[(WEIGHT, 500.)]).unwrap().values(), &[0, 5325]);
    assert!(f.coords(&[(WEIGHT, f64::NAN)]).is_err());
    assert!(!f.instances().is_empty());
    let c = f.coords(&[(Tag(*b"wght"), 900.)]).unwrap();
    let mut a = Drawing::default();
    let mut b = Drawing::default();
    f.outline(g, &mut a).unwrap();
    f.outline_at(g, &c, &mut b).unwrap();
    assert_ne!(a.0, b.0);
    let d = f.coords(&[]).unwrap();
    assert_eq!(f.advance_at(g, Axis::Horizontal, &c), Ok(Some(Fixed::units(721))));
    assert_ne!(f.advance_at(g, Axis::Horizontal, &c), f.advance_at(g, Axis::Horizontal, &d));
    println!(
        "{:?} {:?} {:?} {} {} {}",
        f.axes(),
        f.advance_at(g, Axis::Horizontal, &c),
        b.0.first(),
        f.steps(),
        f.kept(),
        f.peak()
    );
    let mut digest = rocketfactory_core::ContentHasher::new();
    let instance = f.coords(&[(WEIGHT, 500.), (Tag(*b"wdth"), 87.5)]).unwrap();
    for id in 0..f.glyph_count() {
        let mut pen = Drawing::default();
        f.outline_at(id, &instance, &mut pen).unwrap();
        digest.str(&pen.text());
        digest.u64(f.advance_at(id, Axis::Horizontal, &instance).unwrap().unwrap().0 as u64);
    }
    assert_eq!(digest.finish().to_string(), "sha256:bd20ef5fa753e78fec8aeb72b353d6b572de93b1c3a0777d6eefba3a27ec0d45");
    let other = read(&super::write::latin()).unwrap();
    assert_eq!(other.outline_at(0, &c, &mut b), Err(FontError::OtherFace));
}

use super::{
    glyphs::{simple, truetype},
    refused,
    write::{Table, font, sfnt, u16s, u32s, without},
};
use rocketfactory_font::{Fixed, FontLimits, Where};

const WEIGHT: Tag = Tag(*b"wght");

fn words(w: &[u16]) -> Vec<u8> {
    let mut b = vec![];
    u16s(&mut b, w);
    b
}

pub(super) fn axes() -> Table {
    let mut b = words(&[1, 0, 16, 2, 1, 20, 1, 8]);
    b.extend(b"wght");
    u32s(&mut b, &[0, 0, 65536]);
    u16s(&mut b, &[0, 256, 257, 0, 1, 0]);
    Table(*b"fvar", b)
}

fn base() -> Vec<Table> {
    let mut t = truetype(
        &[vec![], simple(&[&[(0, 0, true), (1, 3, true), (2, 2, true), (4, 4, true)], &[(1, 1, true), (2, 2, true)]])],
        false,
    );
    t.push(axes());
    t
}

fn tuple(ids: &[u8], x: &[u8], y: &[u8]) -> Table {
    leaf_tuple(2, ids, x, y)
}

fn leaf_tuple(count: u16, ids: &[u8], x: &[u8], y: &[u8]) -> Table {
    let mut data = vec![ids.len() as u8, ids.len() as u8 - 1];
    data.extend(ids);
    for values in [x, y] {
        data.push(values.len() as u8 - 1);
        data.extend(values);
    }
    let mut b = words(&[1, 0, 1, 0, 0, 0, count, 1, 0, 24 + 4 * count]);
    u32s(&mut b, &[0, 0]);
    for _ in 1..count {
        u32s(&mut b, &[10 + data.len() as u32]);
    }
    u16s(&mut b, &[1, 10, data.len() as u16, 0xa000, 16384]);
    b.extend(data);
    Table(*b"gvar", b)
}

#[test]
fn varied_leaf_at_component_depth() {
    use super::glyphs::{Component, Place, Scale, composite};
    use rocketfactory_core::BLOCK;
    use rocketfactory_font::{COMPONENT_DEPTH, Point};

    // One more point than a power of two forces a growth at the leaf.
    let points: Vec<_> = (0..129).map(|x| (x, 0, true)).collect();
    let mut chain = vec![vec![], simple(&[&points])];
    let depth = COMPONENT_DEPTH as usize;
    for id in 1..=depth {
        let swap = Scale::Matrix(0, 0x4000, 0x4000, 0);
        chain.push(composite(&[Component(id as u16, Place::By(1, 0), swap, 0)], &[]));
    }
    let mut tables = truetype(&chain, true);
    tables.extend([axes(), leaf_tuple(chain.len() as u16, &[0], &[2], &[3])]);
    let face = read(&font(&tables)).unwrap();
    let root = face.glyph_count() - 1;
    for (weight, start) in [(0., "M 4 4"), (1., "M 6 7")] {
        let coords = face.coords(&[(WEIGHT, weight)]).unwrap();
        let mut pen = Drawing::default();
        face.outline_at(root, &coords, &mut pen).unwrap();
        assert_eq!(pen.0[0], start);
        let n = pen.0.len() - 1; // all on-curve, plus close
        assert_eq!(n, points.len());
        // Decode, apply shifts, transform and copy at every level, then emit.
        // Count the total and delta initializations and the active tuple passes.
        let slots = n + 4;
        let variation = 2 * slots + if weight == 0. { 0 } else { 2 * slots + 1 + n };
        let visits = variation + 2 * n + depth * (2 * n + 1) + pen.0.len();
        assert!(face.outline_work(root, &coords).unwrap() >= visits as u64);

        // The leaf's point and end buffers coexist with the variation arrays.
        // During ascent only the child and its new parent coexist.
        let buffers = |cap| cap * size_of::<(Point, bool)>() + 4 * size_of::<usize>() + 2 * BLOCK;
        let shifts = slots * (size_of::<Point>() + size_of::<Option<Point>>()) + 2 * BLOCK;
        let peak = buffers(n.next_power_of_two()) + shifts.max(buffers(n));
        assert!(face.outline_scratch(root).unwrap() >= peak);
    }
}

fn varied(table: Table) -> Vec<u8> {
    let mut t = base();
    t.push(table);
    font(&t)
}

pub(crate) fn seed() -> Vec<u8> {
    varied(tuple(&[0, 2, 5], &[1, 5, 6], &[1, 3, 11]))
}

fn at(bytes: &[u8]) -> (String, Fixed) {
    let f = read(bytes).unwrap();
    let c = f.coords(&[(WEIGHT, 1.)]).unwrap();
    let mut pen = Drawing::default();
    f.outline_at(1, &c, &mut pen).unwrap();
    (pen.text(), f.advance_at(1, Axis::Horizontal, &c).unwrap().unwrap())
}

#[test]
fn sparse_points_wrap_and_interpolate_per_axis() {
    let (path, width) = at(&seed());
    assert_eq!(path, "M 1 1 L 4 6 L 7 5 L 9 7 Z M 1 1 L 2 2 Z");
    assert_eq!(width, Fixed::units(606));
    let (path, _) = at(&varied(tuple(&[1], &[2], &[3])));
    assert_eq!(path, "M 2 3 L 3 6 L 4 5 L 6 7 Z M 1 1 L 2 2 Z");
    for (x, want) in [(2, "L 1 4"), (1, "L 2 4")] {
        let mut t = truetype(&[vec![], simple(&[&[(0, 0, true), (1, 1, true), (0, 2, true)]])], false);
        t.extend([axes(), tuple(&[0, 2], &[1, x], &[2, 4])]);
        assert!(at(&font(&t)).0.contains(want));
    }
}

#[test]
fn point_and_count_limits_apply_at_the_default() {
    let t = tuple(&[9], &[1], &[1]);
    read(&varied(t.clone())).unwrap();
    for (offset, value) in [(5, 2), (13, 3), (44, 10)] {
        let mut bad = t.clone();
        bad.1[offset] = value;
        assert!(matches!(refused(&varied(bad)),FontError::Invalid{place:Where::Table(tag),..} if tag==Tag(*b"gvar")));
    }
    let mut a = base();
    a.push(Table(*b"avar", words(&[1, 0, 0, 2])));
    assert!(read(&font(&a)).is_err());
    let mut no_shared = t.clone();
    no_shared.1[38] = 0x20;
    assert!(refused(&varied(no_shared)).to_string().contains("shared tuple index"));
    let mut shared = tuple(&[0, 2, 5], &[1, 5, 6], &[1, 3, 11]);
    // One shared peak before the glyph data and a shared point list.
    shared.1[7] = 1;
    shared.1[11] = 32;
    shared.1[19] = 34;
    shared.1[31] -= 2;
    shared.1[32] = 128;
    shared.1[35] = 8;
    shared.1[37] -= 5;
    shared.1[38] = 0;
    shared.1[32..42].rotate_right(2);
    assert_eq!(at(&varied(shared)), at(&seed()));
    let mut missing = without(base(), b"fvar");
    missing.push(t);
    assert_eq!(refused(&font(&missing)), FontError::Missing { table: Tag(*b"fvar") });
    let limits = FontLimits { glyph_steps: 12, ..FontLimits::DEFAULT };
    assert!(matches!(super::read_with(&seed(), &limits), Err(FontError::Work { .. })));
}

pub(super) fn store(rows: u16) -> Vec<u8> {
    let mut b = words(&[1, 0, 12, 1, 0, 22, 1, 1, 0, 16384, 16384, rows, u16::from(rows != 0), 1, 0]);
    for _ in 0..rows {
        u16s(&mut b, &[23]);
    }
    b
}

fn metrics(vertical: bool, rows: u16, map: Option<u32>) -> Table {
    let size = if vertical { 24 } else { 20 };
    let mut b = words(&[1, 0, 0, size]);
    b.resize(size as usize, 0);
    b.extend(store(rows));
    if let Some(key) = map {
        let off = b.len() as u32;
        b[8..12].copy_from_slice(&off.to_be_bytes());
        b.extend([0, 0x3f, 0, 1]);
        b.extend(key.to_be_bytes());
    }
    Table(if vertical { *b"VVAR" } else { *b"HVAR" }, b)
}

#[test]
fn implicit_and_explicit_indices_and_no_variation() {
    for vertical in [false, true] {
        for map in [None, Some(1), Some(65536)] {
            assert!(read(&varied(metrics(vertical, 1, map))).is_err());
        }
        read(&varied(metrics(vertical, 2, None))).unwrap();
        read(&varied(metrics(vertical, 1, Some(u32::MAX)))).unwrap();
        let mut bad = metrics(vertical, 2, None);
        bad.1[if vertical { 37 } else { 33 }] = 2;
        assert!(read(&varied(bad)).is_err());
    }
    assert_eq!(at(&varied(metrics(false, 2, None))).1, Fixed::units(623));
    assert_eq!(at(&varied(metrics(false, 1, Some(u32::MAX)))).1, Fixed::units(600));
}

#[test]
fn mvar_checks_both_indices() {
    for (outer, inner) in [(0, 0), (65535, 65535), (0, 1), (1, 0)] {
        let mut m = words(&[1, 0, 0, 8, 1, 20]);
        m.extend(b"hasc");
        u16s(&mut m, &[outer, inner]);
        m.extend(store(1));
        let mut bad = m.clone();
        bad[33] = 2;
        assert!(refused(&varied(Table(*b"MVAR", bad))).to_string().contains("axis count"));
        let f = read(&varied(Table(*b"MVAR", m)));
        if outer != inner {
            assert!(f.is_err());
            continue;
        }
        let f = f.unwrap();
        let c = f.coords(&[(WEIGHT, 0.5)]).unwrap();
        assert_eq!(f.metric_delta(Tag(*b"hasc"), &c).unwrap(), Fixed(if outer == 0 { 23 * 32768 } else { 0 }));
    }
}

fn two(code: &[u8], vs: u8) -> Vec<u8> {
    // Header, top DICT, global INDEX, FDArray, Private DICT, store and CharStrings.
    let mut b = vec![2, 0, 5, 0, 7, 199, 17, 155, 12, 36, 167, 24, 0, 0, 0, 0];
    b.extend([0, 0, 0, 1, 1, 1, 4, 141, 165, 18, 139 + vs, 22]);
    b.extend([0, 30]);
    b.extend(store(0));
    assert_eq!(b.len(), 60);
    b.extend([0, 0, 0, 2, 2]);
    u16s(&mut b, &[1, 1, 1 + code.len() as u16]);
    b.extend(code);
    let mut t = without(without(base(), b"glyf"), b"loca");
    t.push(Table(*b"CFF2", b));
    sfnt(u32::from_be_bytes(*b"OTTO"), &t)
}

pub(crate) fn cubic() -> Vec<u8> {
    two(&[139, 15, 149, 159, 140, 16, 139, 21, 140, 139, 5], 0)
}

#[test]
fn cff2_blends_only_geometry() {
    assert_eq!(at(&cubic()).0, "M 30 0 L 31 0 Z");
    for bytes in [two(&[], 1), two(&[140, 15], 0)] {
        assert!(refused(&bytes).to_string().contains("vsindex"));
    }
    // Inactive deltas still count. At the default these lines never move.
    let mut large = vec![139, 139, 21];
    for _ in 0..513 {
        large.extend([139, 28, 127, 255, 140, 16, 6]);
    }
    assert!(refused(&two(&large, 0)).to_string().contains("operand sum"));
    let mut bytes = cubic();
    let start = bytes.windows(5).position(|w| w == [2, 0, 5, 0, 7]).unwrap();
    bytes[start + 43] = 2;
    assert!(refused(&bytes).to_string().contains("axis count"));
    bytes[start + 43] = 1;
    bytes[start + 63] = 3;
    assert!(read(&bytes).is_err());
    // Add a format 4 selector between the global INDEX and FDArray.
    let mut b = vec![2, 0, 5, 0, 10, 217, 17, 173, 12, 36, 185, 24, 158, 12, 37, 0, 0, 0, 0];
    b.extend([4, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    b.extend([0, 0, 0, 1, 1, 1, 4, 141, 183, 18, 139, 22, 0, 30]);
    b.extend(store(0));
    b.extend([0, 0, 0, 2, 1, 1, 1, 1]);
    let wrap = |data| {
        let mut t = without(without(base(), b"glyf"), b"loca");
        t.push(Table(*b"CFF2", data));
        sfnt(u32::from_be_bytes(*b"OTTO"), &t)
    };
    read(&wrap(b.clone())).unwrap();
    b[29] = 1;
    assert!(refused(&wrap(b)).to_string().contains("Font DICT index"));
    for op in [10, 29, 15, 16] {
        let error = refused(&two(&[139, 140, 140, 16, op], 0));
        assert!(error.to_string().contains("blended"), "{error}");
    }
}

#[test]
fn ties_round_away_from_zero() {
    // Six long x steps span 131072 units. At x=1 the change is half a fixed-point bit.
    let mut shape = words(&[1, 0, 0, 0, 0, 6, 0]);
    shape.extend([33; 7]);
    u16s(&mut shape, &[0, 1, 30000, 30000, 30000, 30000, 11071]);
    for (last, want) in [(1, "L 65537/65536 0"), (255, "L 65535/65536 0")] {
        let mut t = truetype(&[vec![], shape.clone()], false);
        t.extend([axes(), tuple(&[0, 6], &[0, last], &[0, 0])]);
        assert!(at(&font(&t)).0.contains(want));
    }
    // A CFF2 delta of one fixed-point bit at half weight.
    for (delta, want) in [(1i32, "M 1/65536 0"), (-1, "M -1/65536 0")] {
        let mut code = vec![139, 255];
        code.extend(delta.to_be_bytes());
        code.extend([140, 16, 139, 21, 140, 139, 5]);
        let f = read(&two(&code, 0)).unwrap();
        let c = f.coords(&[(WEIGHT, 0.5)]).unwrap();
        let mut pen = Drawing::default();
        f.outline_at(1, &c, &mut pen).unwrap();
        assert_eq!(pen.0[0], want);
    }
}

#[test]
fn vertical_metrics_and_face_identity() {
    use super::write::{advances, collection, line_header};
    use rocketfactory_font::{Font, Source};
    let mut t = base();
    let mut v = metrics(true, 2, Some(0));
    v.1.copy_within(8..12, 20);
    t.extend([
        v,
        advances(*b"vmtx", &[1000], 1),
        line_header(*b"vhea", 65536, (900, -100, 0), 1),
        Table(*b"VORG", words(&[1, 0, 800, 0])),
    ]);
    let bytes = collection(&[(65536, t.clone()), (65536, t)]);
    let limits = FontLimits::DEFAULT;
    let src = Source::new(bytes.into(), &limits).unwrap();
    let a = Font::read(&src, 0, &limits).unwrap();
    let b = Font::read(&src, 1, &limits).unwrap();
    let c = a.coords(&[(WEIGHT, 1.)]).unwrap();
    assert_eq!(a.advance_at(1, Axis::Vertical, &c), Ok(Some(Fixed::units(1023))));
    assert_eq!(a.vertical_origin_at(1, &c), Ok(Some(Fixed::units(823))));
    assert_eq!(b.advance_at(1, Axis::Vertical, &c), Err(FontError::OtherFace));
    assert_eq!(b.vertical_origin_at(1, &c), Err(FontError::OtherFace));
    assert_eq!(b.metric_delta(WEIGHT, &c), Err(FontError::OtherFace));
}

#[test]
fn composite_points_are_component_indices() {
    use super::glyphs::{Component, Place, Scale, composite};
    let shape = simple(&[&[(0, 0, true), (1, 1, true), (2, 0, true)]]);
    let parent = composite(&[Component(0, Place::By(3, 4), Scale::None, 0)], &[]);
    let mut t = truetype(&[shape, parent], false);
    t.extend([axes(), tuple(&[0], &[2], &[3])]);
    assert_eq!(at(&font(&t)).0, "M 5 7 L 6 8 L 7 7 Z");
    t.pop();
    t.push(tuple(&[5], &[2], &[3]));
    assert!(refused(&font(&t)).to_string().contains("phantoms"));
}

/// BlueValues in a Private DICT, with one delta per value and region.
fn blue_values(values: u8, regions: u16, extra: bool) -> Vec<u8> {
    use super::glyphs::whole;
    let mut private = vec![139; usize::from(values) * (1 + usize::from(regions)) + usize::from(extra)];
    private.extend([139 + values, 23, 6]); // blend, BlueValues
    let mut data = words(&[1, 0, 12, 1, 0, 16 + 6 * regions, 1, regions]);
    for peak in 1..=regions {
        u16s(&mut data, &[0, peak, 16384]);
    }
    u16s(&mut data, &[0, 0, regions]);
    for id in 0..regions {
        u16s(&mut data, &[id]);
    }
    // FDArray at 16, two empty charstrings at 34, variation store at 42.
    let mut b = vec![2, 0, 5, 0, 7, 173, 17, 155, 12, 36, 181, 24, 0, 0, 0, 0];
    b.extend([0, 0, 0, 1, 1, 1, 12]);
    b.extend(whole(private.len() as i32));
    b.extend(whole(44 + data.len() as i32));
    b.push(18);
    b.extend([0, 0, 0, 2, 1, 1, 1, 1]);
    u16s(&mut b, &[data.len() as u16]);
    b.extend(data);
    b.extend(private);
    let mut t = without(without(base(), b"glyf"), b"loca");
    t.push(Table(*b"CFF2", b));
    sfnt(u32::from_be_bytes(*b"OTTO"), &t)
}

#[test]
fn cff2_private_dict_blends_use_the_full_stack() {
    read(&blue_values(12, 3, false)).expect("49 operands");
    read(&blue_values(8, 63, false)).expect("513 operands");
    assert_eq!(
        refused(&blue_values(8, 63, true)),
        FontError::Invalid {
            place: Where::Table(Tag(*b"CFF2")),
            what: "a DICT's count of operands to one operator",
            value: 514,
        }
    );
}

#[test]
fn cff2_store_has_only_region_indices() {
    let bytes = cubic();
    let start = bytes.windows(5).position(|w| w == [2, 0, 5, 0, 7]).unwrap();
    // Store at 30, ItemVariationData at relative offset 22.
    for (at, what) in [(52, "CFF2 itemCount"), (54, "CFF2 wordDeltaCount")] {
        let mut bad = bytes.clone();
        bad[start + at + 1] = 1;
        assert_eq!(refused(&bad), FontError::Invalid { place: Where::Table(Tag(*b"CFF2")), what, value: 1 });
    }
}

#[test]
fn column_bearing_and_top_phantom() {
    let mut t = truetype(&[vec![], simple(&[&[(0, 0, true), (1, 700, true), (2, 0, true)]])], false);
    t.extend([
        axes(),
        tuple(&[5], &[0], &[20]),
        Table(*b"vmtx", words(&[1000, 0, 80])),
        super::write::line_header(*b"vhea", 65536, (900, -100, 0), 1),
    ]);
    let f = read(&font(&t)).unwrap();
    assert_eq!(f.column_origin(1, &f.coords(&[]).unwrap()), Ok(Some(Fixed::units(780))));
    let c = f.coords(&[(WEIGHT, 1.)]).unwrap();
    assert_eq!(f.column_origin(1, &c), Ok(Some(Fixed::units(800))));
    assert_eq!(f.advance_at(1, Axis::Vertical, &c), Ok(Some(Fixed::units(1020))));
    t.push(metrics(true, 2, Some(0)));
    let f = read(&font(&t)).unwrap();
    assert_eq!(f.advance_at(1, Axis::Vertical, &f.coords(&[(WEIGHT, 1.)]).unwrap()), Ok(Some(Fixed::units(1023))));
}
