use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::attempts::{Ending, Outcome, Watcher};
use crate::files::{read_or_set_aside, replace};
use crate::level::Level;
use crate::progress::Progress;
use crate::proof::CUT_OFF;
use crate::recording::Frame;
use crate::study::Study;
use crate::timeline::Timeline;
use crate::timer::Place;

pub const RUN: &str = "run.bin";
const TIMES: &str = "times.txt";
const LARGEST_TIMES: u64 = 1_000_000;
const FOUND: &str = "found.txt";
const LARGEST_FOUND: u64 = 65_536;
const SAME_DEATH: u32 = 30;
const NO_FINISH: &str = "No finish was found in that recording.";
pub const NO_ATTEMPT: &str = "This attempt was not found in that recording.";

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

    pub fn remember(&self, folder: &Path, level: u64, video: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        self.save(folder)?;
        replace(&folder.join(FOUND), &format!("{level}\n{}\n", video.display()))
    }

    pub fn recall(folder: &Path, level: u64) -> Option<(Self, PathBuf)> {
        let text = read_or_set_aside(&folder.join(FOUND), LARGEST_FOUND).ok()?;
        let (known, video) = text.split_once('\n')?;
        let video = PathBuf::from(video.trim_end());
        let is_current = known.parse() == Ok(level) && video.is_file();
        is_current.then(|| Self::load(folder)).flatten().map(|replay| (replay, video))
    }

    pub fn load(folder: &Path) -> Option<Self> {
        let run = Level::load(&folder.join(RUN))?;
        let (place, timeline) = Timeline::read(&read_or_set_aside(&folder.join(TIMES), LARGEST_TIMES).ok()?)?;
        Some(Self { run, timeline, place })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Fastest,
    Finish(u32),
    Death { time: u32, frame: u32 },
}

impl Goal {
    fn finish(self) -> Option<u32> {
        match self {
            Self::Finish(total) => Some(total),
            Self::Fastest | Self::Death { .. } => None,
        }
    }

    fn is_better(self, (outcome, total, frame): (Outcome, u32, u32), best: Option<(u32, u32)>) -> bool {
        let is_finish = outcome == Outcome::Finished;
        match self {
            Self::Fastest => is_finish && best.is_none_or(|(fastest, _)| total < fastest),
            Self::Finish(wanted) => is_finish && total == wanted && best.is_none(),
            Self::Death { time, frame: expected } => {
                let is_nearer = |(_, found): (u32, u32)| frame.abs_diff(expected) < found.abs_diff(expected);
                !is_finish && total.abs_diff(time) <= SAME_DEATH && best.is_none_or(is_nearer)
            }
        }
    }

    fn is_met(self, frame: u32, best: Option<(u32, u32)>) -> bool {
        match self {
            Self::Fastest => false,
            Self::Finish(_) => best.is_some(),
            Self::Death { frame: expected, .. } => best.is_some_and(|(_, found)| frame >= expected + found.abs_diff(expected)),
        }
    }
}

enum Method {
    Drawn(Box<Study>),
    Known { watcher: Watcher, run: Box<Level> },
    Followed { watcher: Watcher, map: Box<Level>, progress: Box<Progress>, best: Option<Level> },
}

pub struct Reader {
    method: Method,
    goal: Goal,
    frame: u32,
    timeline: Timeline,
    best: Option<((u32, u32), Timeline, Place)>,
}

impl Reader {
    pub fn new(place: Option<Place>, map: Option<Level>, first_frame: u32, goal: Goal) -> Self {
        let method = match map {
            Some(map) => Method::Followed {
                watcher: Watcher::allowing_late_starts(place),
                progress: Box::new(Progress::only_path(map.clone())),
                map: Box::new(map),
                best: None,
            },
            None => Method::Drawn(Box::new(Study::looking_for(place, goal.finish()))),
        };
        Self { method, goal, frame: first_frame, timeline: Timeline::default(), best: None }
    }

    pub fn knowing(place: Option<Place>, run: Level, first_frame: u32, goal: Goal) -> Self {
        let method = Method::Known { watcher: Watcher::allowing_late_starts(place), run: Box::new(run) };
        Self { method, goal, frame: first_frame, timeline: Timeline::default(), best: None }
    }

