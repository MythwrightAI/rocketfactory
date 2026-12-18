//! Emit only boxes admitted under their parent. Sizes are patched in the
//! bounded metadata buffer. Sample entries and their children are opaque.
use super::*;

pub(super) const FTYP: u64 = 24;
const IDENTITY: [i32; 9] = [65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30];
type Tag = [u8; 4];

pub(super) fn file_type(to: &mut impl Write) -> Result<()> {
    let mut h = [0; 16];
    for name in [*b"ftyp", *b"mdat"] {
        check(Parent::Top, name, None)?;
    }
    Header::write(*b"ftyp", FTYP, &mut h).map_err(|_| Invalid("invalid file type size"))?;
    to.write_all(&h[..8])?;
    to.write_all(b"isom\0\0\x02\0isomiso6")?;
    Ok(())
}

fn check(parent: Parent, name: Tag, flags: Option<u32>) -> Result<()> {
    let r = row(parent, name).ok_or(Invalid("a box is absent from the shared table"))?;
    require(
        !matches!(r.fate, Fate::Refused(_)) && flags.is_none_or(|v| r.versions.contains(&((v >> 24) as u8))),
        "a box or version is unsupported",
    )
}

struct Boxes<'a> {
    data: Vec<u8>,
    parent: Parent,
    count: u64,
    account: &'a mut Account,
    budget: &'a mut Budget,
}

