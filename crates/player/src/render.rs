//! The cursor is in output frames. Keep the mixed filter window so a desk
//! change never rewrites samples already heard by an earlier filter.
use super::*;
use rocketfactory_audio::{Block, Channel, Kernel, Loudness};
use rocketfactory_core::Quality;
use rocketfactory_mix::{Ask, Desk, Lent, MixError, Mixer, Playing, units::BUDGET};
use std::collections::VecDeque;

pub(super) struct Job {
    pub id: u64,
    pub step: u64,
    pub end: u64,
    pub stream: Stream,
}
impl Job {
    pub(super) fn advance(&mut self, p: &Project) -> Result<Vec<u8>> {
        let frames = (self.end - self.stream.cursor).min(65536) as usize;
        let mut report = self.stream.render(p, frames, true)?;
        self.step += 1;
        for n in [self.id, self.step, self.stream.cursor, self.end - self.stream.cursor] {
            report.extend(n.to_le_bytes())
        }
        if self.stream.cursor == self.end {
            let lufs = self.stream.meter.integrated().map(|i| i.lufs);
            report.push(lufs.is_some() as u8);
            report.extend(lufs.unwrap_or_default().to_le_bytes());
        }
        Ok(report)
    }
}
#[derive(Clone)]
struct Sample {
    values: [f32; 2],
    desk: ContentHash,
}
pub(super) struct Stream {
    pub cursor: u64,
    pub next: i64,
    pub play: Playing,
    meter: Loudness,
    mixer: Mixer,
    kernel: Kernel,
    tail: VecDeque<Sample>,
    half: i64,
    ratio: f64,
}
fn position(p: &Project, at: u64) -> (i64, u64) {
    let num = u128::from(at) * u128::from(p.s);
    ((num / u128::from(p.o)) as i64, (num % u128::from(p.o)) as u64)
}
impl Stream {
    pub(super) fn new(p: &Project, at: u64, desk: Desk) -> Result<Self> {
        require(at <= 1 << 52, "Range: position too large.")?;
        let ratio = p.s as f64 / p.o as f64;
        let half =
            if p.o == p.s { 0 } else { rocketfactory_audio::taps(Quality::Final, ratio).map_err(audio)? as i64 / 2 };
        let (whole, _) = position(p, at);
        require(whole <= (1 << 53) - 1248, "Range: sequence position too large.")?;
        let layout: &[Channel] = if p.ch == 1 { &[Channel::Mono] } else { &[Channel::Left, Channel::Right] };
        Ok(Self {
            cursor: at,
            next: (whole - (half - 1).max(0)).max(0),
            play: Playing::new(p.s, desk).map_err(audio)?,
            meter: Loudness::new(p.o, layout).map_err(audio)?,
            mixer: Mixer::new(Quality::Final),
            kernel: Kernel::new(Quality::Final),
            tail: VecDeque::new(),
            half,
            ratio,
        })
    }
    pub(super) fn render(&mut self, p: &Project, frames: usize, measure: bool) -> Result<Vec<u8>> {
        require(
            self.cursor + frames as u64 <= 1 << 52 && position(p, self.cursor + frames as u64).0 <= (1 << 53) - 1248,
            "Range: position too large.",
        )?;
        // Header, desk snapshot and rollback window are bounded even when
        // the whole request is refused. Meter state changes only on success.
        let reservation = 256 + 40 * self.tail.len() as u64 + 64 * self.play.desk().strips().count() as u64;
        require(reservation <= BUDGET, "PastBudget: cannot retain the rollback window.")?;
        let old = (self.next, self.play.clone(), self.tail.clone());
        let answer = self.run(p, frames, measure, reservation);
        if answer.is_err() {
            (self.next, self.play, self.tail) = old
        }
        answer
    }
    fn run(&mut self, p: &Project, frames: usize, measure: bool, mut charge: u64) -> Result<Vec<u8>> {
        let mut planes = [Vec::new(), Vec::new()];
        let mut changes = Vec::new();
        let mut last = None;
        let mut work = charge;
        let conversion = if self.half == 0 {
            0
        } else {
            rocketfactory_audio::units(Quality::Final, self.ratio, p.ch).map_err(audio)?
        };
        // Output planes, meter block, reply, transferred buffer and copy out.
        let per = conversion + self.meter.units() + p.ch as u64 * 24;
        for i in 0..frames {
            let (whole, rem) = position(p, self.cursor + i as u64);
            let first = whole - (self.half - 1).max(0);
            let end = whole + self.half + 1;
            let n = (end - self.next) as usize;
            let cost = per + n as u64 * (8 * p.ch as u64 + 32);
            if cost + charge > BUDGET {
                break;
            }
            if n > 0 {
                let ask = Ask::new(p.root, self.next, n).channels(p.ch).budget(BUDGET - charge - cost);
                let lent = Lent { desk: Some(&self.play), ..Default::default() };
                let (block, report) = match self.mixer.mix_with(&p.revision, &p.bank, &ask, lent) {
                    Ok(answer) => answer,
                    Err(MixError::PastBudget { .. } | MixError::NothingFits { .. }) => break,
                    Err(e) => return Err(format!("Mixer: {e}")),
                };
                charge += report.charge;
                work += report.work;
                for k in 0..n {
                    self.tail.push_back(Sample {
                        values: [block.channel(0)[k], block.channel(p.ch - 1)[k]],
                        desk: self.play.hash(),
                    });
                }
                self.play.advance(n as u64);
                self.next = end;
            }
            charge += cost;
            work += cost;
            while self.next - (self.tail.len() as i64) < first {
                self.tail.pop_front();
            }
            // Only the first output needs the old tail's desk history.
            let skip = if i == 0 { 0 } else { self.tail.len().saturating_sub(n) };
            for (j, sample) in self.tail.iter().enumerate().skip(skip) {
                let at = self.next - self.tail.len() as i64 + j as i64;
                if last.is_none_or(|(until, _)| at > until) {
                    if last.is_none_or(|(_, hash)| hash != sample.desk) {
                        changes.extend(at.to_le_bytes());
                        changes.extend(sample.desk.as_bytes());
                    }
                    last = Some((at, sample.desk));
                }
            }
            let weights = if self.half == 0 {
                None
            } else {
                Some(self.kernel.weights(rem as f64 / p.o as f64, self.ratio).map_err(audio)?)
            };
            for (c, plane) in planes.iter_mut().take(p.ch).enumerate() {
                let value = if let Some(w) = &weights {
                    let mut sum = 0.;
                    for (x, &weight) in self.tail.iter().zip(w.taps.iter().skip((-first).max(0) as usize)) {
                        sum += x.values[c] as f64 * weight;
                    }
                    (sum / w.divisor) as f32
                } else {
                    self.tail[0].values[c]
                };
                require(value.is_finite(), "Conversion: nonfinite output.")?;
                plane.push(value)
            }
        }
        let n = planes[0].len();
        if n == 0 || (!measure && n < frames) {
            return Err(format!("PastBudget: {n} output frames fit."));
        }
        let mut block = Block::silent(p.o, p.ch, n).map_err(audio)?;
        for (c, plane) in planes.iter().take(p.ch).enumerate() {
            block.channel_mut(c).copy_from_slice(plane)
        }
        self.meter.push(&block).map_err(audio)?;
        let mut out = vec![];
        let (start, fraction) = position(p, self.cursor);
        let (next, rem) = position(p, self.cursor + n as u64);
        for k in [self.cursor, n as u64, start as u64, fraction, next as u64, rem, charge, work, charge - work] {
            out.extend(k.to_le_bytes())
        }
        out.extend(p.hash.as_bytes());
        out.extend(self.play.hash().as_bytes());
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        if !measure {
            for peak in self.meter.sample_peak() {
                out.extend(peak.to_le_bytes());
            }
            let loudness = self.meter.momentary();
            out.push(loudness.is_some() as u8);
            out.extend(loudness.unwrap_or_default().to_le_bytes());
            for plane in planes {
                for x in plane {
                    out.extend(x.to_le_bytes())
                }
            }
        }
        self.cursor += n as u64;
        Ok(out)
    }
}
fn audio(e: impl std::fmt::Display) -> String {
    format!("Audio: {e}")
}
