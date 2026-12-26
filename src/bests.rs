use crate::files::numbers;
use crate::timer::{self, Place, SHORTEST_PART};

pub type GameBests = [u32; 4];
pub type Bests = [Option<u32>; 4];

pub const PART_ONE: usize = 0;
pub const PART_TWO: usize = 1;
pub const SUM_OF_BEST: usize = 2;
pub const FULL_RUN: usize = 3;

const CHECK_EVERY: u32 = 30;
const SURE_AFTER: u32 = 3;

pub fn checked(bests: GameBests) -> Option<GameBests> {
    let [part_one, part_two, sum, full] = bests;
    let real = part_one >= SHORTEST_PART && part_two >= SHORTEST_PART;
    (real && part_one.checked_add(part_two) == Some(sum) && full >= sum).then_some(bests)
}

pub fn write(bests: GameBests) -> String {
    bests.map(|time| time.to_string()).join(",")
}

pub fn parse(text: &str) -> Option<GameBests> {
    checked(numbers(text)?)
}

fn faster(some: Bests, others: Bests) -> Bests {
    std::array::from_fn(|index| [some[index], others[index]].into_iter().flatten().min())
}

fn sum(bests: Bests) -> Option<u32> {
    bests[PART_ONE].zip(bests[PART_TWO]).map(|(part_one, part_two)| part_one + part_two)
}

pub fn known(game: Option<GameBests>, tracked: Bests, typed: Bests) -> Bests {
    game.map_or_else(
        || {
            let mut bests = faster(tracked, typed);
            bests[SUM_OF_BEST] = sum(bests);
            bests
        },
        |times| times.map(Some),
    )
}

pub fn absorb(game: GameBests, beaten: Bests) -> GameBests {
    let least = |index: usize| beaten[index].map_or(game[index], |time| time.min(game[index]));
    let (part_one, part_two) = (least(PART_ONE), least(PART_TWO));
    let sum = part_one + part_two;
    [part_one, part_two, sum, least(FULL_RUN).max(sum)]
}

#[derive(Default)]
pub struct Reader {
    frames: u32,
    seen: Option<GameBests>,
    times: u32,
    corner: Option<(Place, Place)>,
}

impl Reader {
    fn read(&mut self, frame: &[u8], place: Place) -> Option<GameBests> {
        let remembered = self.corner.filter(|&(clock, _)| clock == place);
        remembered.and_then(|(_, corner)| timer::corner_times(frame, corner)).or_else(|| {
            let corner = timer::corner(frame, place)?;
            self.corner = Some((place, corner));
            timer::corner_times(frame, corner)
        })
    }

    pub fn look_again(&mut self) {
        self.times = 0;
    }

    pub fn feed(&mut self, frame: &[u8], place: Place) -> Option<GameBests> {
        self.frames = (self.frames + 1) % CHECK_EVERY;
        if self.frames != 0 {
            return None;
        }
        let bests = self.read(frame, place).and_then(checked)?;
        self.times = if self.seen == Some(bests) { self.times.saturating_add(1) } else { 1 };
        self.seen = Some(bests);
        (self.times == SURE_AFTER).then_some(bests)
    }
}

#[derive(Default)]
pub struct Records {
    run: u32,
    hits: [Option<(u32, u32)>; 4],
}

impl Records {
    pub fn shown(&self, known: Bests) -> Bests {
        faster(known, self.hits.map(|hit| hit.map(|(_, time)| time)))
    }

    pub fn golden(&self) -> [bool; 4] {
        self.hits.map(|hit| hit.is_some())
    }

    fn time(&mut self, index: usize, time: u32, known: Bests) {
        if self.shown(known)[index].is_some_and(|best| time < best) {
            self.hits[index] = Some((self.run, time));
        }
    }

    fn sum(&mut self, known: Bests) {
        if let Some(sum) = sum(self.shown(known)) {
            self.time(SUM_OF_BEST, sum, known);
        }
    }

    pub fn split(&mut self, part_one: u32, known: Bests) {
        self.time(PART_ONE, part_one, known);
        self.sum(known);
    }

    pub fn ended(&mut self, part_one: Option<u32>, finish: Option<u32>, known: Bests) -> Bests {
        if let Some(part_one) = part_one {
            self.split(part_one, known);
        }
        if let Some(total) = finish {
            if let Some(part_two) = part_one.and_then(|part_one| total.checked_sub(part_one)) {
                self.time(PART_TWO, part_two, known);
                self.sum(known);
            }
            self.time(FULL_RUN, total, known);
        }
        let old = self.hits.map(|hit| hit.filter(|&(run, _)| run != self.run).map(|(_, time)| time));
        for hit in &mut self.hits {
            *hit = hit.filter(|&(run, _)| run == self.run);
        }
        self.run += 1;
        old
    }

    pub fn game_shows(&mut self, bests: GameBests) {
        for (hit, best) in self.hits.iter_mut().zip(bests) {
            *hit = hit.filter(|&(_, time)| time == best);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Records, absorb, known};

    #[test]
    fn a_best_stays_gold_until_the_next_run_ends() {
        let known = [Some(1352), Some(1590), Some(2942), Some(2972)];
        let mut records = Records::default();
        records.split(1352, known);
        assert_eq!(records.golden(), [false; 4]);
        records.split(1350, known);
        assert_eq!(records.golden(), [true, false, true, false]);
        assert_eq!(records.shown(known), [Some(1350), Some(1590), Some(2940), Some(2972)]);
        records.ended(Some(1350), Some(2960), known);
        assert_eq!(records.golden(), [true, false, true, true]);
        records.game_shows([1350, 1590, 2940, 2960]);
        assert_eq!(records.golden(), [true, false, true, true]);
        let beaten = records.ended(None, None, known);
        assert_eq!(records.golden(), [false; 4]);
        assert_eq!(absorb([1352, 1590, 2942, 2972], beaten), [1350, 1590, 2940, 2960]);
    }

    #[test]
    fn the_game_knows_best() {
        let (tracked, typed) = ([Some(1400), None, None, Some(2986)], [Some(1500), Some(1600), None, Some(2980)]);
        assert_eq!(known(None, tracked, typed), [Some(1400), Some(1600), Some(3000), Some(2980)]);
        assert_eq!(known(None, tracked, [None; 4]), tracked);
        let game = [1352, 1590, 2942, 2972];
        assert_eq!(known(Some(game), [Some(1); 4], typed), game.map(Some));
    }

    #[test]
    fn a_new_level_or_a_first_time_is_not_gold() {
        let mut records = Records::default();
        records.ended(Some(1300), Some(2900), [None; 4]);
        assert_eq!(records.golden(), [false; 4]);
        records.split(1200, [Some(1300); 4]);
        records.game_shows([1500, 1500, 3000, 3100]);
        assert_eq!(records.golden(), [false; 4]);
    }
}
