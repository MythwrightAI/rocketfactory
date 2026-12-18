//! Only typed edits reach the long-lived host. One charged allocation holds
//! each planar source from the first part through its last reference.
use super::*;
use rocketfactory_audio::{Charge, Held, Sound};
use rocketfactory_core::{
    ContentHasher, RationalTime,
    time::{FrameRate, Rate},
};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Effect, EffectId, Item, Items, Kind, Media, Param, Parts, Ramp, Sequence, Setting, Source,
    Speed, SpeedKey, Timecode, Track, TrackId, Transition,
};
use std::{collections::BTreeMap, sync::Arc};

const OPEN_BYTES: usize = 19 + 57;

struct Samples {
    _charge: Charge,
    rate: u32,
    channels: usize,
    frames: usize,
    data: Vec<f32>,
    hash: ContentHash,
}
impl Sound for Samples {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> usize {
        self.channels
    }
    fn frames(&self) -> Option<u64> {
        Some(self.frames as u64)
    }
    fn read(&self, c: usize, from: i64, out: &mut [f32]) {
        let plane = &self.data[c * self.frames..(c + 1) * self.frames];
        for (i, x) in out.iter_mut().enumerate() {
            *x = usize::try_from(from.saturating_add(i as i64))
                .ok()
                .and_then(|k| plane.get(k))
                .copied()
                .unwrap_or_default();
        }
    }
}
#[derive(Default)]
pub(super) struct Bank {
    by_id: BTreeMap<MediaId, Arc<Samples>>,
    by_hash: BTreeMap<ContentHash, Arc<Samples>>,
}
impl rocketfactory_mix::Sources for Bank {
    fn sound(&self, id: MediaId) -> Option<&dyn Sound> {
        self.by_id.get(&id).map(|p| &**p as &dyn Sound)
    }
}
struct Transfer {
    id: MediaId,
    hash: ContentHasher,
    pcm: Samples,
}
pub(super) struct Stage {
    pub id: u64,
    pub document: Option<Timeline>,
    root: SequenceId,
    s: u32,
    o: u32,
    ch: usize,
    edits: u32,
    bindings: u32,
    claim: ContentHash,
    control: usize,
    // Paid before construction, once per declared object. The PCM itself
    // is paid separately by each part and never visited by finish.
    finish_units: u64,
    bank: Bank,
    pending: Option<Transfer>,
    parts: Parts,
    track: Option<(TrackId, Vec<Item>)>,
    keys: Vec<SpeedKey>,
}
impl Stage {
    pub(super) fn accepts_document(&self, id: u64) -> bool {
        self.id == id && self.edits == 0 && self.control == OPEN_BYTES && self.document.is_none()
    }
    pub(super) fn open(id: u64, r: &mut Read) -> Result<Self> {
        let root = SequenceId(r.u64()?);
        let (s, o, ch) = (r.rate()?, r.rate()?, r.byte()? as usize);
        let (edits, bindings) = (r.u32()?, r.u32()?);
        require((1..=2).contains(&ch) && s.max(o) <= 16 * s.min(o), "Rate: use mono or stereo within ratio 16.")?;
        require(edits <= 65536 && bindings <= 65536, "Limit: too many edits or bindings.")?;
        let footprint = 3072 * u64::from(edits) + 1024 * u64::from(bindings);
        require(footprint <= 1 << 28, "Limit: metadata exceeds 256 MiB.")?;
        let claim = r.hash()?;
        r.end()?;
        Ok(Self {
            id,
            root,
            s,
            o,
            ch,
            edits,
            bindings,
            claim,
            control: OPEN_BYTES,
            finish_units: finish_cost(edits, bindings),
            document: None,
            bank: Bank::default(),
            pending: None,
            parts: Parts { next: 1, ..Parts::default() },
            track: None,
            keys: vec![],
        })
    }
    fn bind(&mut self, id: MediaId, p: Arc<Samples>) -> Result<()> {
        require(!self.bank.by_id.contains_key(&id), "Source: duplicate binding.")?;
        self.bank.by_hash.insert(p.hash, p.clone());
        if self.document.is_none() {
            self.parts.media.push((id, Media::of_sound("pcm", p.rate.into(), Some(p.frames as i64))));
            self.parts.next = self.parts.next.max(id.0 + 1);
        }
        self.bank.by_id.insert(id, p);
        Ok(())
    }
    pub(super) fn part(&mut self, op: u8, r: &mut Read, held: &Held, active: Option<&Project>) -> Result<()> {
        if op == 3 {
            let t = self.pending.as_mut().ok_or("Source: no transfer.")?;
            require(r.u64()? == t.id.0 && r.u64()? == 4 * t.pcm.data.len() as u64, "Source: noncontiguous PCM.")?;
            let n = r.u32()? as usize;
            let total = t.pcm.frames * t.pcm.channels;
            require(
                n > 0 && n.is_multiple_of(4) && n == r.0.len() && n / 4 <= total - t.pcm.data.len(),
                "Source: invalid PCM length.",
            )?;
            // Charge the complete part before the first read, hash or copy.
            let cost = 3 * n as u64 + 128;
            require(cost <= rocketfactory_mix::units::BUDGET, "PastBudget: PCM part too large.")?;
            for _ in 0..n / 4 {
                let bits = r.u32()?;
                let x = f32::from_bits(bits);
                require(x.abs() <= limits::SAMPLE, "Source: invalid sample.")?;
                t.hash.u32(bits);
                t.pcm.data.push(x);
            }
            if t.pcm.data.len() == total {
                require(t.hash.finish() == t.pcm.hash, "Source: content hash mismatch.")?;
                let t = self.pending.take().unwrap();
                self.bind(t.id, Arc::new(t.pcm))?;
            }
            return Ok(());
        }
        require(self.pending.is_none(), "Source: unfinished transfer.")?;
        self.control += 19 + r.0.len();
        require(self.control <= 1 << 24, "Limit: too much control data.")?;
        if op == 2 || op == 4 {
            self.bindings = self.bindings.checked_sub(1).ok_or("Source: extra binding.")?;
            let id = MediaId(r.id()?);
            let (rate, channels, frames, hash) = (r.rate()?, r.byte()? as usize, r.u64()?, r.hash()?);
            r.end()?;
            require(
                (1..=8).contains(&channels) && frames > 0 && frames <= limits::HELD / 4 / channels as u64,
                "Source: invalid dimensions.",
            )?;
            if op == 4 {
                let p = self
                    .bank
                    .by_hash
                    .get(&hash)
                    .or_else(|| active?.bank.by_hash.get(&hash))
                    .ok_or("Source: unknown hash.")?;
                require(
                    (p.rate, p.channels, p.frames as u64) == (rate, channels, frames),
                    "Source: metadata mismatch.",
                )?;
                return self.bind(id, p.clone());
            }
            let count = channels * frames as usize;
            let charge = held.charge(4 * count as u64).map_err(|e| format!("Source: {e} Stop before retrying."))?;
            let mut data = Vec::new();
            data.try_reserve_exact(count).map_err(|_| "Source: allocation refused.")?;
            let mut h = ContentHasher::new();
            h.u32(rate).u8(channels as u8).u64(frames);
            self.pending = Some(Transfer {
                id,
                hash: h,
                pcm: Samples { _charge: charge, rate, channels, frames: frames as usize, data, hash },
            });
            return Ok(());
        }
        require(self.document.is_none(), "Sequence: document already supplied.")?;
        self.edits = self.edits.checked_sub(1).ok_or("Sequence: extra edit.")?;
        self.edit(op, r)?;
        r.end()
    }
    fn close_track(&mut self) -> Result<()> {
        if let Some((id, items)) = self.track.take() {
            let seq = self.parts.sequences.last_mut().ok_or("Sequence: missing sequence.")?;
            seq.tracks.push(Arc::new(Track {
                id,
                name: "sound".into(),
                kind: Kind::Sound,
                enabled: true,
                locked: false,
                in_step: false,
                items: Items::new(items).map_err(sequence)?,
            }));
        }
        Ok(())
    }
    fn edit(&mut self, op: u8, r: &mut Read) -> Result<()> {
        if op == 9 {
            require(self.keys.len() < 1000, "Sequence: too many speed keys.")?;
            self.keys.push(SpeedKey { at: r.i64()?, speed: r.u32()? as i32, straight: r.byte()? != 0 });
            return Ok(());
        }
        if op == 10 {
            let (_, items) = self.track.as_mut().ok_or("Sequence: missing track.")?;
            items.push(Item::Gap(r.i64()?));
            return Ok(());
        }
        let id = r.id()?;
        self.parts.next = self.parts.next.max(id + 1);
        match op {
            5 => {
                self.close_track()?;
                let clock = Clock::new(FrameRate::integer(25), r.rate()?.into()).map_err(sequence)?;
                self.parts.sequences.push(Sequence {
                    id: SequenceId(id),
                    clock,
                    name: "sequence".into(),
                    timecode: Timecode::of(clock.rate()),
                    first: 0,
                    markers: Arc::default(),
                    tracks: vec![],
                });
            }
            6 => {
                self.close_track()?;
                self.track = Some((TrackId(id), vec![]));
            }
            7 => {
                let (_, items) = self.track.as_mut().ok_or("Sequence: missing track.")?;
                let source = match r.byte()? {
                    0 => Source::Media(MediaId(r.id()?)),
                    1 => Source::Sequence(SequenceId(r.id()?)),
                    _ => return Err("Sequence: unknown clip source.".into()),
                };
                let start = r.i64()?;
                require(start.unsigned_abs() <= 1 << 52, "Sequence: trim exceeds source reach.")?;
                let rate = r.rate()?;
                let mut clip = Clip::new(source, RationalTime::new(start, rate.into()), r.i64()?);
                clip.id = ClipId(id);
                let (num, den) = (r.u32()? as i32, r.u32()?);
                require(den > 0, "Sequence: speed denominator is zero.")?;
                clip.speed = if self.keys.is_empty() {
                    Speed::Constant(Rate::new(num.into(), den.into()))
                } else {
                    let ramp = Ramp::new(&self.keys).map_err(sequence)?;
                    self.keys.clear();
                    Speed::Ramp(ramp)
                };
                let mut effects = vec![];
                for (handle, name) in [(rocketfactory_mix::GAIN, "gain"), (rocketfactory_mix::PAN, "pan")] {
                    let value = f64::from_bits(r.u64()?);
                    let legal = if name == "gain" {
                        (limits::GAIN_MIN..=limits::GAIN_MAX).contains(&value)
                    } else {
                        (-1.0..=1.0).contains(&value)
                    };
                    require(legal, "Sequence: clip setting outside its limits.")?;
                    require(value.is_finite(), "Sequence: nonfinite setting.")?;
                    if value != 0.0 {
                        let mut effect = Effect::new(handle).with(name, Param::Fixed(Setting::Number(value)));
                        effect.id = EffectId(effects.len() as u64 + 1);
                        effects.push(effect);
                    }
                }
                clip.effects = effects.into();
                items.push(Item::Clip(Arc::new(clip)));
            }
            8 => {
                let (_, items) = self.track.as_mut().ok_or("Sequence: missing track.")?;
                let Some(Item::Clip(c)) = items.last_mut() else {
                    return Err("Sequence: transition needs a clip.".into());
                };
                require(c.id.0 == id, "Sequence: transition clip mismatch.")?;
                let c = Arc::make_mut(c);
                let side = r.byte()?;
                require(side <= 1, "Sequence: unknown transition side.")?;
                let slot = if side == 0 { &mut c.opens } else { &mut c.closes };
                *slot = Some(Transition::new(rocketfactory_mix::CROSSFADE, r.i64()?, r.i64()?));
            }
            _ => return Err("Protocol: unknown edit.".into()),
        }
        Ok(())
    }
    pub(super) fn finish(mut self) -> Result<Project> {
        require(
            self.edits == 0 && self.bindings == 0 && self.pending.is_none() && self.keys.is_empty(),
            "OpenIncomplete: missing edits or PCM.",
        )?;
        let units = if self.document.is_some() { rocketfactory_mix::units::BUDGET } else { self.finish_units };
        require(units <= rocketfactory_mix::units::BUDGET, "PastBudget: revision check exceeds its allowance.")?;
        self.close_track()?;
        let t = match self.document {
            Some(t) => t,
            None => Timeline::from_parts(self.parts).map_err(sequence)?,
        };
        let seq = t.sequence(self.root).ok_or("Sequence: root missing.")?;
        require(seq.clock.samples() == self.s as i64, "SequenceRate: rate mismatch.")?;
        let mut hash = ContentHasher::new();
        hash.u64(self.root.0).str(&t.to_json());
        let mut count = 0;
        for (id, m) in t.every_media() {
            if let Some(sound) = &m.sound {
                let p = self.bank.by_id.get(&id).ok_or("Source: binding missing.")?;
                require(
                    sound.rate == p.rate as i64 && sound.count.is_none_or(|n| n == p.frames as i64),
                    "Source: binding mismatch.",
                )?;
                hash.u64(id.0).hash(p.hash);
                count += 1;
            }
        }
        require(count == self.bank.by_id.len(), "Source: unused binding.")?;
        let hash = hash.finish();
        require(
            self.claim == ContentHash::from_bytes([0; 32]) || hash == self.claim,
            "Sequence: revision hash mismatch.",
        )?;
        let revision = Revision::new(Arc::new(t));
        for seq in revision.timeline().sequences() {
            for track in &seq.tracks {
                for (_, item) in track.items.iter() {
                    if let Some(c) = item.clip()
                        && let Some(why) = revision.unheard(c.id)
                    {
                        return Err(format!("Mixer: clip {} is invalid ({why:?}).", c.id));
                    }
                }
            }
        }
        Ok(Project { revision, hash, root: self.root, s: self.s, o: self.o, ch: self.ch, bank: self.bank })
    }
}
fn sequence(e: impl std::fmt::Display) -> String {
    format!("Sequence: {e}")
}

// Includes the canonical spelling and digest, sequence checks and the
// mixer's revision scan. The fixed component includes kernel construction.
pub(super) fn finish_cost(edits: u32, bindings: u32) -> u64 {
    (8 << 20) + 1280 * u64::from(edits) + 512 * u64::from(bindings)
}
