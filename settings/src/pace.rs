use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use eframe::egui::{Align2, Color32, CursorIcon, Mesh, Painter, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::level::{Level, SCREEN};
use ninji_tracker::overlay::run_file;
use ninji_tracker::timeline::{Pace, SlowSpot, Stage, paces, spots_in};
use ninji_tracker::trace::last_tries;

use crate::Window;
use crate::compare::KnownLevel;
use crate::levels::LevelData;
use crate::map::{BEHIND, color, mark, rival, settled, start};
use crate::review::{signed, words};
use crate::runs::fastest;
use crate::theme::{CONTROL_LIT, INK, QUIET, SUNKEN, WHOLE, display};
use crate::words::say;

const LEAST_RANGE: i32 = 30;
const MOST_LABELS: usize = 3;
const MOST_SPOTS: usize = 5;
const RECENT: usize = 10;
const USUAL_STEP: i32 = 16;
const EDGE: f32 = 64.0;
const LEAST_CHART: f32 = 200.0;
const ICON: f32 = 34.0;
const ZOOM: f32 = 1.5;
const BETWEEN: f32 = 6.0;

pub type Line = Vec<(usize, Pace)>;

pub struct Ran {
    attempt: i64,
    level: u64,
    line: Line,
    spots: Vec<SlowSpot>,
    end: Option<(usize, (i32, i32))>,
    failed: bool,
    dragged: f32,
}

pub struct Habit {
    pub spot: SlowSpot,
    pub times: usize,
}

#[derive(Default)]
pub struct Usual {
    runs: Vec<i64>,
    level: u64,
    line: Vec<(usize, i32, i32)>,
    studied: HashMap<i64, (Line, Vec<SlowSpot>)>,
    pub habits: Vec<Habit>,
}

impl Usual {
    pub fn count(&self) -> usize {
        self.runs.len()
    }
}

fn middle(mut values: Vec<i32>) -> i32 {
    values.sort_unstable();
    values[values.len() / 2]
}

fn usual_line(lines: &[&Line]) -> Vec<(usize, i32, i32)> {
    let mut gaps: BTreeMap<(usize, i32), Vec<i32>> = BTreeMap::new();
    for &(section, pace) in lines.iter().copied().flatten().filter(|(_, pace)| pace.x % USUAL_STEP == 0) {
        gaps.entry((section, pace.x)).or_default().push(pace.gap);
    }
    let shared = gaps.into_iter().filter(|(_, gaps)| gaps.len() * 2 >= lines.len());
    shared.map(|((section, x), gaps)| (section, x, middle(gaps))).collect()
}

fn habits(spots: &[&Vec<SlowSpot>]) -> Vec<Habit> {
    let mut groups: Vec<Vec<(usize, SlowSpot)>> = Vec::new();
    for (run, spot) in spots.iter().enumerate().flat_map(|(run, spots)| spots.iter().map(move |&spot| (run, spot))) {
        match groups.iter_mut().find(|group| group[0].1.is_near(&spot)) {
            Some(group) if group.iter().any(|&(other, _)| other == run) => {}
            Some(group) => group.push((run, spot)),
            None => groups.push(vec![(run, spot)]),
        }
    }
    groups.sort_by_key(|group| -group.iter().map(|(_, spot)| spot.loss).sum::<i32>());
    let habit = |group: Vec<(usize, SlowSpot)>| {
        let loss = middle(group.iter().map(|(_, spot)| spot.loss).collect());
        let same = |spot: &SlowSpot| group.iter().filter(|(_, other)| other.why == spot.why).count();
        let why = group.iter().map(|(_, spot)| spot).max_by_key(|spot| same(spot)).map_or(group[0].1.why, |spot| spot.why);
        Habit { spot: SlowSpot { loss, why, ..group[0].1 }, times: group.len() }
    };
    groups.into_iter().filter(|group| group.len() > 1).take(MOST_SPOTS).map(habit).collect()
}

pub fn compared(run: &Level, rival: &Level, stage: Stage) -> (Line, Vec<SlowSpot>) {
    let paces = paces(run, rival, stage);
    let spots = spots_in(&paces, run, rival, MOST_SPOTS);
    let in_section = |(section, paces): (usize, Vec<Pace>)| paces.into_iter().map(move |pace| (section, pace));
    (paces.into_iter().enumerate().flat_map(in_section).collect(), spots)
}

fn tint(pace: &Pace) -> Color32 {
    if pace.is_settled { color(Some(pace.gap)) } else { QUIET }
}

struct Shown<'a> {
    line: Line,
    spots: Vec<SlowSpot>,
    here: Option<(usize, (i32, i32))>,
    time: Option<u32>,
    failed: bool,
    usual: &'a [(usize, i32, i32)],
}

