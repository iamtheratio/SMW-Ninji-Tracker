use std::io;
use std::path::Path;

use crate::attempts::{Outcome, Watcher};
use crate::files::{read_or_set_aside, replace};
use crate::level::Level;
use crate::progress::Progress;
use crate::recording::Frame;
use crate::study::Study;
use crate::timeline::Timeline;
use crate::timer::Place;

pub const RUN: &str = "run.bin";
const TIMES: &str = "times.txt";
const LARGEST_TIMES: u64 = 1_000_000;

pub struct Replay {
    pub run: Level,
    pub timeline: Timeline,
    pub place: Place,
}

impl Replay {
    pub fn has_own_map(&self) -> bool {
        self.run.sections.iter().all(|section| section.width > 0)
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        self.run.save(&folder.join(RUN))?;
        replace(&folder.join(TIMES), &self.timeline.write(self.place))
    }

    pub fn load(folder: &Path) -> Option<Self> {
        let run = Level::load(&folder.join(RUN))?;
        let (place, timeline) = Timeline::read(&read_or_set_aside(&folder.join(TIMES), LARGEST_TIMES).ok()?)?;
        Some(Self { run, timeline, place })
    }
}

fn is_better(total: u32, best: Option<u32>, wanted: Option<u32>) -> bool {
    wanted.is_none_or(|wanted| total == wanted) && best.is_none_or(|best| total < best)
}

enum Method {
    Drawn(Box<Study>),
    Followed { watcher: Watcher, map: Box<Level>, progress: Box<Progress>, best: Option<Level> },
}

pub struct Reader {
    method: Method,
    wanted: Option<u32>,
    frame: u32,
    timeline: Timeline,
    best: Option<(u32, Timeline, Place)>,
}

impl Reader {
    pub fn new(place: Option<Place>, map: Option<Level>, first_frame: u32, wanted: Option<u32>) -> Self {
        let method = match map {
            Some(map) => Method::Followed {
                watcher: Watcher::allowing_late_starts(place),
                progress: Box::new(Progress::new(map.clone())),
                map: Box::new(map),
                best: None,
            },
            None => Method::Drawn(Box::new(Study::looking_for(place, wanted))),
        };
        Self { method, wanted, frame: first_frame, timeline: Timeline::default(), best: None }
    }

    pub fn feed(&mut self, frame: &Frame) {
        let best = self.best.as_ref().map(|&(total, ..)| total);
        let (finished, running, place) = match &mut self.method {
            Method::Drawn(study) => {
                study.feed(&frame.gray, &frame.color);
                (study.best_time().filter(|&total| best != Some(total)), study.running(), study.place())
            }
            Method::Followed { watcher, map, progress, best: run } => {
                let ending = watcher.feed(&frame.gray).filter(|ending| ending.outcome == Outcome::Finished);
                let is_wanted = |&total: &u32| is_better(total, best, self.wanted);
                let finished = ending.map(|ending| ending.time).filter(is_wanted);
                if let Some(total) = finished {
                    *run = progress.finished(total).filter(|run| map.is_same_level(run));
                }
                let (running, place) = (watcher.running(), watcher.place());
                if let (Some(time), Some(place), true) = (running, place, self.frame.is_multiple_of(2)) {
                    progress.follow(&frame.gray, &frame.color, place, time);
                }
                (finished, running, place)
            }
        };
        if let Some((total, place)) = finished.zip(place) {
            self.best = Some((total, std::mem::take(&mut self.timeline), place));
        }
        if let Some(time) = running {
            self.timeline.add(self.frame, time);
        }
        self.frame += 1;
    }

    pub fn found_finish(&self) -> bool {
        self.best.is_some()
    }

    pub fn finish(self) -> Result<Replay, String> {
        let run = match self.method {
            Method::Drawn(study) => study.finish()?,
            Method::Followed { best, .. } => best.ok_or("That recording is from another level.")?,
        };
        let (_, timeline, place) = self.best.ok_or("That recording could not be read.")?;
        Ok(Replay { run, timeline, place })
    }
}

#[cfg(test)]
mod tests {
    use super::is_better;

    #[test]
    fn a_finish_left_on_screen_counts_once() {
        assert!(is_better(3154, None, Some(3154)));
        assert!(!is_better(3154, Some(3154), Some(3154)));
        assert!(!is_better(2972, None, Some(3154)));
        assert!(is_better(2972, Some(3154), None));
        assert!(!is_better(3154, Some(3154), None));
    }
}
