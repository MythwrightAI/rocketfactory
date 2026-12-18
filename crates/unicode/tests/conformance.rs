//! Compare every packed case with the public API.
use rocketfactory_unicode::*;
struct Stream(&'static [u8]);
impl Stream {
    fn byte(&mut self) -> u8 {
        let b = self.0[0];
        self.0 = &self.0[1..];
        b
    }
    fn num(&mut self) -> usize {
        let mut v = 0;
        for k in (0..32).step_by(7) {
            let x = self.byte();
            v |= ((x & 127) as usize) << k;
            if x < 128 {
                return v;
            }
        }
        panic!()
    }
    fn text(&mut self) -> String {
        (0..self.num()).map(|_| char::from_u32(self.num() as u32).unwrap()).collect()
    }
    fn order(&mut self) -> Vec<usize> {
        (0..self.num()).map(|_| self.num()).collect()
    }
    fn levels(&mut self, n: usize) -> Vec<Option<u8>> {
        (0..n)
            .map(|_| {
                let b = self.byte();
                (b != 255).then_some(b)
            })
            .collect()
    }
}
fn check(s: &str, d: Direction, base: Option<u8>, levels: &[Option<u8>], order: &[usize], no: usize) {
    let a = analyze(s, d, &Limits::default()).unwrap();
    if let Some(b) = base {
        assert_eq!(a.paragraphs().next().unwrap().1, b, "{no}")
    }
    let l = a.line(0..s.len(), &Limits::default()).unwrap();
    assert_eq!(l.levels, levels, "{no} {s:?} {d:?}");
    assert!(l.order.iter().copied().eq(order.iter().map(|&i| a.scalars()[i].start)), "order {no}");
    let mut expanded = vec![];
    let mut covered = vec![false; s.len()];
    for r in l.runs {
        let mut v = vec![];
        for j in r.bytes.clone() {
            assert!(!covered[j as usize]);
            covered[j as usize] = true
        }
        for (i, x) in a.scalars().iter().enumerate() {
            if r.bytes.contains(&x.start) && levels[i].is_some() {
                v.push(x.start)
            }
        }
        if r.level % 2 == 1 {
            v.reverse()
        }
        expanded.extend(v);
    }
    assert!(covered.iter().all(|b| *b));
    assert_eq!(expanded, l.order, "{no}");
}
#[test]
fn characters() {
    let mut p = Stream(include_bytes!("../data/BidiCharacterTest"));
    let (mut no, mut count) = (0, 0);
    while !p.0.is_empty() {
        no += p.num();
        count += 1;
        let s = p.text();
        let d = [Direction::Ltr, Direction::Rtl, Direction::Auto][p.byte() as usize];
        check(&s, d, Some(p.byte()), &p.levels(s.chars().count()), &p.order(), no);
    }
    assert_eq!(count, 91707);
}
#[test]
fn classes() {
    let chars =
        "aאا1+%١,\u{300}\u{ad}\u{2029}\t !\u{202a}\u{202d}\u{202b}\u{202e}\u{202c}\u{2066}\u{2067}\u{2068}\u{2069}"
            .chars()
            .collect::<Vec<_>>();
    assert!(
        chars
            .iter()
            .map(|c| properties(*c).bidi())
            .eq("L R AL EN ES ET AN CS NSM BN B S WS ON LRE LRO RLE RLO PDF LRI RLI FSI PDI".split_whitespace())
    );
    let mut p = Stream(include_bytes!("../data/BidiTest"));
    let (mut no, mut count, mut runs) = (0, 0, 0);
    let (mut levels, mut order) = (vec![], vec![]);
    while !p.0.is_empty() {
        match p.byte() {
            8 => {
                let n = p.num();
                levels = p.levels(n)
            }
            9 => order = p.order(),
            bits => {
                no += p.num();
                count += 1;
                let s = (0..p.num()).map(|_| chars[p.byte() as usize]).collect::<String>();
                for (k, d) in [Direction::Auto, Direction::Ltr, Direction::Rtl].into_iter().enumerate() {
                    if bits & (1 << k) != 0 {
                        runs += 1;
                        check(&s, d, None, &levels, &order, no);
                    }
                }
            }
        }
    }
    assert_eq!((count, runs), (490846, 770241));
}
fn boundaries(b: &'static [u8], g: bool, expected: usize) {
    let mut p = Stream(b);
    let (mut no, mut count, mut bad) = (0, 0, 0);
    while !p.0.is_empty() {
        no += p.num();
        count += 1;
        let s = p.text();
        let a = analyze(&s, Direction::Auto, &Limits::default()).unwrap();
        let mut bits = 0;
        for (i, j) in s.char_indices().map(|x| x.0).chain([s.len()]).enumerate() {
            if i % 8 == 0 {
                bits = p.byte()
            }
            let actual = if g { j == 0 || a.graphemes().any(|r| r.end == j) } else { a.breaks().any(|x| x.0 == j) };
            if actual != (bits & 1 != 0) {
                bad += 1;
                if bad < 24 {
                    eprintln!("{no} {i} {actual} {s:?}")
                }
            }
            bits >>= 1;
        }
    }
    assert_eq!((count, bad), (expected, 0))
}
#[test]
fn graphemes() {
    boundaries(include_bytes!("../data/GraphemeBreakTest"), true, 766)
}
#[test]
fn lines() {
    boundaries(include_bytes!("../data/LineBreakTest"), false, 19338)
}

fn expand(c: char, v: &mut Vec<char>) {
    if let Some(parts) = decompose(c) {
        for x in parts {
            expand(x, v)
        }
    } else {
        let cc = properties(c).combining();
        let mut i = v.len();
        while cc != 0 && i > 0 && properties(v[i - 1]).combining() > cc {
            i -= 1
        }
        v.insert(i, c)
    }
}
fn normalize(s: &str) -> (String, String) {
    let mut d = vec![];
    for c in s.chars() {
        expand(c, &mut d)
    }
    let mut v = vec![];
    let mut starter = None;
    let mut prev = 0;
    for &c in &d {
        let cc = properties(c).combining();
        if let Some(i) = starter
            && (prev == 0 || prev < cc)
            && let Some(pair) = compose(v[i], c)
        {
            v[i] = pair;
            continue;
        }
        if cc == 0 {
            starter = Some(v.len())
        }
        prev = cc;
        v.push(c)
    }
    (v.into_iter().collect(), d.into_iter().collect())
}
#[test]
fn normalization() {
    let mut p = Stream(include_bytes!("../data/NormalizationTest"));
    let (mut no, mut count, mut part) = (0, 0, 0);
    let mut listed = vec![false; 0x110000];
    while !p.0.is_empty() {
        if p.0[0] >= 128 {
            part = p.byte() - 128;
            continue;
        }
        no += p.num();
        count += 1;
        let columns: [String; 5] = std::array::from_fn(|_| p.text());
        if part == 1 {
            listed[columns[0].chars().next().unwrap() as usize] = true
        }
        for (i, c) in columns.iter().enumerate() {
            let (nfc, nfd) = normalize(c);
            let j = if i < 3 { 1 } else { 3 };
            assert_eq!(nfc, columns[j], "NFC line {no}");
            assert_eq!(nfd, columns[j + 1], "NFD line {no}");
        }
    }
    assert_eq!(count, 20034);
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        if !listed[c as usize] {
            assert!(decompose(c).is_none(), "{c:?}")
        }
    }
}
#[test]
fn hashes() {
    use rocketfactory_core::ContentHash;
    let sums = include_str!("../data/SHA256SUMS");
    assert_eq!(
        ContentHash::of(sums.as_bytes()).to_string(),
        "sha256:a33445b832b70cd70eb89542bb6089315aec5dcef0f8797bdf3bbe66d265b9f1"
    );
    macro_rules! check_files {($($name:literal),*)=>{[$((ContentHash::of(include_bytes!(concat!("../data/",$name))),$name)),*]}}
    let files = check_files!(
        "index",
        "pages",
        "records",
        "labels",
        "scripts",
        "pairs",
        "parts",
        "brackets",
        "mirrors",
        "GraphemeBreakTest",
        "LineBreakTest",
        "BidiTest",
        "BidiCharacterTest",
        "NormalizationTest",
        "sources"
    );
    assert_eq!(files.len(), sums.lines().count());
    for ((hash, name), row) in files.into_iter().zip(sums.lines()) {
        assert_eq!(format!("{hash}  {name}"), format!("sha256:{row}"));
    }
    let sources = include_str!("../data/sources");
    assert_eq!(sources.lines().count(), 22);
    for row in sources.lines() {
        let (hash, path) = row.split_once("  ").unwrap();
        assert!(
            include_str!("../../../docs/decisions/0030-fonts-are-read-and-shaped-by-our-own-code.md")
                .lines()
                .any(|l| l.contains(path) && l.contains(hash))
        )
    }
}
