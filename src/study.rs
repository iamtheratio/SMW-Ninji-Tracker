use crate::attempts::{Outcome, Watcher};
use crate::level::Level;
use crate::proof::CUT_OFF;
use crate::scene::{Builder, View};
use crate::timer::{self, Place, Row};

const LONGEST_RUN: u32 = 18_000;

pub struct Study {
    watcher: Watcher,
    builders: [Option<Box<Builder>>; 2],
    latest: Option<u32>,
    best: Option<Level>,
    wanted: Option<u32>,
    furthest: Option<u32>,
    lacks_part_one: bool,
    is_too_long: bool,
}

impl Study {
    pub fn new(place: Option<Place>) -> Self {
        Self::with(Watcher::allowing_late_starts(place))
    }

    pub fn looking_for(place: Option<Place>, wanted: Option<u32>) -> Self {
        Self { wanted, ..Self::new(place) }
    }

    pub fn live(place: Option<Place>) -> Self {
        Self::with(Watcher::knowing(place))
    }

    pub fn take_best(&mut self) -> Option<Level> {
        self.best.take()
    }

    fn with(watcher: Watcher) -> Self {
        Self {
            watcher,
            builders: [None, None],
            latest: None,
            best: None,
            wanted: None,
            furthest: None,
            lacks_part_one: false,
            is_too_long: false,
        }
    }

    pub fn feed(&mut self, gray: &[u8], color: &[u8]) {
        let ending = self.watcher.feed(gray);
        if let Some(ending) = ending {
            let is_wanted = self.wanted.is_none_or(|wanted| ending.time == wanted);
            let faster = self.best.as_ref().is_none_or(|best| ending.time < best.total);
            if ending.outcome == Outcome::Finished && faster && is_wanted {
                let sections: Vec<_> = self.builders.iter().flatten().filter_map(|builder| builder.finish()).collect();
                if sections.len() == 2 {
                    self.best = Some(Level { total: ending.time, sections });
                } else {
                    self.lacks_part_one = true;
                }
            }
            self.builders = [None, None];
            self.latest = None;
        }
        let running = self.watcher.running();
        if self.latest.is_some_and(|latest| running.is_none_or(|time| time < latest)) {
            self.builders = [None, None];
            self.latest = None;
        }
        let (Some(time), Some(place)) = (running, self.watcher.place()) else {
            return;
        };
        if self.latest.is_some_and(|latest| time <= latest) || timer::read(gray, place, Row::Total) != Some(time) {
            return;
        }
        if time > LONGEST_RUN {
            self.is_too_long = true;
            self.builders = [None, None];
            return;
        }
        self.latest = Some(time);
        self.furthest = self.furthest.max(Some(time));
        let second = timer::split(gray, place, time).is_some();
        let builder = self.builders[usize::from(second)].get_or_insert_default();
        builder.add(time, View::new(color, place));
    }

    pub fn running(&self) -> Option<u32> {
        self.watcher.running()
    }

    pub fn best_time(&self) -> Option<u32> {
        self.best.as_ref().map(|level| level.total)
    }

    pub fn place(&self) -> Option<Place> {
        self.watcher.place()
    }

    pub fn finish(self) -> Result<Level, String> {
        match (self.best, self.furthest) {
            (Some(level), _) => Ok(level),
            (None, _) if self.watcher.is_unproven() => Err(CUT_OFF.to_owned()),
            (None, _) if self.is_too_long => {
                Err(format!("That recording has a run longer than {}. Pick one with a faster run.", timer::clock(LONGEST_RUN)))
            }
            (None, _) if self.lacks_part_one => {
                Err("Part 1 is missing from that recording. Pick one that shows the whole run.".to_owned())
            }
            (None, Some(time)) => Err(format!(
                "The longest run in that recording stops at {} with no final time. Pick one that shows the final time.",
                timer::clock(time)
            )),
            (None, None) => {
                Err("The Ninji clock was not found in that recording. Pick one that shows the whole game.".to_owned())
            }
        }
    }
}
