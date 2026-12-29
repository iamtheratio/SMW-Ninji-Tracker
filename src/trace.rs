use std::ops::RangeInclusive;

use crate::level::{Level, SCREEN, Section, Step};

const JUMP: u32 = 24;
const HIDDEN: u32 = 24;
const STILL: u32 = 12;
const FARTHEST: u32 = 600;
const NEAR: u32 = 120;

const MARGIN: i32 = 48;
const INSIDE: i32 = 4;
const OUTLINE: RangeInclusive<i32> = 5..=18;
const DARK_PERCENT: u32 = 45;
const BRIGHT: u8 = 150;
const ALONG: i32 = 5;
const SAME: u32 = 12;
const SAME_TINT: u32 = 40;
const SHORTEST_PIPE: i32 = 4;
const PIPE_WIDTH: i32 = 16;
const OFF_CENTER: i32 = 12;
const BEFORE_THE_PIPE: i32 = 40;
const CORNER: i32 = 30;
const BETWEEN_POINTS: i32 = 4;
const SENT_BACK: i32 = 64;

pub type Point = (i32, i32);
pub type Lines = Vec<Vec<Point>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    pub tries: Vec<Lines>,
    pub deaths: Vec<Point>,
    pub retried_at: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    time: u32,
    at: Point,
}

fn apart(a: Point, b: Point) -> u32 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

fn pieces(path: &[Step]) -> Vec<Vec<Seen>> {
    let seen: Vec<Seen> = path.iter().filter_map(|step| Some(Seen { time: step.time, at: step.mario? })).collect();
    let all: Vec<&[Seen]> = seen.chunk_by(|before, after| apart(before.at, after.at) <= JUMP).collect();
    let stands_still = |piece: &[Seen]| piece.iter().all(|seen| apart(seen.at, piece[0].at) <= STILL);
    let is_kept = |index: usize| index == 0 || index + 1 == all.len() || !stands_still(all[index]);
    all.iter().enumerate().filter(|&(index, _)| is_kept(index)).map(|(_, piece)| piece.to_vec()).collect()
}

