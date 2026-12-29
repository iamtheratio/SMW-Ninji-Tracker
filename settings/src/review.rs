use eframe::egui::{
    self, Align2, Color32, ColorImage, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui,
    pos2, vec2,
};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::level::{Level, SCREEN};
use ninji_tracker::overlay::run_file;
use ninji_tracker::timeline::{Pace, SlowSpot, Stage};
use ninji_tracker::timer::clock;
use ninji_tracker::trace::{Trace, last_tries, trace_run, without_deaths};

use crate::Window;
use crate::compare::{KnownLevel, draw_path};
use crate::live::key;
use crate::map::{BEHIND, color, start};
use crate::pace::compared;
use crate::runs::describe;
use crate::theme::{ACCENT, INK, QUIET, SUNKEN, WHOLE, display, note, section, title};
use crate::words::{fill, say};

const CHART: f32 = 150.0;
const BETWEEN: f32 = 10.0;
const LEAST_RANGE: f32 = 50.0;
const CURVE_STEPS: usize = 8;
const ICONS: [(&str, usize, &[u8]); 2] =
    [("skull", 16, include_bytes!("../../assets/skull.rgba")), ("reset", 18, include_bytes!("../../assets/reset.rgba"))];

pub struct Review {
    name: String,
    known: KnownLevel,
    run: Level,
    lines: Vec<Trace>,
    failed: bool,
    lost: u32,
    paces: Vec<(usize, Pace)>,
    spots: Vec<SlowSpot>,
    look_at: Option<(usize, i32)>,
    icons: Option<[TextureHandle; 2]>,
}

pub fn signed(gap: i32) -> String {
    let sign = if gap > 0 { "+" } else { "-" };
    format!("{}{}", if gap == 0 { "" } else { sign }, clock(gap.unsigned_abs()))
}

pub fn words(painter: &Painter, at: Pos2, anchor: Align2, text: &str) {
    painter.text(at + vec2(1.0, 1.0), anchor, text, display(14.0), SUNKEN);
    painter.text(at, anchor, text, display(14.0), INK);
}

fn steadied(points: &[Pos2]) -> Vec<Pos2> {
    let mut steady = points.to_vec();
    for (index, near) in points.windows(3).enumerate() {
        steady[index + 1] = ((near[0].to_vec2() + near[1].to_vec2() * 2.0 + near[2].to_vec2()) / 4.0).to_pos2();
    }
    steady
}

fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    let steady = steadied(points);
    let at = |index: usize| steady[index.min(steady.len() - 1)].to_vec2();
    let mut curve = Vec::with_capacity(steady.len() * CURVE_STEPS + 1);
    for index in 0..steady.len().saturating_sub(1) {
        let [before, from, to, after] = [at(index.saturating_sub(1)), at(index), at(index + 1), at(index + 2)];
        for step in 0..CURVE_STEPS {
            let along = step as f32 / CURVE_STEPS as f32;
            let bend = before * 2.0 - from * 5.0 + to * 4.0 - after;
            let twist = from * 3.0 - before - to * 3.0 + after;
            curve.push((from + ((to - before) + (bend + twist * along) * along) * along * 0.5).to_pos2());
        }
    }
    curve.extend(steady.last());
    curve
}

impl Review {
    fn tallest(&self) -> f32 {
        self.known.level.tallest()
    }

    fn across(&self, section: usize, x: i32, scale: f32) -> f32 {
        (start(&self.known.level, section) + x as f32) * scale
    }

    fn at(&self, area: Rect, section: usize, (x, y): (i32, i32), scale: f32) -> Pos2 {
        area.min + vec2(self.across(section, x, scale), y as f32 * scale)
    }

    fn draw_icon(&self, painter: &Painter, icon: usize, middle: Pos2) {
        let Some(icons) = &self.icons else { return };
        let screen = painter.pixels_per_point();
        let size = icons[icon].resolution_vec2() * screen.round().max(1.0) / screen;
        let corner = ((middle - size / 2.0) * screen).round() / screen;
        painter.image(icons[icon].id(), Rect::from_min_size(corner, size), WHOLE, Color32::WHITE);
    }

    fn draw_path(&self, painter: &Painter, area: Rect, scale: f32, sections: &[Trace], tint: Color32) {
        for (index, trace) in sections.iter().enumerate() {
            let at = |&place: &(i32, i32)| self.at(area, index, place, scale);
            draw_path(painter, trace, tint, |points| smooth(&points.iter().map(at).collect::<Vec<_>>()));
        }
    }

