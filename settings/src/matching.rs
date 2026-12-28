use std::ops::Range;

use ninji_tracker::attempts::Outcome;
use ninji_tracker::control::Found;

const SAME_MOMENT: i64 = 15;
const ADDED_WITHIN: i64 = 60;
const SAME_TIME: u32 = 10;
const EXACT_TIME: u32 = 2;
const SPREAD: i64 = 8;
const SURE_MATCHES: usize = 4;
const SURE_STRETCH: usize = 6;
const MOST_MISSED: usize = 3;
const FAR_FROM_GUESS: u64 = 12 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub id: i64,
    pub outcome: Outcome,
    pub time: Option<u32>,
    pub part_one: Option<u32>,
    pub unix: i64,
    pub removed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    New,
    Known,
    Untimed(i64),
}

fn is_same(known: &Known, found: &Found, apart: u32) -> bool {
    let same_time = known.time.zip(found.ended.time).is_some_and(|(ours, theirs)| ours.abs_diff(theirs) <= apart);
    known.outcome == found.ended.outcome && same_time
}

fn between(known: &[Known], from: i64, to: i64) -> Range<usize> {
    known.partition_point(|known| known.unix < from)..known.partition_point(|known| known.unix <= to)
}

fn moment(start: i64, found: &Found) -> i64 {
    start + i64::from(found.second)
}

fn sure_part(lined: Vec<usize>, unplaced: usize) -> Vec<usize> {
    if lined.len() >= SURE_MATCHES && lined.len() * 2 >= unplaced {
        return lined;
    }
    let stretches = lined.chunk_by(|before, after| after - before <= MOST_MISSED);
    stretches.max_by_key(|stretch| stretch.len()).filter(|stretch| stretch.len() >= SURE_STRETCH).unwrap_or_default().to_vec()
}

fn longest_part(known: &[Known], found: &[Found], unplaced: &[usize]) -> Option<(i64, Vec<usize>)> {
    let starts_of = |&index: &usize| {
        let same = known.iter().filter(move |known| is_same(known, &found[index], EXACT_TIME));
        same.map(move |known| (known.unix - i64::from(found[index].second), index))
    };
    let mut starts: Vec<(i64, usize)> = unplaced.iter().flat_map(starts_of).collect();
    starts.sort_unstable();
    let (mut best, mut end) = ((0, Vec::new()), 0);
    for (begin, &(start, _)) in starts.iter().enumerate() {
        end += starts[end..].iter().take_while(|other| other.0 - start <= SPREAD).count();
        if end - begin < SURE_MATCHES {
            continue;
        }
        let mut lined: Vec<usize> = starts[begin..end].iter().map(|&(_, index)| index).collect();
        lined.sort_unstable();
        lined.dedup();
        let part = sure_part(lined, unplaced.len());
        if part.len() > best.1.len() {
            best = (starts[(begin + end) / 2].0, part);
        }
    }
    Some(best).filter(|(_, part)| !part.is_empty())
}

fn likeliest(known: &[Known], found: &[Found], guesses: &[i64]) -> Option<i64> {
    let finishes = found.iter().filter(|found| found.ended.finish().is_some() && found.ended.part_one.is_some());
    let same_finish = finishes.flat_map(|found| {
        let same = known.iter().filter(|known| is_same(known, found, 0) && known.part_one == found.ended.part_one);
        same.map(|known| known.unix - i64::from(found.second))
    });
    let is_near = |start: &i64| guesses.iter().any(|guess| guess.abs_diff(*start) <= FAR_FROM_GUESS);
    let matches = |start: i64| {
        let is_known = |found: &&Found| {
            let at = moment(start, found);
            known[between(known, at - SAME_MOMENT, at + SAME_MOMENT)].iter().any(|known| is_same(known, found, SAME_TIME))
        };
        found.iter().filter(is_known).count()
    };
    let starts = guesses.iter().copied().chain(same_finish.filter(is_near));
    starts.map(|start| (matches(start), start)).reduce(|best, next| if next.0 > best.0 { next } else { best }).map(|best| best.1)
}

pub fn line_up(known: &[Known], found: &[Found], guesses: &[i64]) -> Vec<Option<i64>> {
    let mut starts = vec![None; found.len()];
    let mut unplaced: Vec<usize> = (0..found.len()).collect();
    while let Some((start, part)) = longest_part(known, found, &unplaced) {
        part.iter().for_each(|&index| starts[index] = Some(start));
        unplaced.retain(|&index| starts[index].is_none());
    }
    let placed: Vec<(usize, i64)> =
        starts.iter().enumerate().filter_map(|(index, start)| start.map(|start| (index, start))).collect();
    let guess = if placed.is_empty() { likeliest(known, found, guesses) } else { None };
    for index in unplaced {
        starts[index] = placed.iter().min_by_key(|(other, _)| other.abs_diff(index)).map(|&(_, start)| start).or(guess);
    }
    starts
}

