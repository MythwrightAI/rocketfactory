//! Bounded audio requests shared by the pipe and the worker (decision 0031).
mod render;
mod stage;
use render::{Job, Stream};
use rocketfactory_audio::{Held, limits};
use rocketfactory_core::{
    ContentHash, HandleError, HandleRegistry,
    handle::{Cost, Handle, Kind, Param, Rung, Undo},
};
use rocketfactory_mix::Revision;
use rocketfactory_timeline::{MediaId, SequenceId, Timeline};
use stage::{Bank, Stage};
type Result<T> = std::result::Result<T, String>;

/// Register the independent programme measurement.
pub fn register(registry: &mut HandleRegistry) -> std::result::Result<(), HandleError> {
    const MEASURE: Handle = Handle {
        id: "audio.loudness.measure",
        kind: Kind::Command,
        title: "Measure loudness",
        summary: "Measure a range of output samples in bounded steps.",
        takes: &[],
        gives: None,
        params: &[
            Param::scalar("from", "First sample", 0., 4503599627370496., 1., 0.),
            Param::scalar("frames", "Frames", 1., 4503599627370496., 1., 48000.),
        ],
        rungs: &[Rung::Cpu],
        cost: Cost::PerSample,
        undo: Undo::None,
        cases: &[],
    };
    registry.register(MEASURE)
}
fn require(ok: bool, why: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(why.into()) }
}
struct Read<'a>(&'a [u8]);
impl Read<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (a, b) = self.0.split_first_chunk().ok_or("Protocol: truncated request.")?;
        self.0 = b;
        Ok(*a)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take::<1>()?[0])
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.take()?))
    }
    fn hash(&mut self) -> Result<ContentHash> {
        Ok(ContentHash::from_bytes(self.take()?))
    }
    fn rate(&mut self) -> Result<u32> {
        let n = self.u32()?;
        require((limits::RATE_MIN..=limits::RATE_MAX).contains(&n), "Rate: outside audio limits.")?;
        Ok(n)
    }
    fn id(&mut self) -> Result<u64> {
        let id = self.u64()?;
        require((1..1 << 52).contains(&id), "Sequence: invalid id.")?;
        Ok(id)
    }
    fn end(&self) -> Result<()> {
        require(self.0.is_empty(), "Protocol: trailing bytes.")
    }
}
struct Project {
    revision: Revision,
    hash: ContentHash,
    root: SequenceId,
    s: u32,
    o: u32,
    ch: usize,
    bank: Bank,
}
struct Active {
    project: Project,
    stream: Stream,
}
/// One endpoint with at most one staged revision and one range measurement.
#[derive(Default)]
pub struct Player {
    held: Held,
    stage: Option<Stage>,
    active: Option<Active>,
    generation: u64,
    job: Option<Job>,
    replaced: Option<u64>,
    serial: u64,
}
impl Player {
    /// Interrupt an unfinished transfer when another protocol takes the pipe.
    pub fn interrupt(&mut self) -> bool {
        self.stage.take().is_some()
    }
    /// Supply a timeline checked by the browser worker's reader before source binding.
    pub fn document(&mut self, id: u64, t: Timeline) -> Result<()> {
        if let Some(s) = &mut self.stage
            && s.accepts_document(id)
        {
            s.document = Some(t);
            return Ok(());
        }
        self.interrupt();
        Err("Sequence: expected a fresh document stage.".into())
    }
    /// Return status, binary discriminator, request id, generation and payload.
    pub fn answer(&mut self, input: &[u8]) -> Vec<u8> {
        let id = input.get(3..11).unwrap_or(&[0; 8]);
        let result = self.request(Read(input));
        let mut out = vec![u8::from(result.is_err()), 0];
        out.extend(id);
        out.extend(self.generation.to_le_bytes());
        match result {
            Ok(data) => out.extend(data),
            Err(e) => {
                self.interrupt();
                out.extend(e.chars().take(512).collect::<String>().bytes())
            }
        }
        out
    }
    fn request(&mut self, mut r: Read) -> Result<Vec<u8>> {
        require(r.0.len() <= 16384 && r.take::<2>()? == [0, 1], "Protocol: expected bounded binary audio version 1.")?;
        let op = r.byte()?;
        let _request = r.u64()?;
        let id = r.u64()?;
        if op == 18 {
            require(id == self.generation, "StaleGeneration: this playback generation ended.")?;
            r.end()?;
            self.stage = None;
            self.active = None;
            self.job = None;
            self.generation += 1;
            return Ok(b"stopped".to_vec());
        }
        if let Some(stage) = &mut self.stage {
            require((2..=12).contains(&op) && id == stage.id, "OpenIncomplete: transfer interrupted.")?;
            if op < 11 {
                stage.part(op, &mut r, &self.held, self.active.as_ref().map(|a| &a.project))?;
                return Ok(vec![]);
            }
            r.end()?;
            let stage = self.stage.take().unwrap();
            if op == 12 {
                return Ok(b"aborted".to_vec());
            }
            let project = stage.finish()?;
            let stream = Stream::new(&project, 0, Default::default())?;
            let mut out = project.hash.as_bytes().to_vec();
            out.extend(project.s.to_le_bytes());
            out.extend(project.o.to_le_bytes());
            out.push(project.ch as u8);
            if let Some(job) = self.job.take() {
                self.replaced = Some(job.id);
                out.extend(job.id.to_le_bytes());
                out.extend(b"MeasurementReplaced")
            }
            self.active = Some(Active { project, stream });
            self.generation += 1;
            return Ok(out);
        }
        if op == 1 {
            self.stage = Some(Stage::open(id, &mut r)?);
            return Ok(vec![]);
        }
        if op == 17 && self.replaced == Some(u64::from_le_bytes(*r.0.first_chunk().ok_or("Protocol: missing job.")?)) {
            return Err("MeasurementReplaced: a new revision ended this job.".into());
        }
        require(id == self.generation, "StaleGeneration: this playback generation ended.")?;
        let a = self.active.as_mut().ok_or("OpenIncomplete: open a revision first.")?;
        let p = &a.project;
        match op {
            13 => {
                let from = r.u64()?;
                let frames = r.u32()?;
                r.end()?;
                require(from == a.stream.cursor, "DiscontinuousPlay: seek before changing position.")?;
                require((1..=65536).contains(&frames), "Range: play needs 1 to 65536 frames.")?;
                a.stream.render(p, frames as usize, false)
            }
            14 => {
                let at = r.u64()?;
                r.end()?;
                a.stream = Stream::new(p, at, a.stream.play.desk().clone())?;
                self.generation += 1;
                Ok(at.to_le_bytes().to_vec())
            }
            15 => {
                let line = std::str::from_utf8(r.0).map_err(|_| "Desk: expected UTF-8.")?;
                a.stream.play.command(line).map_err(|e| format!("Desk: {e}"))?;
                let mut out = a.stream.play.hash().as_bytes().to_vec();
                out.extend(a.stream.next.to_le_bytes());
                Ok(out)
            }
            16 | 17 => {
                if op == 16 {
                    require(self.job.is_none(), "MeasurementBusy: finish or cancel the job.")?;
                    let from = r.u64()?;
                    let length = r.u64()?;
                    r.end()?;
                    require(
                        length > 0 && length <= (1 << 52) && from <= (1 << 52) - length,
                        "Range: invalid measurement.",
                    )?;
                    self.serial += 1;
                    self.job = Some(Job {
                        id: self.serial,
                        step: 0,
                        end: from + length,
                        stream: Stream::new(p, from, a.stream.play.desk().clone())?,
                    });
                } else {
                    let job = self.job.as_ref().ok_or("StaleMeasurement: job ended.")?;
                    require(r.u64()? == job.id && r.u64()? == job.step, "StaleMeasurement: wrong continuation.")?;
                    r.end()?;
                }
                let j = self.job.as_mut().unwrap();
                let result = j.advance(p);
                if result.is_err() || j.end == j.stream.cursor {
                    self.job = None
                }
                result
            }
            19 => {
                let token = r.u64()?;
                r.end()?;
                require(self.job.as_ref().is_some_and(|j| j.id == token), "StaleMeasurement: wrong job.")?;
                self.job = None;
                Ok(b"cancelled".to_vec())
            }
            _ => Err("Protocol: unknown audio request.".into()),
        }
    }
}

#[cfg(test)]
mod tests;