struct Field<'a> {
    known: &'a KnownLevel,
    left: f32,
    scale: f32,
}

impl Field<'_> {
    fn across(&self, section: usize, x: i32) -> f32 {
        self.left + (start(&self.known.level, section) + x as f32) * self.scale
    }

    fn screens(&self, painter: &Painter, area: Rect, with_numbers: bool) {
        for (index, section) in self.known.level.sections.iter().enumerate() {
            for screen in section.screens() {
                let x = self.across(index, screen * SCREEN);
                if screen > 0 {
                    painter.vline(x, area.y_range(), Stroke::new(1.0, CONTROL_LIT.gamma_multiply(0.6)));
                } else if index > 0 {
                    painter.vline(x, area.y_range(), Stroke::new(2.0, QUIET));
                }
                if with_numbers {
                    words(painter, pos2(x + 6.0, area.top() + 3.0), Align2::LEFT_TOP, &(screen + 1).to_string());
                }
            }
        }
    }

    fn bands(&self, painter: &Painter, area: Rect, spots: &[SlowSpot]) {
        for spot in spots {
            let from = self.across(spot.section, spot.from);
            let to = self.across(spot.section, spot.to).max(from + 4.0);
            painter.rect_filled(Rect::from_x_y_ranges(from..=to, area.y_range()), 0.0, BEHIND.gamma_multiply(0.35));
        }
    }

    fn map(&self, painter: &Painter, area: Rect, shown: &Shown, icons: [Option<&eframe::egui::TextureHandle>; 2]) {
        for (index, (section, picture)) in self.known.level.sections.iter().zip(&self.known.pictures).enumerate() {
            let drawn = vec2(section.width as f32, section.height as f32) * self.scale;
            let at = pos2(self.across(index, 0), area.top());
            painter.image(picture.id(), Rect::from_min_size(at, drawn), WHOLE, Color32::WHITE);
        }
        self.screens(painter, area, true);
        self.bands(painter, area, &shown.spots);
        let place = |(section, (x, y)): (usize, (i32, i32))| pos2(self.across(section, x), area.top() + y as f32 * self.scale);
        if let Some(best) = shown.time.and_then(|time| rival(&self.known.level, time)) {
            mark(painter, icons[1], place(best), ICON, None);
        }
        if let Some(here) = shown.here {
            let gap = shown.line.last().map(|(_, pace)| pace.gap);
            mark(painter, icons[0], place(here), ICON, Some(if shown.failed { INK } else { color(gap) }));
        }
    }

    fn chart(&self, painter: &Painter, area: Rect, shown: &Shown) {
        painter.rect_filled(area, 0.0, SUNKEN);
        self.screens(painter, area, false);
        self.bands(painter, area, &shown.spots);
        let most = shown.line.iter().map(|(_, pace)| pace.gap.abs()).fold(LEAST_RANGE, i32::max);
        let down = |gap: i32| {
            let share = (gap as f32 / most as f32).clamp(-1.0, 1.0);
            area.center().y + share * (area.height() / 2.0 - EDGE)
        };
        let middle = down(0);
        let mut filled = Mesh::default();
        for pair in shown.line.windows(2) {
            let [from, to] = [pair[0], pair[1]].map(|(section, pace)| pos2(self.across(section, pace.x), down(pace.gap)));
            let tint = color(Some(pair[1].1.gap)).gamma_multiply(0.22);
            let first = filled.vertices.len() as u32;
            for corner in [from, to, pos2(to.x, middle), pos2(from.x, middle)] {
                filled.colored_vertex(corner, tint);
            }
            filled.add_triangle(first, first + 1, first + 2);
            filled.add_triangle(first, first + 2, first + 3);
        }
        painter.add(filled);
        let across = [pos2(area.left(), middle), pos2(area.right(), middle)];
        painter.extend(Shape::dashed_line(&across, Stroke::new(1.5, QUIET), 5.0, 4.0));
        for stretch in shown.usual.chunk_by(|before, after| before.0 == after.0) {
            let points = stretch.iter().map(|&(section, x, gap)| pos2(self.across(section, x), down(gap))).collect();
            painter.line(points, Stroke::new(2.0, QUIET));
        }
        let mut from = None;
        for stretch in shown.line.chunk_by(|(_, before), (_, after)| tint(before) == tint(after)) {
            let points = stretch.iter().map(|&(section, pace)| pos2(self.across(section, pace.x), down(pace.gap)));
            let points: Vec<_> = from.into_iter().chain(points).collect();
            from = points.last().copied();
            painter.line(points, Stroke::new(4.0, tint(&stretch[0].1)));
        }
        let mut written = self.head(painter, area, shown, down);
        self.labels(painter, area, &shown.spots, &mut written);
    }

    fn head(&self, painter: &Painter, area: Rect, shown: &Shown, down: impl Fn(i32) -> f32) -> Vec<Rect> {
        let Some(&(section, pace)) = shown.line.last() else { return Vec::new() };
        let at = pos2(self.across(section, pace.x), down(pace.gap));
        let tint = tint(&pace);
        painter.circle(at, 7.0, tint, Stroke::new(2.0, SUNKEN));
        let text = painter.layout_no_wrap(signed(pace.gap), display(34.0), tint);
        let spot = Align2::RIGHT_BOTTOM.anchor_size(area.right_bottom() - vec2(14.0, 4.0), text.size());
        painter.rect_filled(spot.expand2(vec2(8.0, 0.0)), 4.0, SUNKEN.gamma_multiply(0.85));
        painter.galley(spot.min, text, tint);
        vec![spot]
    }

    fn labels(&self, painter: &Painter, area: Rect, spots: &[SlowSpot], written: &mut Vec<Rect>) {
        let is_visible = |spot: &&SlowSpot| {
            self.across(spot.section, spot.to) > area.left() && self.across(spot.section, spot.from) < area.right()
        };
        for spot in spots.iter().take(MOST_LABELS).filter(is_visible) {
            let reason = format!("{} {}", signed(spot.loss), say(spot.why.text()));
            let text = painter.layout_no_wrap(reason, display(17.0), INK);
            let size = text.size();
            let center = self.across(spot.section, spot.middle());
            let x = (center - size.x / 2.0).clamp(area.left() + 6.0, (area.right() - size.x - 6.0).max(area.left() + 6.0));
            let mut place = Rect::from_min_size(pos2(x, area.top() + 8.0), size);
            while written.iter().any(|other| other.expand2(vec2(10.0, 0.0)).intersects(place)) && place.bottom() < area.bottom() {
                place = place.translate(vec2(0.0, size.y + 2.0));
            }
            written.push(place);
            painter.rect_filled(place.expand2(vec2(6.0, 1.0)), 4.0, SUNKEN.gamma_multiply(0.85));
            painter.galley(place.min, text, INK);
        }
    }
}

