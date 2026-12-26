use std::fmt::Write;

use crate::files::numbers;
use crate::level::Level;
use crate::timer::Place;

pub const FRAMES_PER_SECOND: u32 = 60;
const TIME_PER_FRAME: u32 = 2;
const NEAR_THE_PIPE: u32 = 30;
const LONGEST: usize = 40_000;
const PAST_THE_START: i32 = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline(Vec<(u32, u32)>);

impl Timeline {
    pub fn add(&mut self, frame: u32, time: u32) {
        if self.0.last().is_some_and(|&(_, latest)| time < latest) {
            self.0.clear();
        }
        if self.0.last().is_none_or(|&(_, latest)| time > latest) {
            self.0.push((frame, time));
        }
    }

    pub fn start(&self) -> u32 {
        self.0.first().map_or(0, |&(frame, time)| frame.saturating_sub(time / TIME_PER_FRAME))
    }

    pub fn end(&self) -> u32 {
        self.0.last().map_or(0, |&(frame, _)| frame)
    }

    pub fn frame_of(&self, time: u32) -> u32 {
        let next = self.0.partition_point(|&(_, seen)| seen < time);
        self.0.get(next).map_or(self.end(), |&(frame, _)| frame)
    }

    pub fn time_at(&self, frame: u32) -> u32 {
        let next = self.0.partition_point(|&(seen, _)| seen <= frame);
        self.0[..next].last().map_or(0, |&(_, time)| time)
    }

    pub fn part_two(&self, run: &Level) -> Option<(u32, u32)> {
        let [first, second] = run.sections.as_slice() else { return None };
        let (left, arrived) = (first.path.last()?.time, second.path.first()?.time);
        let near = left.saturating_sub(NEAR_THE_PIPE)..=arrived + NEAR_THE_PIPE;
        let pairs = self.0.windows(2).filter(|pair| near.contains(&pair[0].1));
        pairs.max_by_key(|pair| pair[1].0 - pair[0].0).map(|pair| (pair[1].0, pair[0].1))
    }

    pub fn write(&self, place: Place) -> String {
        let mut text = place.write();
        for (frame, time) in &self.0 {
            let _ = writeln!(text, "{frame},{time}");
        }
        text
    }

    pub fn read(text: &str) -> Option<(Place, Self)> {
        let (place, beats) = text.split_once('\n')?;
        let beat = |line| numbers(line).map(|[frame, time]: [u32; 2]| (frame, time));
        let beats: Vec<(u32, u32)> = beats.lines().take(LONGEST).map(beat).collect::<Option<_>>()?;
        let is_steady = beats.is_sorted_by(|before, after| before.0 < after.0 && before.1 < after.1);
        (is_steady && !beats.is_empty()).then_some((Place::parse(place)?, Self(beats)))
    }
}

pub fn gaps(run: &Level, rival: &Level) -> Vec<(u32, i32)> {
    let mut gaps = Vec::new();
    for (ours, theirs) in run.sections.iter().zip(&rival.sections) {
        let mut furthest = theirs.mario_at(0).map_or(0, |(x, _)| x + PAST_THE_START);
        for (time, x) in ours.path.iter().filter_map(|step| Some((step.time, step.mario?.0))) {
            if x > furthest {
                furthest = x;
                gaps.extend(theirs.time_at(x).map(|best| (time, time as i32 - best as i32)));
            }
        }
    }
    gaps.retain(|&(time, _)| time < run.total);
    gaps.push((run.total, run.total as i32 - rival.total as i32));
    gaps
}

pub fn gap_at(gaps: &[(u32, i32)], time: u32) -> Option<i32> {
    let next = gaps.partition_point(|&(seen, _)| seen <= time);
    gaps[..next].last().map(|&(_, gap)| gap)
}

#[cfg(test)]
mod tests {
    use super::{Timeline, gap_at, gaps};
    use crate::level::{Level, Section, Step};
    use crate::timer::Place;

    const PIPE_FRAMES: u32 = 134;

    fn timeline_of(run: &Level) -> Timeline {
        let mut timeline = Timeline::default();
        for (index, section) in (0..).zip(&run.sections) {
            for step in &section.path {
                timeline.add(step.time / 2 + index * PIPE_FRAMES, step.time);
            }
        }
        timeline
    }

    fn run(pace: u32) -> Level {
        let path = |from: u32| {
            let step = |index: u32| Step { time: from + index * pace, camera: (0, 0), mario: Some((index as i32 * 10, 0)) };
            Section { path: (0..=100).map(step).collect(), ..Section::default() }
        };
        Level { total: 200 * pace + 2, sections: vec![path(0), path(100 * pace + 2)] }
    }

    #[test]
    fn the_clock_waits_in_the_pipe() {
        let run = run(4);
        let timeline = timeline_of(&run);
        assert_eq!((timeline.start(), timeline.time_at(100)), (0, 200));
        assert_eq!(timeline.part_two(&run), Some((201 + PIPE_FRAMES, 400)));
        assert_eq!(timeline.time_at(200 + PIPE_FRAMES / 2), 400);
        assert_eq!(
            (timeline.frame_of(200), timeline.frame_of(402), timeline.frame_of(9000)),
            (100, 201 + PIPE_FRAMES, timeline.end())
        );
    }

    #[test]
    fn a_new_attempt_starts_the_timeline_again() {
        let mut timeline = Timeline::default();
        for (frame, time) in [(10, 0), (11, 2), (12, 2), (50, 0), (54, 6)] {
            timeline.add(frame, time);
        }
        assert_eq!((timeline.start(), timeline.end()), (50, 54));
    }

    #[test]
    fn a_timeline_survives_saving() {
        let place = Place { left: 120.0, top: 0.5, wide: 2.8, tall: 2.4 };
        let timeline = timeline_of(&run(4));
        assert_eq!(Timeline::read(&timeline.write(place)), Some((place, timeline)));
        for text in ["", "1,1,2,2\n", "1,1,2,2\n5,5\n4,6\n", "1,1,2,2\nx\n"] {
            assert_eq!(Timeline::read(text), None);
        }
    }

    #[test]
    fn the_gap_grows_with_the_slower_run() {
        let gaps = gaps(&run(6), &run(4));
        assert_eq!(gap_at(&gaps, 0), None);
        assert_eq!(gap_at(&gaps, 300), Some(100));
        assert_eq!(gap_at(&gaps, 5000), Some(400));
    }
}