    fn draw_map(&self, painter: &Painter, area: Rect, scale: f32) {
        let level = &self.known.level;
        for (index, (section, picture)) in level.sections.iter().zip(&self.known.pictures).enumerate() {
            let left = area.left() + self.across(index, 0, scale);
            let drawn = vec2(section.width as f32, section.height as f32) * scale;
            painter.image(picture.id(), Rect::from_min_size(pos2(left, area.top()), drawn), WHOLE, Color32::WHITE);
        }
        self.draw_screens(painter, area, scale, true);
        self.draw_bands(painter, area, scale);
        self.draw_path(painter, area, scale, &self.known.lines, QUIET);
        self.draw_path(painter, area, scale, &self.lines, ACCENT);
        for (index, trace) in self.lines.iter().enumerate() {
            for &death in &trace.deaths {
                self.draw_icon(painter, 0, self.at(area, index, death, scale));
            }
        }
        for spot in &self.spots {
            let middle = area.left() + self.across(spot.section, spot.middle(), scale);
            words(painter, pos2(middle, area.bottom() - 4.0), Align2::CENTER_BOTTOM, &signed(spot.loss));
        }
        if let Some((index, (x, y))) = self.run.last_place().filter(|_| self.failed) {
            self.draw_icon(painter, 1, self.at(area, index, (x, y), scale));
        }
    }

    fn draw_screens(&self, painter: &Painter, area: Rect, scale: f32, with_numbers: bool) {
        for (index, section) in self.known.level.sections.iter().enumerate() {
            for screen in section.screens() {
                let x = area.left() + self.across(index, screen * SCREEN, scale);
                let stroke = if screen == 0 { Stroke::new(3.0, INK) } else { Stroke::new(1.0, Color32::from_white_alpha(70)) };
                if screen > 0 || index > 0 {
                    painter.vline(x, area.y_range(), stroke);
                }
                if with_numbers {
                    words(painter, pos2(x + 6.0, area.top() + 3.0), Align2::LEFT_TOP, &(screen + 1).to_string());
                }
            }
        }
    }

    fn draw_bands(&self, painter: &Painter, area: Rect, scale: f32) {
        for spot in &self.spots {
            let [from, to] = [spot.from, spot.to].map(|x| area.left() + self.across(spot.section, x, scale));
            painter.rect_filled(Rect::from_x_y_ranges(from..=to, area.y_range()), 0.0, BEHIND.gamma_multiply(0.35));
        }
    }

    fn draw_chart(&self, painter: &Painter, area: Rect, scale: f32) {
        painter.rect_filled(area, 0.0, SUNKEN);
        self.draw_screens(painter, area, scale, false);
        self.draw_bands(painter, area, scale);
        let most = self.paces.iter().map(|(_, pace)| pace.gap.abs() as f32).fold(LEAST_RANGE, f32::max);
        let middle = area.center().y;
        let line = [pos2(area.left(), middle), pos2(area.right(), middle)];
        painter.extend(Shape::dashed_line(&line, Stroke::new(1.5, QUIET), 5.0, 4.0));
        let at = |(section, pace): (usize, Pace)| {
            let down = pace.gap as f32 / most * (area.height() / 2.0 - 8.0);
            pos2(area.left() + self.across(section, pace.x, scale), middle + down)
        };
        for pair in self.paces.windows(2) {
            painter.line_segment([at(pair[0]), at(pair[1])], Stroke::new(2.5, color(Some(pair[1].1.gap))));
        }
    }

    fn draw(&mut self, ui: &mut Ui, height: f32) {
        self.icons.get_or_insert_with(|| {
            ICONS.map(|(name, side, pixels)| {
                let image = ColorImage::from_rgba_unmultiplied([side; 2], pixels);
                ui.ctx().load_texture(name, image, TextureOptions::NEAREST)
            })
        });
        let tallest = self.tallest();
        let scale = (height * 0.45 / tallest).clamp(1.0, 2.0);
        let width = self.across(self.known.level.sections.len(), 0, scale);
        let size = vec2(width, tallest * scale + BETWEEN + CHART);
        let mut scroll = egui::ScrollArea::horizontal().id_salt("review").auto_shrink([false, true]);
        if let Some((section, x)) = self.look_at.take() {
            let most = (width - ui.available_width()).max(0.0);
            scroll =
                scroll.horizontal_scroll_offset((self.across(section, x, scale) - ui.available_width() / 2.0).clamp(0.0, most));
        }
        ui.style_mut().always_scroll_the_only_direction = true;
        scroll.show(ui, |ui| {
            let (area, response) = ui.allocate_exact_size(size, Sense::hover());
            let painter = ui.painter_at(area);
            let (map, below) = area.split_top_bottom_at_y(area.top() + tallest * scale);
            let chart = Rect::from_min_max(pos2(below.left(), below.top() + BETWEEN), below.max);
            self.draw_map(&painter, map, scale);
            self.draw_chart(&painter, chart, scale);
            if let Some(pointer) = response.hover_pos() {
                self.show_gap(&painter, area, chart, pointer.x, scale);
            }
        });
    }