impl LevelData {
    pub fn forget_paces(&mut self) {
        self.ran = None;
        self.usual = Usual::default();
    }

    fn load_ran(&mut self, folder: &Path, viewable: &HashSet<i64>, chosen: Option<i64>) {
        let Some(known) = &self.level else {
            self.ran = None;
            return;
        };
        let latest = self.attempts.iter().rev().find(|attempt| viewable.contains(&attempt.id));
        let Some(attempt) = latest else {
            self.ran = None;
            return;
        };
        let level = known.level.key();
        if self.ran.as_ref().is_some_and(|ran| ran.attempt == attempt.id && ran.level == level) {
            return;
        }
        let failed = attempt.outcome == Outcome::Failed;
        let stage = if failed { Stage::Failed } else { Stage::Finished };
        let run = Level::load(&run_file(folder, attempt.id)).filter(|run| known.level.holds(run));
        let others: Vec<_> = self.runs.iter().copied().filter(|&(other, _)| other != attempt.id).collect();
        let earlier = fastest(&others).filter(|_| chosen == Some(attempt.id));
        let mut raced = known.level.run();
        if let Some(earlier) = earlier.and_then(|earlier| Level::load(&run_file(folder, earlier))) {
            raced.follow_run(&earlier);
        }
        let (line, spots) = run
            .as_ref()
            .map(|run| compared(&last_tries(&known.level, run), &last_tries(&known.level, &raced), stage))
            .unwrap_or_default();
        self.ran = Some(Ran {
            attempt: attempt.id,
            level,
            line,
            spots,
            end: run.as_ref().and_then(Level::last_place),
            failed,
            dragged: 0.0,
        });
    }

    fn load_usual(&mut self, folder: &Path, chosen: Option<i64>) {
        let Some(known) = &self.level else {
            self.usual = Usual::default();
            return;
        };
        let recent = self.runs.iter().rev().map(|&(run, _)| run).filter(|&run| Some(run) != chosen);
        let (runs, level) = (recent.take(RECENT).collect::<Vec<_>>(), known.level.key());
        if self.usual.runs == runs && self.usual.level == level {
            return;
        }
        let mut earlier = std::mem::take(&mut self.usual);
        let mut again = |run: i64| earlier.studied.remove(&run).filter(|_| earlier.level == level);
        let rival = last_tries(&known.level, &known.level);
        let study = |run: i64| {
            let run = Level::load(&run_file(folder, run))?;
            Some(compared(&last_tries(&known.level, &run), &rival, Stage::Finished))
        };
        let studied: HashMap<_, _> = runs.iter().filter_map(|&run| Some((run, again(run).or_else(|| study(run))?))).collect();
        let (lines, spots): (Vec<_>, Vec<_>) =
            runs.iter().filter_map(|run| studied.get(run)).map(|(line, spots)| (line, spots)).unzip();
        self.usual = Usual { line: usual_line(&lines), habits: habits(&spots), runs, level, studied };
    }
}

