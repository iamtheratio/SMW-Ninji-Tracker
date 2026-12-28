use crate::timer::{self, Place, Row, SHORTEST_PART};

const SEARCH_EVERY: u64 = 300;
const LOST_AFTER: u64 = 180;
const START_BELOW: u32 = 100;
const STEADY: u32 = 3;
const LONGEST_STEP: u32 = 12;
const JUMP_STEADY: u32 = 30;
const JUMP_PROGRESS: u32 = 20;
const SPLIT_EVERY: u64 = 8;
const FASTEST_PER_FRAME: u64 = 4;
const FORWARD_ALLOWANCE: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Failed,
    Finished,
}

impl Outcome {
    pub fn counts(self, time: u32, shortest: u32) -> bool {
        self == Self::Finished || time >= shortest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    pub outcome: Outcome,
    pub frame: u64,
    pub time: u32,
    pub part_one: Option<u32>,
}

#[derive(Default)]
pub struct Watcher {
    places: Vec<Place>,
    place: Option<Place>,
    frame: u64,
    last_clear: u64,
    next_search: u64,
    previous: Option<u32>,
    steady: u32,
    best_so_far: Option<u32>,
    finish_frames: u32,
    split: Option<u32>,
    split_seen: u32,
    last_progress: u64,
    streak_start: u32,
    jumped: bool,
    late_starts: bool,
}

impl Watcher {
    pub fn knowing(place: Option<Place>) -> Self {
        Self { places: place.into_iter().collect(), ..Self::default() }
    }

    pub fn allowing_late_starts(place: Option<Place>) -> Self {
        Self { late_starts: true, ..Self::knowing(place) }
    }

    pub fn place(&self) -> Option<Place> {
        self.place
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn running(&self) -> Option<u32> {
        self.best_so_far
    }

    pub fn timer_lost(&self) -> bool {
        self.place.is_none() || self.frame - self.last_clear > LOST_AFTER
    }

    fn look_for_timer(&mut self, picture: &[u8]) {
        let known = self.places.iter().find(|&&place| timer::read(picture, place, Row::Total).is_some());
        if let Some(&place) = known {
            self.place = Some(timer::on_total(picture, place));
        } else if self.frame >= self.next_search {
            self.next_search = self.frame + SEARCH_EVERY;
            if let Some(place) = timer::find(picture) {
                self.places.push(place);
                self.place = Some(place);
            }
        }
    }

    fn is_jump(&self, value: u32) -> bool {
        let Some(time) = self.best_so_far else {
            return value >= START_BELOW;
        };
        let allowed = (self.frame - self.last_progress) * FASTEST_PER_FRAME + FORWARD_ALLOWANCE;
        value + LONGEST_STEP < time || u64::from(value) > u64::from(time) + allowed
    }

    fn start(&mut self, value: u32) {
        self.best_so_far = Some(value);
        self.last_progress = self.frame;
        self.finish_frames = 0;
        self.split = None;
        self.split_seen = 0;
        self.jumped = false;
    }

    fn is_steady(&mut self, value: u32) -> bool {
        let follows = self.previous.is_some_and(|before| (before..=before + LONGEST_STEP).contains(&value));
        if follows {
            self.steady = self.steady.saturating_add(1);
        } else {
            self.steady = 1;
            self.streak_start = value;
            self.jumped = self.is_jump(value);
        }
        self.previous = Some(value);
        self.steady >= STEADY
    }

    pub fn part_one(&self) -> Option<u32> {
        self.split.filter(|_| self.split_seen >= STEADY)
    }

    fn watch_split(&mut self, picture: &[u8], place: Place, total: u32) {
        if self.part_one().is_some() || !self.frame.is_multiple_of(SPLIT_EVERY) {
            return;
        }
        let split = timer::split(picture, place, total);
        self.split_seen = if split == self.split { self.split_seen + 1 } else { 1 };
        self.split = split;
    }

    fn finished(&mut self, picture: &[u8], place: Place, total: u32) -> Option<u32> {
        let expected = self.part_one().and_then(|part_one| total.checked_sub(part_one)).filter(|&time| time >= SHORTEST_PART);
        let part_two = timer::read_nearby(picture, place, Row::PartTwo)
            .filter(|&time| time < total)
            .or_else(|| expected.filter(|&time| timer::shows(picture, place, Row::PartTwo, time)))?;
        self.finish_frames += 1;
        (self.finish_frames == STEADY).then_some(part_two)
    }

    pub fn feed(&mut self, picture: &[u8]) -> Option<Ending> {
        self.frame += 1;
        if self.timer_lost() {
            self.look_for_timer(picture);
        }
        let place = self.place?;
        let Some(value) = timer::read(picture, place, Row::Total) else {
            self.previous = None;
            return None;
        };
        self.last_clear = self.frame;
        if !self.is_steady(value) {
            return None;
        }
        let part_one = self.part_one();
        let failed = |time, frame| Some(Ending { outcome: Outcome::Failed, frame, time, part_one });
        match self.best_so_far {
            Some(time) if value < START_BELOW && time > value + LONGEST_STEP => {
                self.start(value);
                failed(time, self.frame)
            }
            None if value < START_BELOW || self.late_starts => {
                self.start(value);
                None
            }
            unfinished if self.jumped => {
                if self.steady < JUMP_STEADY || value < self.streak_start + JUMP_PROGRESS {
                    return None;
                }
                self.best_so_far = None;
                unfinished.and_then(|time| failed(time, self.frame))
            }
            Some(time) if value >= time => {
                self.best_so_far = Some(value);
                self.last_progress = self.frame;
                self.watch_split(picture, place, value);
                if value != time {
                    self.finish_frames = 0;
                    return None;
                }
                let part_one = Some(value - self.finished(picture, place, value)?);
                self.best_so_far = None;
                Some(Ending { outcome: Outcome::Finished, frame: self.frame, time: value, part_one })
            }
            _ => None,
        }
    }
}