impl Boxes<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        let end = add(self.data.len() as u64, bytes.len() as u64)?;
        require(
            end <= u64::from(u32::MAX) && end <= self.account.limits.moov.saturating_add(8),
            "moov exceeds its byte limit",
        )?;
        self.account.grow(self.budget, &mut self.data, bytes.len())?;
        self.data.extend_from_slice(bytes);
        Ok(())
    }
    fn word(&mut self, n: u32) -> Result<()> {
        self.put(&n.to_be_bytes())
    }
    fn wide(&mut self, n: u64) -> Result<()> {
        self.put(&n.to_be_bytes())
    }
    fn matrix(&mut self, values: [i32; 9]) -> Result<()> {
        for v in values {
            self.put(&v.to_be_bytes())?;
        }
        Ok(())
    }
    fn emit(&mut self, name: &Tag, flags: Option<u32>, body: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let parent = self.parent;
        if parent != Parent::Entry && parent != Parent::In(*b"stsd") {
            check(parent, *name, flags)?;
        }
        if parent != Parent::Top {
            self.count += 1;
            require(self.count <= self.account.limits.boxes, "too many boxes in moov")?;
        }
        self.parent = if parent == Parent::In(*b"stsd") { Parent::Entry } else { Parent::In(*name) };
        let at = self.data.len();
        self.put(&[0; 8])?;
        if let Some(f) = flags {
            self.word(f)?;
        }
        body(self)?;
        self.parent = parent;
        let mut h = [0; 16];
        Header::write(*name, (self.data.len() - at) as u64, &mut h).map_err(|_| Invalid("invalid box size"))?;
        self.data[at..at + 8].copy_from_slice(&h[..8]);
        Ok(())
    }
    fn entry(&mut self, d: &Description) -> Result<()> {
        self.emit(&d.code, None, |w| {
            w.wide(1)?;
            match d.shape {
                Shape::Video { width, height } => {
                    w.put(&[0; 16])?;
                    w.put(&width.to_be_bytes())?;
                    w.put(&height.to_be_bytes())?;
                    w.word(72 << 16)?;
                    w.word(72 << 16)?;
                    w.word(0)?;
                    w.put(&[0, 1])?;
                    w.put(&[0; 32])?;
                    w.word(0x0018_ffff)?;
                }
                Shape::Audio { channels, bits, rate } => {
                    w.wide(0)?;
                    w.put(&channels.to_be_bytes())?;
                    w.put(&bits.to_be_bytes())?;
                    w.word(0)?;
                    w.word(rate)?;
                }
                Shape::Other(_) => return Err(Invalid("unsupported sample entry")),
            }
            for c in &d.boxes {
                w.emit(&c.name, None, |w| w.put(&c.bytes))?;
            }
            Ok(())
        })
    }
    fn track(&mut self, track: &mut Track<'_>) -> Result<()> {
        let t = track.spec;
        let table = &track.table;
        let video = t.kind == Kind::Video;
        self.emit(b"tkhd", Some(0x0100_0003), |w| {
            w.put(&[0; 16])?;
            w.word(t.id)?;
            w.word(0)?;
            w.wide(t.place + table.shown)?;
            w.put(&[0; 12])?;
            w.word(if video { 0 } else { 1 << 24 })?;
            w.matrix(t.matrix)?;
            let (x, y) = match track.descriptions[0].shape {
                Shape::Video { width, height } => (width, height),
                _ => (0, 0),
            };
            w.word(u32::from(x) << 16)?;
            w.word(u32::from(y) << 16)
        })?;
        let edits = table.edit_count(t);
        if edits != 0 {
            self.emit(b"edts", None, |w| {
                w.emit(b"elst", Some(1 << 24), |w| {
                    w.word(edits as u32)?;
                    if t.place > 0 {
                        w.wide(t.place)?;
                        w.wide(u64::MAX)?;
                        w.word(65536)?;
                    }
                    w.wide(table.shown)?;
                    w.wide(table.delay + u64::from(t.skip))?;
                    w.word(65536)
                })
            })?;
        }
        self.emit(b"mdia", None, |w| {
            w.emit(b"mdhd", Some(1 << 24), |w| {
                w.put(&[0; 16])?;
                w.word(t.timescale)?;
                w.wide(track.table.duration)?;
                let lang = t.language.iter().fold(0, |n, &c| n << 5 | u32::from(c - 96));
                w.word(lang << 16)
            })?;
            w.emit(b"hdlr", Some(0), |w| {
                w.word(0)?;
                w.put(&t.handler)?;
                w.put(&[0; 12])?;
                w.put(t.handler_name.as_bytes())?;
                w.put(&[0])
            })?;
            w.emit(b"minf", None, |w| {
                if video {
                    w.emit(b"vmhd", Some(1), |w| w.wide(0))?;
                } else {
                    w.emit(b"smhd", Some(0), |w| w.word(0))?;
                }
                w.emit(b"dinf", None, |w| {
                    w.emit(b"dref", Some(0), |w| {
                        w.word(1)?;
                        w.emit(b"url ", Some(1), |_| Ok(()))
                    })
                })?;
                w.emit(b"stbl", None, |w| w.tables(track))
            })
        })
    }
    fn runs(&mut self, name: &Tag, samples: &[Sample], value: impl Fn(&Sample) -> u32) -> Result<()> {
        self.emit(name, Some(0), |w| {
            let at = w.data.len();
            w.word(0)?;
            let mut count = 0u32;
            for run in samples.chunk_by(|a, b| value(a) == value(b)) {
                count += 1;
                w.word(run.len() as u32)?;
                w.word(value(&run[0]))?;
            }
            w.data[at..at + 4].copy_from_slice(&count.to_be_bytes());
            Ok(())
        })
    }
    fn tables(&mut self, t: &mut Track<'_>) -> Result<()> {
        let table = &t.table;
        let s = &table.samples;
        self.emit(b"stsd", Some(0), |w| {
            w.word(t.descriptions.len() as u32)?;
            for d in t.descriptions {
                w.entry(d)?;
            }
            Ok(())
        })?;
        self.runs(b"stts", s, |x| x.delta)?;
        if table.delay != 0 {
            self.emit(b"ctts", Some(0), |w| {
                w.word(table.shifts.len() as u32)?;
                for &(len, frames) in &table.shifts {
                    w.word(len)?;
                    let shift = i64::from(frames) * i64::from(s[0].delta);
                    w.word((shift + table.delay as i64) as u32)?;
                }
                Ok(())
            })?;
        }
        let keys = s.iter().filter(|x| x.sync).count();
        if keys != s.len() {
            self.emit(b"stss", Some(0), |w| {
                w.word(keys as u32)?;
                for (i, x) in s.iter().enumerate() {
                    if x.sync {
                        w.word(i as u32 + 1)?;
                    }
                }
                Ok(())
            })?;
        }
        self.emit(b"stsc", Some(0), |w| {
            let at = w.data.len();
            w.word(0)?;
            let mut count = 0u32;
            let mut last = None;
            for (i, c) in table.chunks.iter().enumerate() {
                let pair = ((c.end - c.first) as u32, s[c.first].desc);
                if last != Some(pair) {
                    last = Some(pair);
                    count += 1;
                    w.word(i as u32 + 1)?;
                    w.word(pair.0)?;
                    w.word(pair.1)?;
                }
            }
            w.data[at..at + 4].copy_from_slice(&count.to_be_bytes());
            Ok(())
        })?;
        self.emit(b"stsz", Some(0), |w| {
            w.word(0)?;
            w.word(s.len() as u32)?;
            for x in s {
                w.word(x.size)?;
            }
            Ok(())
        })?;
        self.emit(b"co64", Some(0), |w| {
            w.word(table.chunks.len() as u32)?;
            t.offsets = w.data.len();
            for c in &table.chunks {
                w.wide(c.offset)?;
            }
            Ok(())
        })
    }
}

pub(super) fn moov(
    m: &MovieSpec,
    tracks: &mut [Track<'_>],
    account: &mut Account,
    budget: &mut Budget,
) -> Result<Vec<u8>> {
    let mut boxes = Boxes { data: Vec::new(), parent: Parent::Top, count: 0, account, budget };
    boxes.emit(b"moov", None, |w| {
        w.emit(b"mvhd", Some(1 << 24), |w| {
            w.put(&[0; 16])?;
            w.word(m.timescale)?;
            w.wide(tracks.iter().map(|t| t.spec.place + t.table.shown).max().unwrap_or(0))?;
            w.word(65536)?;
            w.word(1 << 24)?;
            w.wide(0)?;
            w.matrix(IDENTITY)?;
            w.put(&[0; 24])?;
            w.word(tracks.iter().map(|t| t.spec.id).max().unwrap_or(0).saturating_add(1))
        })?;
        for t in tracks {
            w.emit(b"trak", None, |w| w.track(t))?;
        }
        Ok(())
    })?;
    Ok(boxes.data)
}
