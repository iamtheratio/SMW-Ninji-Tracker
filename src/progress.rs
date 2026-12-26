use std::fmt::Write;

use crate::level::{Level, SCREEN, Section, Step};
use crate::scene::{Guide, View};
use crate::timer::{self, Place, Row};

const KEPT_ENDS: usize = 40;
const PAST_THE_START: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub section: usize,
    pub x: i32,
    pub y: i32,
    pub time: u32,
    pub gap: Option<i32>,
}

impl Spot {
    pub fn screen(&self) -> i32 {
        self.x / SCREEN + 1
    }

    pub fn line(&self) -> String {
        let Self { section, x, y, time, gap } = self;
        format!("spot,{section},{x},{y},{time},{}", gap.map_or_else(String::new, |gap| gap.to_string()))
    }

    pub fn read(line: &str) -> Option<Self> {
        let parts: Vec<&str> = line.strip_prefix("spot,")?.split(',').collect();
        let &[section, x, y, time, gap] = parts.as_slice() else {
            return None;
        };
        let gap = if gap.is_empty() { None } else { Some(gap.parse().ok()?) };
        Some(Self { section: section.parse().ok()?, x: x.parse().ok()?, y: y.parse().ok()?, time: time.parse().ok()?, gap })
    }
}

pub struct Progress {
    guides: Vec<Guide>,
    rival: Level,
    key: u64,
    run: Vec<Section>,
    spot: Option<Spot>,
    furthest: i32,
    split: Option<u32>,
    ends: Vec<(usize, i32, i32)>,
}

impl Progress {
    pub fn new(level: Level) -> Self {
        let rival = level.run();
        let run = vec![Section::default(); rival.sections.len()];
        let guides = level.sections.into_iter().map(Guide::new).collect();
        Self { guides, key: rival.key(), rival, run, spot: None, furthest: 0, split: None, ends: Vec::new() }
    }

    pub fn compare(&mut self, rival: Level) {
        if rival.sections.len() == self.guides.len() {
            self.key = rival.key();
            self.rival = rival;
        }
    }

    pub fn finished(&self, total: u32) -> Option<Level> {
        Some(Level { total, sections: self.run.clone() }).filter(Level::is_whole_run)
    }

    pub fn spot(&self) -> Option<Spot> {
        self.spot
    }

    pub fn end(&mut self, is_shown: bool) -> Option<Spot> {
        let ended = self.spot.take();
        if let Some(Spot { section, x, y, .. }) = ended.filter(|_| is_shown) {
            self.ends.push((section, x, y));
            self.ends.drain(..self.ends.len().saturating_sub(KEPT_ENDS));
        }
        ended
    }

    pub fn follow(&mut self, gray: &[u8], color: &[u8], place: Place, time: u32) {
        if timer::read(gray, place, Row::Total) != Some(time) {
            return;
        }
        let part_two = self.spot.is_some_and(|spot| spot.section > 0 && spot.time <= time) || {
            let before = std::mem::replace(&mut self.split, timer::split(gray, place, time));
            before.is_some() && before == self.split
        };
        let section = usize::from(part_two).min(self.guides.len().saturating_sub(1));
        let Some(guide) = self.guides.get_mut(section) else {
            return;
        };
        if self.spot.is_none_or(|spot| spot.section != section || spot.time > time) {
            guide.begin();
            for old in &mut self.run[section..] {
                old.path.clear();
            }
            self.furthest = self.rival.sections[section].mario_at(0).map_or(0, |(x, _)| x + PAST_THE_START);
        }
        let Some((x, y)) = guide.follow(View::new(color, place), time) else {
            return;
        };
        let mut gap = self.spot.and_then(|spot| spot.gap);
        if x > self.furthest {
            self.furthest = x;
            gap = self.rival.sections[section].time_at(x).map(|best| time as i32 - best as i32).or(gap);
        }
        self.run[section].path.push(Step { time, camera: guide.camera().unwrap_or_default(), mario: Some((x, y)) });
        self.spot = Some(Spot { section, x, y, time, gap });
    }

    pub fn script(&self) -> String {
        let mut text = format!("at({{\"level\":{},\"spot\":", self.key);
        let _ = match self.spot {
            Some(Spot { section, x, y, time, gap }) => {
                let gap = gap.map_or_else(|| "null".to_owned(), |gap| gap.to_string());
                write!(text, "{{\"section\":{section},\"x\":{x},\"y\":{y},\"time\":{time},\"gap\":{gap}}}")
            }
            None => write!(text, "null"),
        };
        let ends: Vec<String> = self.ends.iter().map(|(section, x, y)| format!("[{section},{x},{y}]")).collect();
        let _ = write!(text, ",\"ends\":[{}]}});", ends.join(","));
        text + "\n"
    }
}