impl Window {
    fn shown_pace(&self, known: &KnownLevel) -> Shown<'_> {
        let usual = &self.now.usual.line;
        if let Some(spot) = self.spot.filter(|spot| spot.section < known.level.sections.len()) {
            let line = settled(&self.line, known.level.sections.len(), false);
            let here = Some((spot.section, (spot.x, spot.y)));
            return Shown {
                line,
                spots: self.slow.into_iter().flatten().collect(),
                here,
                time: Some(spot.time),
                failed: false,
                usual,
            };
        }
        match &self.now.ran {
            Some(ran) => {
                Shown { line: ran.line.clone(), spots: ran.spots.clone(), here: ran.end, time: None, failed: ran.failed, usual }
            }
            None => Shown { line: Vec::new(), spots: Vec::new(), here: None, time: None, failed: false, usual },
        }
    }

    pub fn pace_chart(&mut self, ui: &mut Ui, height: f32) {
        let (chosen, spot, data) = (self.chosen_run(), self.spot, &mut self.now);
        data.load_ran(&self.folder, &self.viewable, chosen);
        data.load_usual(&self.folder, chosen);
        let Some(known) = &data.level else { return };
        let level = &known.level;
        let tallest = level.tallest();
        let whole = start(level, level.sections.len()).max(1.0);
        let scale = ui.available_width() / whole * ZOOM;
        let map = tallest * scale;
        let chart = ((height - map) / 2.0).max(LEAST_CHART);
        let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), map + BETWEEN + chart), Sense::drag());
        let most = whole * scale - area.width();
        let center = |section: usize, x: i32| (start(level, section) + x as f32) * scale - area.width() * 0.5;
        let offset = match (spot.filter(|spot| spot.section < level.sections.len()), &mut data.ran) {
            (Some(spot), _) => center(spot.section, spot.x).clamp(0.0, most),
            (None, Some(ran)) => {
                let resting = ran.end.map_or(0.0, |(section, (x, _))| center(section, x)).clamp(0.0, most);
                ran.dragged = (ran.dragged - response.drag_delta().x).clamp(-resting, most - resting);
                resting + ran.dragged
            }
            (None, None) => 0.0,
        };
        if spot.is_none() {
            response.on_hover_and_drag_cursor(CursorIcon::Grab);
        }
        let (map, below) = area.split_top_bottom_at_y(area.top() + map);
        let chart = Rect::from_min_max(pos2(below.left(), below.top() + BETWEEN), below.max);
        let Some(known) = &self.now.level else { return };
        let field = Field { known, left: area.left() - offset, scale };
        let shown = self.shown_pace(known);
        field.map(&ui.painter_at(map), map, &shown, [self.icon(0), self.icon(1)]);
        field.chart(&ui.painter_at(chart), chart, &shown);
    }
}

#[cfg(test)]
mod tests {
    use ninji_tracker::timeline::Why;

    use super::*;

    fn spot(from: i32, loss: i32, why: Why) -> SlowSpot {
        SlowSpot { section: 1, from, to: from + 40, loss, why }
    }

    #[test]
    fn a_habit_is_a_spot_that_is_slow_in_more_than_one_run() {
        let runs = vec![
            vec![spot(100, 20, Why::Stopped), spot(900, 60, Why::Slower)],
            vec![spot(110, 30, Why::Stopped), spot(120, 90, Why::Slower)],
            vec![spot(90, 24, Why::Slower)],
        ];
        let found = habits(&runs.iter().collect::<Vec<_>>());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].times, found[0].spot.loss, found[0].spot.why), (3, 24, Why::Stopped));
    }

    #[test]
    fn the_usual_pace_only_covers_places_most_runs_reached() {
        let line = |gaps: &[(i32, i32)]| gaps.iter().map(|&(x, gap)| (0, Pace { x, gap, is_settled: true })).collect::<Line>();
        let lines = [line(&[(0, 0), (16, 4), (32, 9)]), line(&[(0, 2), (16, 8)]), line(&[(0, 6), (8, 50), (16, 30)])];
        assert_eq!(usual_line(&lines.iter().collect::<Vec<_>>()), [(0, 0, 2), (0, 16, 8)]);
    }
}