    fn show_gap(&self, painter: &Painter, area: Rect, chart: Rect, x: f32, scale: f32) {
        let away = |&(section, pace): &(usize, Pace)| (area.left() + self.across(section, pace.x, scale) - x).abs();
        let Some(&(_, pace)) = self.paces.iter().min_by(|a, b| away(a).total_cmp(&away(b))).filter(|pace| away(pace) < 24.0)
        else {
            return;
        };
        painter.vline(x, area.y_range(), Stroke::new(1.0, INK));
        words(painter, pos2(x + 6.0, chart.top() + 4.0), Align2::LEFT_TOP, &signed(pace.gap));
    }

    fn list(&mut self, ui: &mut Ui) {
        section(ui, say("Slow Spots"));
        if self.spots.is_empty() {
            note(
                ui,
                if self.paces.len() < 2 { say("This attempt ended too early to compare.") } else { say("None in this attempt.") },
            );
        }
        for spot in &self.spots {
            ui.horizontal(|ui| {
                if ui.button(say("Show")).clicked() {
                    self.look_at = Some((spot.section, spot.middle()));
                }
                ui.label(RichText::new(signed(spot.loss)).font(display(18.0)).color(BEHIND));
                ui.label(RichText::new(say(spot.why.text())).color(INK));
                ui.label(RichText::new(fill("Section {}, Screen {}", &[&(spot.section + 1), &spot.screen()])).color(QUIET));
            });
        }
    }
}

impl Window {
    pub fn open_review(&mut self, id: i64) {
        let Some(attempt) = self.now.attempts.iter().find(|attempt| attempt.id == id) else { return };
        let saved = Level::load(&run_file(&self.folder, id));
        let Some((known, run)) = self.now.level.as_ref().zip(saved).filter(|(known, run)| known.level.holds(run)) else {
            self.problem = Some(say("That attempt can't be shown on the current map.").to_owned());
            return;
        };
        let failed = attempt.outcome == Outcome::Failed;
        let stage = if failed { Stage::Failed } else { Stage::Finished };
        let begun = run.sections.first().and_then(|section| section.path.iter().find_map(|step| step.mario));
        let begun = begun.map(|(x, _)| (0, Pace { x, gap: 0, is_settled: true }));
        let lines = trace_run(&known.level, &run);
        let (counted, lost) = without_deaths(&run, &lines);
        let (line, spots) = compared(&counted, &last_tries(&known.level, &known.level), stage);
        self.review = Some(Review {
            name: describe(attempt),
            paces: begun.into_iter().chain(line).collect(),
            spots,
            lines,
            lost,
            known: known.clone(),
            run,
            failed,
            look_at: Some((0, 0)),
            icons: None,
        });
    }

    pub fn show_review(&mut self, ui: &mut Ui) {
        let Some(review) = &mut self.review else { return };
        let mut is_closed = false;
        ui.horizontal(|ui| {
            is_closed = ui.button(say("Back")).clicked();
            title(ui, &review.name);
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            key(ui, ACCENT, say("This Attempt"));
            key(ui, QUIET, &fill("Compared With {}", &[&clock(review.known.level.total)]));
            if review.lost > 0 {
                key(ui, INK, &fill("Lost to Deaths {}", &[&clock(review.lost)]));
            }
        });
        ui.add_space(8.0);
        let height = ui.available_height();
        egui::ScrollArea::vertical().id_salt("review page").auto_shrink(false).show(ui, |ui| {
            review.draw(ui, height);
            review.list(ui);
        });
        if is_closed {
            self.review = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_path_keeps_its_ends_and_stays_near_its_points() {
        let points = [pos2(0.0, 0.0), pos2(10.0, 8.0), pos2(20.0, 9.0), pos2(30.0, 0.0)];
        let curve = smooth(&points);
        assert_eq!((curve.first(), curve.last()), (points.first(), points.last()));
        assert!(points.iter().all(|point| curve.iter().any(|near| near.distance(*point) < 3.0)));
        assert!(curve.windows(2).all(|pair| pair[0].distance(pair[1]) < 3.0));
        assert!(smooth(&[]).is_empty());
        assert_eq!(smooth(&points[..1]), points[..1]);
    }
}
