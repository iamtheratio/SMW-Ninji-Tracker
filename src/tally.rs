use std::io;
use std::path::Path;

use crate::attempts::{Ending, Outcome};
use crate::files::{read_or_set_aside, replace, set_aside};

const LARGEST_SAVE: u64 = 4 * 1024 * 1024;
const TIMER_PER_SECOND: u64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub attempts: u32,
    pub failed: u32,
    pub finished: u32,
    pub best: Option<u32>,
    pub played_seconds: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Saved {
    from_frame: u64,
    skipped: Vec<(u64, u64)>,
    paused_at: Option<u64>,
    failed_correction: i32,
    finished_correction: i32,
    endings: Vec<Ending>,
    removed: Vec<Ending>,
}

fn read_ending(text: &str) -> Option<Ending> {
    let mut parts = text.split(',');
    let outcome = match parts.next()? {
        "failed" => Outcome::Failed,
        "finished" => Outcome::Finished,
        _ => return None,
    };
    let (frame, time) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(Ending { outcome, frame, time, part_one: None })
}

fn write_ending(Ending { outcome, frame, time, .. }: &Ending) -> String {
    let word = if *outcome == Outcome::Finished { "finished" } else { "failed" };
    format!("{word},{frame},{time}\n")
}

fn move_ending(from: &mut Vec<Ending>, to: &mut Vec<Ending>, index: usize) {
    let ending = from.remove(index);
    to.insert(to.partition_point(|other| other.frame <= ending.frame), ending);
}

impl Saved {
    fn write(&self) -> String {
        let mut text =
            format!("from={}\nfailed={}\nfinished={}\n", self.from_frame, self.failed_correction, self.finished_correction);
        for (start, end) in &self.skipped {
            text += &format!("skip={start}-{end}\n");
        }
        if let Some(frame) = self.paused_at {
            text += &format!("paused={frame}\n");
        }
        for (name, endings) in [("ending", &self.endings), ("removed", &self.removed)] {
            for ending in endings {
                text += &format!("{name}={}", write_ending(ending));
            }
        }
        text
    }

    fn read(text: &str) -> Option<Self> {
        let mut saved = Self::default();
        for line in text.lines() {
            let (name, value) = line.split_once('=')?;
            match name {
                "recording" => {}
                "from" => saved.from_frame = value.parse().ok()?,
                "failed" => saved.failed_correction = value.parse().ok()?,
                "finished" => saved.finished_correction = value.parse().ok()?,
                "paused" => saved.paused_at = Some(value.parse().ok()?),
                "ending" => saved.endings.push(read_ending(value)?),
                "removed" => saved.removed.push(read_ending(value)?),
                "skip" => {
                    let (start, end) = value.split_once('-')?;
                    saved.skipped.push((start.parse().ok()?, end.parse().ok()?));
                }
                _ => return None,
            }
        }
        Some(saved)
    }
}

#[derive(Default)]
pub struct Tally {
    saved: Saved,
    earlier_frames: u64,
    frame: u64,
    running: u32,
    shortest: u32,
}

impl Tally {
    pub fn load(file: &Path) -> io::Result<Self> {
        let saved = match Saved::read(&read_or_set_aside(file, LARGEST_SAVE)?) {
            Some(saved) => saved,
            None => {
                set_aside(file)?;
                Saved::default()
            }
        };
        Ok(Self { saved, ..Self::default() })
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        replace(file, &self.saved.write())
    }

    pub fn resume(&mut self) {
        let saved = &self.saved;
        let last_ending = saved.endings.iter().chain(&saved.removed).map(|ending| ending.frame).max();
        let last_skip = saved.skipped.last().map(|&(_, end)| end);
        let latest = [last_ending, last_skip, saved.paused_at].into_iter().flatten().max().unwrap_or(0);
        self.earlier_frames = latest.max(saved.from_frame).max(self.frame);
        self.frame = self.earlier_frames;
        self.running = 0;
    }

