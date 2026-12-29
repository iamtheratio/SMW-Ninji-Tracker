use std::fmt::Write;

use crate::level::{Level, SCREEN, Section, Step, is_leap};
use crate::scene::{Guide, View};
use crate::timeline::{SlowSpots, slow_spots};
use crate::timer::{self, Place, Row};

const KEPT_ENDS: usize = 40;
const PAST_THE_START: i32 = 16;
const BETWEEN_LOOKS: u32 = 40;
const JUST_STARTED: u32 = 60;
const BARELY_BACK: u32 = 50;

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
    picture: u64,
    run: Vec<Section>,
    spot: Option<Spot>,
    followed: Option<(usize, u32)>,
    moved_from: Option<(Spot, u32)>,
    furthest: i32,
    split: Option<u32>,
    ends: Vec<(usize, i32, i32)>,
    slow: SlowSpots,
    looked: u32,
    finds_slow_spots: bool,
}

impl Progress {
    pub fn new(level: Level) -> Self {
        let rival = level.run();
        let run = vec![Section::default(); rival.sections.len()];
        let colors = level.sections.iter().flat_map(|section| section.colors.as_flattened());
        let picture = colors.fold(0_u64, |sum, &color| (sum * 31 + u64::from(color)) % 1_000_003);
        let guides = level.sections.into_iter().map(Guide::new).collect();
        Self {
            guides,
            key: rival.key(),
            picture,
            rival,
            run,
            spot: None,
            followed: None,
            moved_from: None,
            furthest: 0,
            split: None,
            ends: Vec::new(),
            slow: SlowSpots::default(),
            looked: 0,
            finds_slow_spots: true,
        }
    }

    pub fn only_path(level: Level) -> Self {
        Self { finds_slow_spots: false, ..Self::new(level) }
    }

    pub fn compare(&mut self, rival: Level) {
        if rival.sections.len() == self.guides.len() {
            self.key = rival.key();
            self.rival = rival;
            self.slow = SlowSpots::default();
        }
    }

    pub fn finished(&self, total: u32) -> Option<Level> {
        Some(Level { total, sections: self.run.clone() }).filter(Level::is_whole_run)
    }

    pub fn ran(&self, total: u32) -> Option<Level> {
        let has_begun = self.spot.is_some() && self.run.iter().any(|section| !section.path.is_empty());
        has_begun.then(|| Level { total, sections: self.run.clone() })
    }

    pub fn spot(&self) -> Option<Spot> {
        self.spot
    }

    pub fn slow(&self) -> SlowSpots {
        self.slow
    }

    pub fn end(&mut self, is_shown: bool) -> Option<Spot> {
        let moved_from = self.moved_from.take();
        self.followed = None;
        let ended = self.spot.take().map(|spot| match moved_from {
            Some((before, back_at)) if spot.time < back_at + BARELY_BACK => before,
            _ => spot,
        });
        self.slow = SlowSpots::default();
        self.looked = 0;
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
        let is_entering = section > 0 && self.spot.is_none_or(|spot| spot.section != section);
        if is_entering && self.split == Some(time) {
            return;
        }
        let Some(guide) = self.guides.get_mut(section) else {
            return;
        };
        let mut gap = self.spot.and_then(|spot| spot.gap);
        let is_begun = |followed: Option<(usize, u32)>| followed.is_some_and(|(known, last)| known == section && last <= time);
        let is_followed = is_begun(self.followed.replace((section, time)));
        if !is_followed && !is_begun(self.spot.map(|spot| (spot.section, spot.time))) {
            guide.begin();
            self.moved_from = None;
            if section == 0 {
                gap = (time <= JUST_STARTED).then_some(0);
                self.slow = SlowSpots::default();
                self.looked = 0;
            }
            for old in &mut self.run[section..] {
                old.path.clear();
            }
            self.furthest = self.rival.sections[section].mario_at(0).map_or(0, |(x, _)| x + PAST_THE_START);
        }
        let Some((x, y)) = guide.follow(View::new(color, place), time) else {
            return;
        };
        let before = self.spot.filter(|spot| spot.section == section && spot.time <= time);
        if before.is_some_and(|spot| is_leap((spot.time, spot.x), (time, x))) {
            self.furthest = self.furthest.max(x + PAST_THE_START);
        }
        if let Some(before) = before.filter(|spot| spot.x - x > SCREEN) {
            self.moved_from = Some((before, time));
        }
        if x > self.furthest {
            self.furthest = x;
            gap = self.rival.sections[section].passed_at(x).map(|best| time as i32 - best as i32).or(gap);
        }
        self.run[section].path.push(Step { time, camera: guide.camera().unwrap_or_default(), mario: Some((x, y)) });
        self.spot = Some(Spot { section, x, y, time, gap });
        if self.finds_slow_spots && time >= self.looked + BETWEEN_LOOKS {
            self.looked = time;
            self.slow = slow_spots(&Level { total: time, sections: self.run.clone() }, &self.rival);
        }
    }

    pub fn script(&self) -> String {
        let mut text = format!("at({{\"level\":{},\"picture\":{},\"spot\":", self.key, self.picture);
        let _ = match self.spot {
            Some(Spot { section, x, y, time, gap }) => {
                let gap = gap.map_or_else(|| "null".to_owned(), |gap| gap.to_string());
                write!(text, "{{\"section\":{section},\"x\":{x},\"y\":{y},\"time\":{time},\"gap\":{gap}}}")
            }
            None => write!(text, "null"),
        };
        let ends: Vec<String> = self.ends.iter().map(|(section, x, y)| format!("[{section},{x},{y}]")).collect();
        let slow: Vec<String> = self.slow.iter().flatten().map(|spot| spot.script()).collect();
        let _ = write!(text, ",\"ends\":[{}],\"slow\":[{}]}});", ends.join(","), slow.join(","));
        text + "\n"
    }
}