fn hidden_since(piece: &[Seen]) -> Option<Seen> {
    let last = piece.last()?;
    piece.iter().rev().take_while(|seen| seen.at == last.at).last().copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pipe {
    is_across: bool,
    center: i32,
    from: i32,
    to: i32,
    tint: [u32; 3],
}

impl Pipe {
    fn split(self, (x, y): Point) -> (i32, i32) {
        if self.is_across { (x, y) } else { (y, x) }
    }

    fn join(self, along: i32) -> Point {
        if self.is_across { (along, self.center) } else { (self.center, along) }
    }

    fn is_beside(self, other: Self) -> bool {
        let overlaps = self.from <= other.to && other.from <= self.to;
        self.is_across == other.is_across && overlaps && (self.center - other.center).abs() < PIPE_WIDTH / 2
    }

    fn opens_near(self, place: Point) -> bool {
        let (along, beside) = self.split(place);
        let away = (along - self.from).abs().min((along - self.to).abs());
        away <= BEFORE_THE_PIPE && (beside - self.center).abs() <= OFF_CENTER
    }

    fn matches(self, other: Self) -> bool {
        self.tint.iter().zip(other.tint).all(|(one, other)| one.abs_diff(other) <= SAME_TINT)
    }

    fn meets(self, other: Self) -> bool {
        let ends = |pipe: Self| [pipe.join(pipe.from), pipe.join(pipe.to)];
        let near = |one: Point| ends(other).into_iter().any(|end| apart(one, end) <= CORNER as u32);
        let is_in_line = self.is_across != other.is_across || (self.center - other.center).abs() < PIPE_WIDTH / 2;
        is_in_line && self.matches(other) && ends(self).into_iter().any(near)
    }

    fn corner(self, other: Self) -> Option<Point> {
        (self.is_across != other.is_across).then(|| self.join(other.center))
    }
}

fn color(map: &Section, (x, y): Point) -> Option<[u8; 3]> {
    let is_inside = x >= 0 && y >= 0 && x < map.width as i32 && y < map.height as i32;
    is_inside.then(|| map.colors.get(y as usize * map.width + x as usize).copied()).flatten()
}

fn is_center(map: &Section, (x, y): Point, is_across: bool) -> bool {
    let look = |along: i32, beside: i32| color(map, if is_across { (x + along, y + beside) } else { (x + beside, y + along) });
    let light = |color: [u8; 3]| color.into_iter().max().unwrap_or(0);
    let (mut changed, mut darkest, mut brightest) = (0, u8::MAX, 0);
    for beside in -INSIDE..=INSIDE {
        let [Some(here), Some(before), Some(after)] = [0, -ALONG, ALONG].map(|along| look(along, beside)) else {
            return false;
        };
        (darkest, brightest) = (darkest.min(light(here)), brightest.max(light(here)));
        let change = |other: [u8; 3]| here.iter().zip(other).map(|(a, b)| u32::from(a.abs_diff(b))).max().unwrap_or(0);
        changed += change(before).min(change(after));
    }
    let is_dark = |light: u8| u32::from(light) * 100 <= u32::from(brightest) * DARK_PERCENT;
    if changed > SAME * (2 * INSIDE as u32 + 1) || brightest < BRIGHT || is_dark(darkest) {
        return false;
    }
    let outline = |side: i32| OUTLINE.into_iter().find(|beside| look(0, side * beside).is_none_or(|color| is_dark(light(color))));
    outline(-1).zip(outline(1)).is_some_and(|(one, other)| one.abs_diff(other) <= 1)
}

fn tint(map: &Section, places: impl Iterator<Item = Point>) -> [u32; 3] {
    let (mut sum, mut count) = ([0; 3], 0);
    for color in places.filter_map(|place| color(map, place)) {
        count += 1;
        for (sum, part) in sum.iter_mut().zip(color) {
            *sum += u32::from(part);
        }
    }
    sum.map(|sum| sum / count.max(1))
}

fn pipes_between(map: &Section, from: Point, to: Point) -> Vec<Pipe> {
    let across = from.0.min(to.0) - MARGIN..=from.0.max(to.0) + MARGIN;
    let down = from.1.min(to.1) - MARGIN..=from.1.max(to.1) + MARGIN;
    let mut found = Vec::new();
    for (is_across, along, beside) in [(true, &across, &down), (false, &down, &across)] {
        for center in beside.clone() {
            let beside = |along: i32, center: i32| if is_across { (along, center) } else { (center, along) };
            let place = |along: i32| beside(along, center);
            let centers: Vec<i32> = along.clone().filter(|&along| is_center(map, place(along), is_across)).collect();
            for run in centers.chunk_by(|before, after| after - before <= ALONG) {
                let (from, to) = (run[0], run[run.len() - 1]);
                if to - from >= SHORTEST_PIPE {
                    let inside = (from..=to).flat_map(|along| (-INSIDE..=INSIDE).map(move |away| beside(along, center + away)));
                    found.push(Pipe { is_across, center, from, to, tint: tint(map, inside) });
                }
            }
        }
    }
    found.sort_by_key(|pipe| pipe.from - pipe.to);
    let mut pipes: Vec<Pipe> = Vec::new();
    for pipe in found {
        if !pipes.iter().any(|&longer| longer.is_beside(pipe)) {
            pipes.push(pipe);
        }
    }
    pipes
}

fn linked(pipes: &[Pipe], from: Point, to: Point) -> Option<Vec<Pipe>> {
    let mut came_from: Vec<Option<Option<usize>>> = pipes.iter().map(|pipe| pipe.opens_near(from).then_some(None)).collect();
    let mut waiting: Vec<usize> = (0..pipes.len()).filter(|&index| came_from[index].is_some()).collect();
    let mut next = 0;
    while let Some(&index) = waiting.get(next) {
        next += 1;
        if pipes[index].opens_near(to) {
            let earlier = |&index: &usize| came_from[index].flatten();
            let mut chain: Vec<Pipe> = std::iter::successors(Some(index), earlier).map(|index| pipes[index]).collect();
            chain.reverse();
            return Some(chain);
        }
        for other in 0..pipes.len() {
            if came_from[other].is_none() && pipes[index].meets(pipes[other]) {
                came_from[other] = Some(Some(index));
                waiting.push(other);
            }
        }
    }
    None
}

fn through_pipes(map: &Section, from: Point, to: Point) -> Option<Vec<Point>> {
    if apart(from, to) > FARTHEST {
        return None;
    }
    let chain = linked(&pipes_between(map, from, to), from, to)?;
    let (first, last) = (chain.first()?, chain.last()?);
    let corners = chain.windows(2).filter_map(|pair| pair[0].corner(pair[1]));
    let (enter, leave) = (first.join(first.split(from).0), last.join(last.split(to).0));
    let turns: Vec<Point> = [from, enter].into_iter().chain(corners).chain([leave, to]).collect();
    let line = |pair: &[Point]| {
        let ((x, y), (across, down)) = (pair[0], (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1));
        let steps = (across.abs().max(down.abs()) / BETWEEN_POINTS).max(1);
        (0..steps).map(move |step| (x + across * step / steps, y + down * step / steps))
    };
    Some(turns.windows(2).flat_map(line).collect())
}

pub fn trace_run(map: &Level, run: &Level) -> Vec<Trace> {
    map.sections.iter().zip(&run.sections).map(|(map, run)| trace(map, &run.path)).collect()
}

fn later(before: &[Step], after: &[Step]) -> u32 {
    let start = |path: &[Step]| path.iter().find_map(|step| Some((step.time, step.mario?.0)));
    let Some((before_start, after_start)) = start(before).zip(start(after)) else { return 0 };
    let both = before_start.1.max(after_start.1);
    let passed = |path: &[Step]| Section { path: path.to_vec(), ..Section::default() }.time_at(both);
    let (before, after) = passed(before).zip(passed(after)).unwrap_or((before_start.0, after_start.0));
    after.saturating_sub(before)
}

pub fn without_deaths(run: &Level, traces: &[Trace]) -> (Level, u32) {
    let (mut kept, mut lost) = (run.run(), 0);
    for (section, trace) in kept.sections.iter_mut().zip(traces) {
        for &retried_at in &trace.retried_at {
            let retry = section.path.split_off(section.path.partition_point(|step| step.time < retried_at));
            lost += later(&section.path, &retry);
            section.path = retry;
        }
        section.path.iter_mut().for_each(|step| step.time = step.time.saturating_sub(lost));
    }
    kept.total = run.total.saturating_sub(lost);
    (kept, lost)
}

fn goes_back(path: &[Step]) -> bool {
    let mut seen = path.iter().filter_map(|step| step.mario).map(|(x, _)| x);
    let mut before = seen.next().unwrap_or_default();
    seen.any(|x| std::mem::replace(&mut before, x) - x > SENT_BACK)
}

pub fn last_tries(map: &Level, run: &Level) -> Level {
    if run.sections.iter().any(|section| goes_back(&section.path)) {
        without_deaths(run, &trace_run(map, run)).0
    } else {
        run.run()
    }
}

fn is_retry(map: &Section, before: Point, after: Point) -> bool {
    let start = map.path.iter().find_map(|step| step.mario).map_or(0, |(x, _)| x);
    before.0 - after.0 > SENT_BACK && after.0 <= start + SCREEN
}

pub fn trace(map: &Section, path: &[Step]) -> Trace {
    let mut tries = vec![Lines::new()];
    let (mut deaths, mut retried_at) = (Vec::new(), Vec::new());
    let mut before: Option<Seen> = None;
    for piece in pieces(path) {
        let (first, points) = (piece[0], piece.iter().map(|seen| seen.at));
        let hidden = before.filter(|before| first.time.saturating_sub(before.time) >= HIDDEN);
        let route = hidden.and_then(|before| through_pipes(map, before.at, first.at));
        let is_near = before.is_some_and(|before| apart(before.at, first.at) <= NEAR);
        if let Some(before) = before.filter(|before| route.is_none() && is_retry(map, before.at, first.at)) {
            deaths.push(before.at);
            retried_at.push(first.time);
            tries.push(Lines::new());
        }
        let Some(lines) = tries.last_mut() else { continue };
        match lines.last_mut().filter(|_| is_near || route.is_some()) {
            Some(line) => {
                line.extend(route.into_iter().flatten());
                line.extend(points);
            }
            None => lines.push(points.collect()),
        }
        before = hidden_since(&piece);
    }
    Trace { tries, deaths, retried_at }
}

#[cfg(test)]
mod tests {
    use super::{Point, last_tries, trace, trace_run, without_deaths};
    use crate::level::{Level, Section, Step};

    const SKY: [u8; 3] = [60, 60, 90];
    const SHADES: [u8; 14] = [10, 90, 130, 180, 230, 250, 240, 220, 200, 190, 180, 170, 160, 10];

    fn map() -> Section {
        let (width, height) = (200_usize, 160_usize);
        let mut colors = vec![SKY; width * height];
        for (beside, &shade) in SHADES.iter().enumerate() {
            let green = [shade / 5, shade, shade / 5];
            for along in 60..100 {
                colors[(40 + beside) * width + along] = green;
            }
            for along in 54..120 {
                colors[along * width + 100 + beside] = green;
            }
        }
        for y in 40..54 {
            colors[y * width + 100..y * width + 114].fill([240, 200, 20]);
        }
        Section { width, height, colors, ..Section::default() }
    }

    fn path(places: &[(u32, Point)]) -> Vec<Step> {
        places.iter().map(|&(time, at)| Step { time, camera: (0, 0), mario: Some(at) }).collect()
    }

    #[test]
    fn a_hidden_run_goes_straight_through_the_pipe() {
        let run = path(&[(0, (30, 46)), (4, (42, 46)), (8, (52, 46)), (60, (52, 46)), (64, (107, 130)), (68, (110, 138))]);
        let lines = trace(&map(), &run).tries.concat();
        assert_eq!(lines.len(), 1);
        let is_straight = |pair: &[Point]| pair[0].0.abs_diff(pair[1].0) <= 1 || pair[0].1.abs_diff(pair[1].1) <= 1;
        let hidden: Vec<Point> = lines[0].iter().copied().filter(|&(x, y)| x > 52 && y < 130).collect();
        assert!(hidden.windows(2).all(is_straight), "{hidden:?}");
        assert!(hidden.iter().any(|&(x, y)| x.abs_diff(106) <= 1 && y.abs_diff(46) <= 1), "{hidden:?}");
    }

    #[test]
    fn a_block_taken_for_mario_inside_a_pipe_is_left_out() {
        let block = (150, 100);
        let run = path(&[(0, (42, 46)), (4, (52, 46)), (40, block), (44, block), (80, (107, 130)), (84, (110, 138))]);
        assert!(trace(&map(), &run).tries.iter().flatten().flatten().all(|&place| place != block));
    }

    #[test]
    fn a_death_starts_a_new_try() {
        let run = path(&[(0, (190, 20)), (4, (196, 20)), (30, (10, 150)), (34, (16, 150))]);
        let trace = trace(&map(), &run);
        assert_eq!((trace.tries.len(), trace.deaths), (2, vec![(196, 20)]));
    }

    #[test]
    fn time_lost_to_deaths_is_taken_out() {
        let walk = |from: u32| (0..10).map(move |step| (from + step * 4, (10 + step as i32 * 18, 20)));
        let places: Vec<_> = walk(100).chain(walk(200)).chain(walk(350)).collect();
        let section = |path| Section { path, ..map() };
        let run =
            Level { total: 500, sections: vec![section(path(&places)), section(path(&[(400, (20, 20)), (404, (30, 20))]))] };
        let (kept, lost) = without_deaths(&run, &trace_run(&run, &run));
        assert_eq!(last_tries(&run, &run), kept);
        assert_eq!((lost, kept.total), (250, 250));
        assert_eq!(
            kept.sections[0].path.iter().map(|step| step.time).collect::<Vec<_>>(),
            (100..140).step_by(4).collect::<Vec<_>>()
        );
        assert_eq!(kept.sections[1].path[0].time, 150);
    }

    #[test]
    fn losing_mario_for_a_moment_is_not_a_death() {
        for next in [(196, 150), (90, 20), (150, 20)] {
            let before = if next.0 == 150 { (196, 20) } else { (100, 20) };
            let trace = trace(&map(), &path(&[(0, before), (4, before), (8, next), (12, next)]));
            assert_eq!((trace.tries.len(), trace.deaths.len()), (1, 0), "{next:?}");
        }
    }
}
