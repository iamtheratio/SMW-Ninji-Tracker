use std::fmt::Write;

use crate::files::numbers;
use crate::level::{Level, SCREEN, Section, is_leap};
use crate::timer::Place;

pub const FRAMES_PER_SECOND: u32 = 60;
const TIME_PER_FRAME: u32 = 2;
const FIRST_TICKS: usize = 30;
const LONG_PAUSE: u32 = 60;
const NEAR_THE_PIPE: u32 = 30;
const LONGEST: usize = 40_000;
const PAST_THE_START: i32 = 16;
const BETWEEN_CHECKS: usize = 4;
const WIDEST_SPOT: i32 = 64;
const WIDTH_PER_POINT: i32 = 8;
const HALF_OF_MARIO: i32 = 8;
const LEAST_LOSS: i32 = 10;
const WOBBLE: i32 = 2;

const MOMENT: u32 = 16;
const BARELY_MOVED: i32 = 8;
const TURNED_BACK: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Stopped,
    TurnedBack,
    Slower,
}

impl Why {
    const ALL: [Self; 3] = [Self::Stopped, Self::TurnedBack, Self::Slower];

    pub const fn text(self) -> &'static str {
        match self {
            Self::Stopped => "Stopped",
            Self::TurnedBack => "Turned Back",
            Self::Slower => "Slower",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlowSpot {
    pub section: usize,
    pub from: i32,
    pub to: i32,
    pub loss: i32,
    pub why: Why,
}

pub type SlowSpots = [Option<SlowSpot>; 3];

impl SlowSpot {
    pub fn middle(&self) -> i32 {
        (self.from + self.to) / 2
    }

    pub fn screen(&self) -> i32 {
        self.middle() / SCREEN + 1
    }

    pub fn script(&self) -> String {
        let Self { section, from, to, loss, why } = self;
        format!("{{\"section\":{section},\"from\":{from},\"to\":{to},\"loss\":{loss},\"why\":\"{}\"}}", why.text())
    }

    pub fn is_near(&self, other: &Self) -> bool {
        self.section == other.section && self.from < other.to && other.from < self.to
    }
}

pub fn write_spots(spots: &SlowSpots) -> String {
    let one = |SlowSpot { section, from, to, loss, why }: &SlowSpot| format!("{section},{from},{to},{loss},{}", *why as usize);
    spots.iter().flatten().map(one).collect::<Vec<_>>().join(";")
}

pub fn read_spots(text: &str) -> Option<SlowSpots> {
    let mut spots = SlowSpots::default();
    for (index, part) in text.split(';').filter(|part| !part.is_empty()).enumerate() {
        let [section, from, to, loss, why]: [i32; 5] = numbers(part)?;
        let (section, why) = (usize::try_from(section).ok()?, *Why::ALL.get(usize::try_from(why).ok()?)?);
        *spots.get_mut(index)? = Some(SlowSpot { section, from, to, loss, why });
    }
    Some(spots)
}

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
        let zero = |&(frame, time): &(u32, u32)| frame.saturating_sub(time / TIME_PER_FRAME);
        let running = self.0.iter().filter(|&&(_, time)| time > 0).take(FIRST_TICKS).map(zero).min();
        running.or_else(|| self.0.first().map(zero)).unwrap_or(0)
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

    fn pause_after(&self, origin: u32) -> Option<[(u32, u32); 2]> {
        let later = self.0.windows(2).filter(|pair| pair[1].0 > origin);
        later.map(|pair| [pair[0], pair[1]]).find(|[before, after]| after.0 - before.0 >= LONG_PAUSE)
    }

    pub fn hold_after(&self, origin: u32) -> u32 {
        self.pause_after(origin).map_or(0, |[before, after]| after.0 - before.0 - 1)
    }

    pub fn steps_after(&self, origin: u32, hold: u32) -> u32 {
        let last = self.0.last().map_or(0, |&(_, time)| time);
        let ticks = last.saturating_sub(self.time_at(origin)) / TIME_PER_FRAME;
        ticks + if self.pause_after(origin).is_some() { hold } else { 0 }
    }

    pub fn frame_after(&self, origin: u32, steps: u32, hold: u32) -> u32 {
        let from = self.time_at(origin);
        let mut ticks = steps;
        if let Some([before, after]) = self.pause_after(origin) {
            let until = before.1.saturating_sub(from) / TIME_PER_FRAME;
            if (until + 1..=until + hold).contains(&steps) {
                return (before.0 + steps - until).min(after.0 - 1);
            }
            ticks -= if steps > until { hold } else { 0 };
        }
        let clock = from + ticks * TIME_PER_FRAME;
        let next = self.0.partition_point(|&(_, seen)| seen <= clock);
        let Some(&(frame, time)) = self.0[..next].last() else { return origin };
        let past = if next == self.0.len() { (clock - time) / TIME_PER_FRAME } else { 0 };
        (frame + past).max(origin)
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

pub fn gaps(run: &Level, rival: &Level, both_finished: bool) -> Vec<(u32, i32)> {
    let mut gaps = Vec::new();
    for (ours, theirs) in run.sections.iter().zip(&rival.sections) {
        let mut furthest = theirs.mario_at(0).map_or(0, |(x, _)| x + PAST_THE_START);
        let mut before = None;
        for (time, x) in ours.path.iter().filter_map(|step| Some((step.time, step.mario?.0))) {
            if before.replace((time, x)).is_some_and(|before| is_leap(before, (time, x))) {
                furthest = furthest.max(x + PAST_THE_START);
            }
            if x > furthest {
                furthest = x;
                gaps.extend(theirs.passed_at(x).map(|best| (time, time as i32 - best as i32)));
            }
        }
    }
    gaps.retain(|&(time, _)| time < run.total);
    if both_finished {
        gaps.push((run.total, run.total as i32 - rival.total as i32));
    }
    gaps
}

fn shared_gaps(ours: &Section, theirs: &Section) -> Vec<(i32, i32)> {
    let end = ours.path.iter().filter_map(|step| step.mario).map(|(x, _)| x).max().unwrap_or(0);
    let gap = |x| Some((x, ours.passed_at(x)? as i32 - theirs.passed_at(x)? as i32));
    (0..=end).step_by(BETWEEN_CHECKS).filter_map(gap).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub x: i32,
    pub gap: i32,
    pub is_settled: bool,
}

pub fn settle(gaps: &[(i32, i32)], is_over: bool, closing: Option<i32>) -> Vec<Pace> {
    let reach = gaps.iter().map(|&(x, _)| x).max().unwrap_or(0);
    let mut kept = gaps.first().map_or(0, |&(_, gap)| gap);
    let mut paces = Vec::with_capacity(gaps.len());
    for (index, &(x, gap)) in gaps.iter().enumerate() {
        let is_open = reach - x < SCREEN;
        let ahead = gaps[index..].iter().take_while(|&&(later, _)| later - x <= SCREEN).map(|&(_, gap)| gap);
        let lowest = ahead.chain(closing.filter(|_| is_open)).min().unwrap_or(gap);
        let pace = if gap <= kept {
            kept = gap;
            Pace { x, gap, is_settled: true }
        } else if is_open && !is_over && lowest > kept {
            Pace { x, gap, is_settled: gap <= kept + WOBBLE }
        } else {
            kept = kept.max(lowest);
            Pace { x, gap: kept, is_settled: true }
        };
        paces.push(pace);
    }
    paces
}

fn time_lost_standing(section: &Section, from: i32, to: i32) -> (i32, i32) {
    let places: Vec<(u32, i32)> = section.path.iter().filter_map(|step| Some((step.time, step.mario?.0))).collect();
    let first = places.iter().position(|&(_, x)| x >= from).unwrap_or(0);
    let last = places.iter().rposition(|&(_, x)| x <= to).unwrap_or(0);
    let inside = places.get(first..=last).unwrap_or_default();
    let (mut standing, mut back, mut furthest) = (0, 0, from);
    for (index, &(time, x)) in inside.iter().enumerate() {
        furthest = furthest.max(x);
        back = back.max(furthest - x);
        let soon = inside[index + 1..].iter().take_while(|&&(later, _)| later <= time + MOMENT).last();
        if let (Some(&(next, _)), Some(&(_, ahead))) = (inside.get(index + 1), soon)
            && ahead - x < BARELY_MOVED
        {
            standing += next.saturating_sub(time) as i32;
        }
    }
    (standing, back)
}

fn why(ours: &Section, theirs: &Section, (from, to): (i32, i32), loss: i32) -> Why {
    let ((standing, back), (usual_standing, usual_back)) =
        (time_lost_standing(ours, from, to), time_lost_standing(theirs, from, to));
    if back - usual_back >= TURNED_BACK {
        Why::TurnedBack
    } else if (standing - usual_standing) * 5 >= loss * 2 {
        Why::Stopped
    } else {
        Why::Slower
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Running,
    Failed,
    Finished,
}

pub fn paces(run: &Level, rival: &Level, stage: Stage) -> Vec<Vec<Pace>> {
    let latest = run.sections.iter().rposition(|section| !section.path.is_empty()).unwrap_or(0);
    let of = |(section, (ours, theirs)): (usize, (&Section, &Section))| {
        let closing = (stage == Stage::Finished && section == latest).then(|| run.total as i32 - rival.total as i32);
        settle(&shared_gaps(ours, theirs), stage != Stage::Running || section < latest, closing)
    };
    run.sections.iter().zip(&rival.sections).enumerate().map(of).collect()
}

fn spots_of(run: &Level, rival: &Level, stage: Stage, most: usize) -> Vec<SlowSpot> {
    spots_in(&paces(run, rival, stage), run, rival, most)
}

pub fn spots_in(paces: &[Vec<Pace>], run: &Level, rival: &Level, most: usize) -> Vec<SlowSpot> {
    let mut found: Vec<(i32, SlowSpot)> = Vec::new();
    for (section, paces) in paces.iter().enumerate() {
        let gaps: Vec<(i32, i32)> = paces.iter().filter(|pace| pace.is_settled).map(|pace| (pace.x, pace.gap)).collect();
        for (index, &(from, before)) in gaps.iter().enumerate() {
            let near = |&(place, &(to, _)): &(usize, &(i32, i32))| place == 0 || to - from <= WIDEST_SPOT;
            for (_, &(to, after)) in gaps[index + 1..].iter().enumerate().take_while(near) {
                let loss = after - before;
                if loss >= LEAST_LOSS {
                    found.push((loss - (to - from) / WIDTH_PER_POINT, SlowSpot { section, from, to, loss, why: Why::Slower }));
                }
            }
        }
    }
    found.sort_by_key(|&(score, _)| -score);
    let mut spots = Vec::new();
    while let Some(&(_, spot)) = found.first().filter(|_| spots.len() < most) {
        found.retain(|(_, other)| other.section != spot.section || other.from >= spot.to || other.to <= spot.from);
        let SlowSpot { section, from, to, loss, .. } = spot;
        let why = why(&run.sections[section], &rival.sections[section], (from, to), loss);
        spots.push(SlowSpot { from: from - HALF_OF_MARIO, to: to + HALF_OF_MARIO, why, ..spot });
    }
    spots
}

pub fn slow_spots(run: &Level, rival: &Level) -> SlowSpots {
    let mut spots = SlowSpots::default();
    for (place, spot) in spots.iter_mut().zip(spots_of(run, rival, Stage::Running, SlowSpots::default().len())) {
        *place = Some(spot);
    }
    spots
}

pub fn worst(run: &Level, rival: &Level) -> Option<SlowSpot> {
    spots_of(run, rival, Stage::Finished, 1).into_iter().next()
}

pub fn gap_at(gaps: &[(u32, i32)], time: u32) -> Option<i32> {
    let next = gaps.partition_point(|&(seen, _)| seen <= time);
    gaps[..next].last().map(|&(_, gap)| gap)
}

#[cfg(test)]
mod tests {
    use super::{SlowSpot, Timeline, Why, gap_at, gaps, read_spots, settle, slow_spots, worst, write_spots};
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
    fn runs_line_up_when_the_clock_starts_ticking() {
        let line_of = |beats: &[(u32, u32)]| {
            let mut timeline = Timeline::default();
            beats.iter().for_each(|&(frame, time)| timeline.add(frame, time));
            timeline
        };
        let short_wait = line_of(&[(100, 0), (103, 2), (104, 4), (105, 6), (106, 8)]);
        let long_wait = line_of(&[(200, 0), (204, 2), (205, 4), (206, 6), (207, 8)]);
        let uneven = line_of(&[(300, 0), (304, 4), (305, 6), (307, 10), (308, 12)]);
        assert_eq!([&short_wait, &long_wait, &uneven].map(Timeline::start), [102, 203, 302]);
        for step in 0..5 {
            let time = |timeline: &Timeline| timeline.time_at(timeline.start() + step);
            assert_eq!(time(&short_wait), step * 2);
            assert_eq!(time(&long_wait), step * 2);
            assert!(time(&uneven) <= step * 2 && time(&uneven) + 2 >= step * 2);
        }
        assert_eq!(line_of(&[(50, 0)]).start(), 50);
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
    fn runs_keep_the_same_clock_after_different_pipes() {
        let line_of = |pipe_at: u32, pause: u32| {
            let mut timeline = Timeline::default();
            (0..=pipe_at).for_each(|step| timeline.add(step, step * 2));
            (pipe_at + 1..400).for_each(|step| timeline.add(step + pause, step * 2));
            timeline
        };
        let (early, late) = (line_of(100, 130), line_of(120, 134));
        let hold = early.hold_after(0).max(late.hold_after(0));
        let clock = |timeline: &Timeline, steps| timeline.time_at(timeline.frame_after(0, steps, hold));
        assert_eq!((early.hold_after(0), late.hold_after(0)), (130, 134));
        assert_eq!((clock(&early, 100), clock(&late, 100)), (200, 200));
        assert_eq!((clock(&early, 180), clock(&late, 180)), (200, 240));
        for steps in 255..=early.steps_after(0, hold) {
            assert_eq!(clock(&early, steps), clock(&late, steps));
        }
        assert_eq!(early.frame_after(0, early.steps_after(0, hold), hold), early.end());
    }

    #[test]
    fn a_new_attempt_starts_the_timeline_again() {
        let mut timeline = Timeline::default();
        for (frame, time) in [(10, 0), (11, 2), (12, 2), (50, 0), (54, 6)] {
            timeline.add(frame, time);
        }
        assert_eq!((timeline.start(), timeline.end()), (51, 54));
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

    fn climb(places: &[(u32, i32)]) -> Level {
        let path = places.iter().map(|&(time, x)| Step { time, camera: (0, 0), mario: Some((x, 0)) }).collect();
        Level { total: places.last().unwrap().0, sections: vec![Section { path, ..Section::default() }] }
    }

    #[test]
    fn swinging_out_early_in_a_climb_is_not_a_gap() {
        let rival = climb(&[(0, 0), (10, 40), (20, 80), (30, 60), (60, 60), (70, 80), (80, 120), (90, 160)]);
        let ours = climb(&[(0, 0), (10, 40), (20, 60), (60, 60), (70, 80), (80, 120), (90, 160)]);
        assert!(gaps(&ours, &rival, true).iter().all(|&(_, gap)| gap == 0));
        assert_eq!(worst(&ours, &rival), None);
    }

    #[test]
    fn a_leap_no_run_can_make_is_not_a_gap() {
        let rival: Vec<(u32, i32)> = (0..=100).map(|step| (step * 4, step as i32 * 4)).collect();
        let in_a_pipe = |&(time, x): &(u32, i32)| (time, if (40..140).contains(&time) { 125 } else { x });
        let ours: Vec<(u32, i32)> = rival.iter().map(in_a_pipe).collect();
        let (ours, rival) = (climb(&ours), climb(&rival));
        assert!(gaps(&ours, &rival, true).iter().all(|&(_, gap)| gap == 0));
        assert_eq!(worst(&ours, &rival), None);
    }

    #[test]
    fn the_worst_spot_is_where_the_time_went() {
        let steady: Vec<(u32, i32)> = (0..=100).map(|step| (step * 4, step as i32 * 10)).collect();
        let stopped = |&(time, x): &(u32, i32)| (time + if x > 500 { 60 } else { 0 }, x);
        let ours: Vec<(u32, i32)> = steady.iter().map(stopped).collect();
        let Some(SlowSpot { section: 0, from, to, loss: 60, why: Why::Slower }) = worst(&climb(&ours), &climb(&steady)) else {
            panic!("the stop was not found");
        };
        assert!(from <= 500 && to >= 510 && to - from < 60);
        assert_eq!(worst(&climb(&steady), &climb(&ours)), None);
    }

    #[test]
    fn the_worst_spot_says_why() {
        let steady: Vec<(u32, i32)> = (0..=100).map(|step| (step * 4, step as i32 * 10)).collect();
        let held = |places: &[i32]| -> Vec<(u32, i32)> {
            let before = steady.iter().copied().filter(|&(_, x)| x <= 500);
            let waiting = places.iter().zip(1..).map(|(&x, step)| (200 + step * 4, x));
            let late = places.len() as u32 * 4;
            let after = steady.iter().filter(|&&(_, x)| x > 500).map(|&(time, x)| (time + late, x));
            before.chain(waiting).chain(after).collect()
        };
        let reason = |places: &[i32]| worst(&climb(&held(places)), &climb(&steady)).map(|worst| worst.why);
        assert_eq!(reason(&[500; 15]), Some(Why::Stopped));
        assert_eq!(reason(&[490, 480, 470, 460, 470, 480, 490, 500]), Some(Why::TurnedBack));
    }

    #[test]
    fn time_won_back_soon_is_not_lost() {
        let steady: Vec<(u32, i32)> = (0..=100).map(|step| (step * 4, step as i32 * 10)).collect();
        let trick = |&(time, x): &(u32, i32)| match x {
            ..=500 => (time, x),
            501..=600 => (time + 40 - (x as u32 - 500) * 11 / 25, x),
            _ => (time - 4, x),
        };
        let ours: Vec<(u32, i32)> = steady.iter().map(trick).collect();
        assert_eq!(slow_spots(&climb(&ours), &climb(&steady)), [None; 3]);
        assert_eq!(slow_spots(&climb(&ours[..54]), &climb(&steady)), [None; 3]);
        assert_eq!(worst(&climb(&ours), &climb(&steady)), None);
    }

    #[test]
    fn a_loss_waits_a_screen_before_it_counts() {
        let begun = [(0, 0), (100, 0), (120, 30), (200, 30)];
        let settled = |gaps: &[(i32, i32)], is_over, closing| -> Vec<(i32, bool)> {
            settle(gaps, is_over, closing).iter().map(|pace| (pace.gap, pace.is_settled)).collect()
        };
        assert_eq!(settled(&begun, false, None), [(0, true), (0, true), (30, false), (30, false)]);
        assert_eq!(settled(&begun, true, None), [(0, true), (0, true), (30, true), (30, true)]);
        assert_eq!(settled(&begun, true, Some(-4)), [(0, true); 4]);
        let just_won_back = [(0, 0), (100, 0), (120, 30), (200, 0)];
        assert_eq!(settled(&just_won_back, false, None), [(0, true); 4]);
        let won_back = [(0, 0), (100, 0), (120, 30), (200, -5), (400, -5)];
        assert_eq!(settled(&won_back, false, None), [(0, true), (0, true), (0, true), (-5, true), (-5, true)]);
    }

    #[test]
    fn every_slow_spot_of_an_unfinished_run_is_found() {
        let steady: Vec<(u32, i32)> = (0..=100).map(|step| (step * 4, step as i32 * 10)).collect();
        let late = |&(time, x): &(u32, i32)| {
            (
                time + if x > 600 {
                    90
                } else if x > 200 {
                    40
                } else {
                    0
                },
                x,
            )
        };
        let ours: Vec<(u32, i32)> = steady.iter().take(90).map(late).collect();
        let spots = slow_spots(&climb(&ours), &climb(&steady));
        assert_eq!(spots.map(|spot| spot.map(|spot| spot.loss)), [Some(50), Some(40), None]);
        assert_eq!(read_spots(&write_spots(&spots)), Some(spots));
        assert_eq!(read_spots(""), Some([None; 3]));
        for text in ["1,2,3", "0,1,2,3,9", "0,1,2,3,0;0,1,2,3,0;0,1,2,3,0;0,1,2,3,0"] {
            assert_eq!(read_spots(text), None);
        }
    }

    #[test]
    fn the_gap_grows_with_the_slower_run() {
        let died = gaps(&run(6), &run(4), false);
        assert!(died.iter().all(|&(time, _)| time < run(6).total));
        let gaps = gaps(&run(6), &run(4), true);
        assert_eq!(gap_at(&gaps, 0), None);
        assert_eq!(gap_at(&gaps, 300), Some(100));
        assert_eq!(gap_at(&gaps, 5000), Some(400));
    }
}