    pub fn set_shortest(&mut self, time: u32) {
        self.shortest = time;
    }

    pub fn is_real(&self, ending: &Ending) -> bool {
        ending.outcome == Outcome::Finished || ending.time >= self.shortest
    }

    pub fn advance(&mut self, frame: u64, ending: Option<Ending>, running: Option<u32>) {
        self.frame = self.earlier_frames.saturating_add(frame);
        self.running = running.filter(|&time| time >= self.shortest).unwrap_or(0);
        let ending = ending.filter(|ending| self.is_real(ending));
        self.saved.endings.extend(ending.map(|ending| Ending { frame: self.frame, ..ending }));
    }

    pub fn paused(&self) -> bool {
        self.saved.paused_at.is_some()
    }

    pub fn set_paused(&mut self, paused: bool) {
        match (paused, self.saved.paused_at) {
            (true, None) => self.saved.paused_at = Some(self.frame),
            (false, Some(start)) => {
                self.saved.skipped.push((start, self.frame.max(start)));
                self.saved.paused_at = None;
            }
            _ => {}
        }
    }

    pub fn start_over(&mut self) {
        self.saved = Saved { from_frame: self.frame, paused_at: self.saved.paused_at.map(|_| self.frame), ..Saved::default() };
    }

    fn counts_at(&self, frame: u64) -> bool {
        let skipped = self.saved.skipped.iter().any(|&(start, end)| frame > start && frame <= end);
        let paused = self.saved.paused_at.is_some_and(|start| frame > start);
        frame > self.saved.from_frame && !skipped && !paused
    }

    pub fn remove(&mut self, outcome: Outcome, time: Option<u32>) {
        let wanted = |ending: &Ending| ending.outcome == outcome && Some(ending.time) == time && self.counts_at(ending.frame);
        match self.saved.endings.iter().rposition(wanted) {
            Some(index) => move_ending(&mut self.saved.endings, &mut self.saved.removed, index),
            None => self.correct(outcome, -1),
        }
    }

    pub fn add(&mut self, outcome: Outcome, time: Option<u32>) {
        let wanted = |ending: &Ending| ending.outcome == outcome && Some(ending.time) == time;
        match self.saved.removed.iter().rposition(wanted) {
            Some(index) => move_ending(&mut self.saved.removed, &mut self.saved.endings, index),
            None => self.correct(outcome, 1),
        }
    }

    fn correct(&mut self, outcome: Outcome, amount: i32) {
        let counts = self.counts();
        let (shown, correction) = match outcome {
            Outcome::Failed => (counts.failed, &mut self.saved.failed_correction),
            Outcome::Finished => (counts.finished, &mut self.saved.finished_correction),
        };
        if shown.checked_add_signed(amount).is_some() {
            *correction = correction.saturating_add(amount);
        }
    }

    pub fn endings(&self) -> impl Iterator<Item = &Ending> {
        self.saved.endings.iter().filter(|ending| self.counts_at(ending.frame))
    }

    pub fn counts(&self) -> Counts {
        let total = |outcome, correction: i32| {
            let seen = self.endings().filter(|ending| ending.outcome == outcome).count();
            u32::try_from(seen).unwrap_or(u32::MAX).saturating_add_signed(correction)
        };
        let failed = total(Outcome::Failed, self.saved.failed_correction);
        let finished = total(Outcome::Finished, self.saved.finished_correction);
        let best = self.endings().filter(|ending| ending.outcome == Outcome::Finished).map(|ending| ending.time).min();
        let running = if self.paused() { 0 } else { u64::from(self.running) };
        let played: u64 = running + self.endings().map(|ending| u64::from(ending.time)).sum::<u64>();
        let played_seconds = played / TIMER_PER_SECOND;
        Counts { attempts: failed.saturating_add(finished), failed, finished, best, played_seconds }
    }
}