    pub fn feed(&mut self, frame: &Frame) {
        let best = self.best.as_ref().map(|&(found, ..)| found);
        let (goal, now) = (self.goal, self.frame);
        let is_wanted = |ending: &Ending| goal.is_better((ending.outcome, ending.time, now), best);
        let (ended, running, place) = match &mut self.method {
            Method::Drawn(study) => {
                study.feed(&frame.gray, &frame.color);
                (study.best_time().filter(|&total| best.is_none_or(|(found, _)| found != total)), study.running(), study.place())
            }
            Method::Known { watcher, .. } => {
                let ended = watcher.feed(&frame.gray).filter(is_wanted).map(|ending| ending.time);
                (ended, watcher.running(), watcher.place())
            }
            Method::Followed { watcher, map, progress, best: run } => {
                let ending = watcher.feed(&frame.gray).filter(is_wanted);
                if let Some(ending) = ending {
                    *run = match ending.outcome {
                        Outcome::Finished => progress.finished(ending.time).filter(|run| map.is_same_level(run)),
                        Outcome::Failed => progress.ran(ending.time).filter(|run| map.holds(run)),
                    };
                }
                let ended = ending.map(|ending| ending.time);
                let (running, place) = (watcher.running(), watcher.place());
                if let (Some(time), Some(place), true) = (running, place, self.frame.is_multiple_of(2)) {
                    progress.follow(&frame.gray, &frame.color, place, time);
                }
                (ended, running, place)
            }
        };
        if let Some((total, place)) = ended.zip(place) {
            self.best = Some(((total, now), std::mem::take(&mut self.timeline), place));
        }
        if let Some(time) = running {
            self.timeline.add(self.frame, time);
        }
        self.frame += 1;
    }

    pub fn has_found(&self) -> bool {
        self.best.is_some()
    }

    pub fn is_done(&self) -> bool {
        self.goal.is_met(self.frame, self.best.as_ref().map(|&(found, ..)| found))
    }

    pub fn finish(self) -> Result<Replay, String> {
        if self.best.is_none()
            && let Method::Known { watcher, .. } | Method::Followed { watcher, .. } = &self.method
        {
            if watcher.is_unproven() {
                return Err(CUT_OFF.to_owned());
            }
            let is_any = self.goal == Goal::Fastest;
            return Err(if is_any { NO_FINISH } else { NO_ATTEMPT }.to_owned());
        }
        let run = match self.method {
            Method::Drawn(study) => study.finish()?,
            Method::Known { run, .. } => *run,
            Method::Followed { best, .. } => best.ok_or("That recording is from another level.")?,
        };
        let (_, timeline, place) = self.best.ok_or("That recording could not be read.")?;
        Ok(Replay { run, timeline, place })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Goal, Replay};
    use crate::attempts::Outcome;
    use crate::level::{Level, Section, Step};
    use crate::timeline::Timeline;
    use crate::timer::Place;

    #[test]
    fn a_found_run_opens_again_until_its_map_or_recording_changes() {
        let folder = std::env::temp_dir().join(format!("ninji-found-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let video = folder.join("run.mkv");
        fs::write(&video, "video").unwrap();
        let path = (0..40).step_by(2).map(|time| Step { time, camera: (0, 0), mario: Some((time as i32, 5)) }).collect();
        let sections = vec![Section { path, ..Section::default() }, Section::default()];
        let mut timeline = Timeline::default();
        (0..40).step_by(2).for_each(|time| timeline.add(100 + time, time));
        let place = Place { left: 270.0, top: 4.0, wide: 2.0, tall: 2.0 };
        let replay = Replay { run: Level { total: 40, sections }, timeline, place };
        replay.remember(&folder, 7, &video).unwrap();
        let (found, recording) = Replay::recall(&folder, 7).unwrap();
        assert_eq!((found.run, recording), (replay.run, video.clone()));
        assert!(Replay::recall(&folder, 8).is_none());
        fs::remove_file(video).unwrap();
        assert!(Replay::recall(&folder, 7).is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_finish_left_on_screen_counts_once() {
        let is_better = |total, best, goal: Goal| goal.is_better((Outcome::Finished, total, 0), best);
        assert!(is_better(3154, None, Goal::Finish(3154)));
        assert!(!is_better(3154, Some((3154, 0)), Goal::Finish(3154)));
        assert!(!is_better(2972, None, Goal::Finish(3154)));
        assert!(is_better(2972, Some((3154, 0)), Goal::Fastest));
        assert!(!is_better(3154, Some((3154, 0)), Goal::Fastest));
    }

    #[test]
    fn finds_the_death_closest_to_when_it_happened() {
        let goal = Goal::Death { time: 632, frame: 1000 };
        let died = |total, frame, best| goal.is_better((Outcome::Failed, total, frame), best);
        assert!(died(630, 400, None) && !died(700, 1000, None));
        assert!(!goal.is_met(1000, Some((630, 400))) && goal.is_met(1600, Some((630, 400))));
        assert!(died(634, 990, Some((630, 400))) && !died(632, 1300, Some((634, 990))));
        assert!(goal.is_met(1010, Some((634, 990))));
        assert!(!goal.is_better((Outcome::Finished, 632, 1000), None));
    }
}