pub fn matched(known: &[Known], found: &[Found], starts: &[Option<i64>]) -> Vec<Match> {
    let mut used = vec![false; known.len()];
    let mut matches = vec![Match::New; found.len()];
    for apart in [Some(EXACT_TIME), Some(SAME_TIME), None] {
        for (index, found) in found.iter().enumerate().filter(|&(index, _)| starts[index].is_some()) {
            if matches[index] != Match::New {
                continue;
            }
            let at = moment(starts[index].unwrap_or_default(), found);
            let latest = if apart.is_some() { SAME_MOMENT } else { ADDED_WITHIN };
            let fits = |&place: &usize| {
                let known = &known[place];
                let is_untimed = known.time.is_none() && !known.removed && known.outcome == found.ended.outcome;
                !used[place] && apart.map_or(is_untimed, |apart| is_same(known, found, apart))
            };
            let near = between(known, at - SAME_MOMENT, at + latest);
            if let Some(place) = near.filter(fits).min_by_key(|&place| known[place].unix.abs_diff(at)) {
                used[place] = true;
                matches[index] = if apart.is_some() { Match::Known } else { Match::Untimed(known[place].id) };
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use ninji_tracker::control::Ended;

    use super::*;

    const START: i64 = 1_798_300_000;

    fn found(second: u32, time: u32) -> Found {
        let outcome = if time > 2900 { Outcome::Finished } else { Outcome::Failed };
        Found { second, path: None, ended: Ended { outcome, time: Some(time), part_one: None, reached: None } }
    }

    fn many(count: u32) -> Vec<Found> {
        (0..count).map(|index| found(index * 25, 200 + index * 737 % 1300 * 2)).collect()
    }

    fn known(found: &Found, start: i64) -> Known {
        let Ended { outcome, time, part_one, .. } = found.ended;
        Known { id: 7, outcome, time, part_one, unix: moment(start, found) + 1, removed: false }
    }

    fn check(known: &[Known], found: &[Found], guesses: &[i64]) -> Vec<Match> {
        matched(known, found, &line_up(known, found, guesses))
    }

    fn new(matches: &[Match]) -> usize {
        matches.iter().filter(|&&matched| matched == Match::New).count()
    }

    #[test]
    fn a_recording_with_the_wrong_date_is_lined_up_with_known_attempts() {
        let found = [(20, 1184), (55, 742), (100, 2966), (130, 918), (170, 2960)].map(|(second, time)| found(second, time));
        let known: Vec<Known> = found[..4].iter().map(|found| known(found, START)).collect();
        let matches = check(&known, &found, &[START - 900_000]);
        assert_eq!(matches, [Match::Known, Match::Known, Match::Known, Match::Known, Match::New]);
        assert_eq!(new(&check(&known[..3], &found, &[START - 900_000])), 5);
    }

    #[test]
    fn a_recording_can_start_long_before_the_app_did() {
        let found = many(100);
        let known: Vec<Known> = found[60..].iter().map(|found| known(found, START)).collect();
        let matches = check(&known, &found, &[START - 900_000]);
        assert_eq!((new(&matches[..60]), new(&matches[60..])), (60, 0));
    }

    #[test]
    fn a_paused_recording_is_lined_up_on_both_sides() {
        let found = many(50);
        let before = found[..30].iter().map(|found| known(found, START));
        let known: Vec<Known> = before.chain(found[30..].iter().map(|found| known(found, START + 300))).collect();
        assert_eq!(new(&check(&known, &found, &[START])), 0);
    }

    #[test]
    fn the_start_that_fits_known_attempts_is_used() {
        let clip = [found(110, 2966)];
        let known = [known(&clip[0], START - 120)];
        assert_eq!(check(&known, &clip, &[START]), [Match::New]);
        assert_eq!(check(&known, &clip, &[START, START - 120]), [Match::Known]);
        let mut finish = clip;
        finish[0].ended.part_one = Some(1370);
        let same_finish = [Known { part_one: Some(1370), ..known[0] }];
        assert_eq!(check(&same_finish, &finish, &[START]), [Match::Known]);
        assert_eq!(check(&same_finish, &finish, &[START + 90_000]), [Match::New]);
    }

    #[test]
    fn each_known_attempt_is_matched_once() {
        let resets = [found(10, 306), found(15, 302)];
        let only = [known(&resets[1], START)];
        assert_eq!(check(&only, &resets, &[START]), [Match::New, Match::Known]);
        assert_eq!(check(&only, &[found(80, 302)], &[START]), [Match::New]);
    }

    #[test]
    fn removed_attempts_stay_removed_and_missing_times_are_filled_in() {
        let finish = [found(40, 2986)];
        let saved = known(&finish[0], START);
        assert_eq!(check(&[Known { removed: true, ..saved }], &finish, &[START]), [Match::Known]);
        let untimed = Known { id: 12, time: None, unix: saved.unix + 20, ..saved };
        assert_eq!(check(&[untimed], &finish, &[START]), [Match::Untimed(12)]);
        assert_eq!(check(&[Known { removed: true, ..untimed }], &finish, &[START]), [Match::New]);
    }
}
