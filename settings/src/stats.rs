use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, FontId, Galley, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::timer::clock;

use crate::Window;
use crate::live::key;
use crate::map::BEHIND;
use crate::review::signed;
use crate::store::Attempt;
use crate::theme::{ACCENT, CONTROL_LIT, INK, QUIET, SUNKEN, display, section};
use crate::words::{fill, say};

const HEIGHT: f32 = 220.0;
const AXIS: f32 = 62.0;
const FOOT: f32 = 28.0;
const TOP: f32 = 16.0;
const LEAST_SPREAD: u32 = 50;
const REACH: f32 = 40.0;
const TRIAL_SIZE: f32 = 40.0;
const LARGEST_STAT: f32 = 64.0;
const LABEL_SHARE: f32 = 0.45;
const TEXT_SHARE: f32 = 0.74;

fn small() -> FontId {
    FontId::proportional(14.0)
}

fn board(ui: &mut Ui, height: f32) -> (Rect, egui::Response, egui::Painter) {
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 6.0, SUNKEN);
    (area, response, painter)
}

fn finish_chart(ui: &mut Ui, finishes: &[&Attempt]) {
    let (area, response, painter) = board(ui, HEIGHT);
    let times: Vec<u32> = finishes.iter().filter_map(|attempt| attempt.time).collect();
    let Some(&fastest) = times.iter().min() else { return };
    let mut sorted = times.clone();
    sorted.sort_unstable();
    let slowest = sorted[(sorted.len() * 9 / 10).min(sorted.len() - 1)].max(fastest + LEAST_SPREAD);
    let field = Rect::from_min_max(pos2(area.left() + AXIS, area.top() + TOP), pos2(area.right() - 18.0, area.bottom() - FOOT));
    let down = |time: u32| {
        let share = (time.min(slowest) - fastest) as f32 / (slowest - fastest) as f32;
        field.bottom() - share * field.height()
    };
    for step in 0..=4 {
        let time = fastest + (slowest - fastest) * step / 4;
        painter.hline(field.x_range(), down(time), Stroke::new(1.0, CONTROL_LIT.gamma_multiply(0.6)));
        painter.text(pos2(field.left() - 10.0, down(time)), Align2::RIGHT_CENTER, clock(time), small(), QUIET);
    }
    let across = |index: usize| field.left() + (index as f32 + 0.5) * field.width() / times.len() as f32;
    let mut best = times[0];
    let mut line = vec![pos2(across(0), down(best))];
    for (index, &time) in times.iter().enumerate() {
        painter.circle_filled(pos2(across(index), down(time)), 3.0, QUIET);
        if time < best {
            line.push(pos2(across(index), down(best)));
            best = time;
        }
        line.push(pos2(across(index), down(best)));
    }
    painter.line(line, Stroke::new(2.5, ACCENT));
    let days = finishes.iter().map(|attempt| attempt.date.as_deref().map(|date| &date[..date.len().min(10)]));
    let mut before = None;
    let mut free_from = field.left();
    for (index, day) in days.enumerate() {
        if day != before && day.is_some() {
            let x = across(index);
            let text = painter.layout_no_wrap(day.unwrap_or_default().to_owned(), small(), QUIET);
            if x >= free_from {
                free_from = x + text.size().x + 12.0;
                painter.vline(x, field.bottom()..=field.bottom() + 5.0, Stroke::new(1.0, QUIET));
                painter.galley(pos2(x, field.bottom() + 6.0), text, QUIET);
            }
        }
        before = day;
    }
    let Some(pointer) = response.hover_pos() else { return };
    let dots = times.iter().enumerate().map(|(index, &time)| (index, pos2(across(index), down(time))));
    let nearest = dots.min_by(|(_, one), (_, other)| one.distance(pointer).total_cmp(&other.distance(pointer)));
    if let Some((index, dot)) = nearest.filter(|(_, dot)| dot.distance(pointer) < REACH) {
        painter.circle(dot, 6.0, INK, Stroke::new(2.0, SUNKEN));
        response.on_hover_ui_at_pointer(|ui| finish_card(ui, finishes[index]));
    }
}

fn finish_card(ui: &mut Ui, finish: &Attempt) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.label(RichText::new(finish.time.map(clock).unwrap_or_default()).font(display(24.0)).color(INK));
    if let Some((one, two)) = finish.part_one.zip(finish.part_two()) {
        ui.label(RichText::new(fill("P1 {}, P2 {}", &[&clock(one), &clock(two)])).color(INK));
    }
    ui.label(RichText::new(fill("Attempt {}", &[&finish.id])).font(small()).color(QUIET));
    ui.label(RichText::new(finish.date.as_deref().unwrap_or(say("Unknown Date"))).font(small()).color(QUIET));
}

impl Window {
    fn screen_chart(&self, ui: &mut Ui) {
        let Some(known) = &self.now.level else { return };
        let screens: Vec<(u32, u32)> = known
            .level
            .sections
            .iter()
            .enumerate()
            .flat_map(|(index, section)| section.screens().map(move |screen| (index as u32 + 1, screen as u32 + 1)))
            .collect();
        let failed = self.now.attempts.iter().filter(|attempt| attempt.outcome == Outcome::Failed);
        let ends: Vec<(u32, u32)> =
            failed.filter_map(|attempt| attempt.reached).map(|reached| (reached.section, reached.screen)).collect();
        let counts: Vec<usize> = screens.iter().map(|screen| ends.iter().filter(|end| *end == screen).count()).collect();
        let most = counts.iter().copied().max().unwrap_or(0).max(1);
        let (area, _, painter) = board(ui, HEIGHT);
        let field =
            Rect::from_min_max(pos2(area.left() + 16.0, area.top() + 34.0), pos2(area.right() - 16.0, area.bottom() - FOOT));
        let step = field.width() / screens.len().max(1) as f32;
        for (index, (&(section, screen), &count)) in screens.iter().zip(&counts).enumerate() {
            let left = field.left() + index as f32 * step;
            let top = field.bottom() - count as f32 / most as f32 * field.height();
            let bar = Rect::from_min_max(pos2(left + 4.0, top), pos2(left + step - 4.0, field.bottom()));
            painter.rect_filled(bar, 2.0, if count == most { INK } else { QUIET });
            painter.text(pos2(bar.center().x, top - 4.0), Align2::CENTER_BOTTOM, count, small(), INK);
            painter.text(pos2(bar.center().x, field.bottom() + 6.0), Align2::CENTER_TOP, screen, small(), QUIET);
            if screen == 1 {
                let name = fill("Section {}", &[&section]);
                painter.text(pos2(left + 4.0, area.top() + 6.0), Align2::LEFT_TOP, name, small(), QUIET);
                if index > 0 {
                    painter.vline(left, area.y_range(), Stroke::new(1.0, CONTROL_LIT));
                }
            }
        }
    }

    fn habit_list(&self, ui: &mut Ui) {
        let count = self.now.usual.count();
        egui::Grid::new("habits").num_columns(4).spacing([32.0, 10.0]).show(ui, |ui| {
            for habit in &self.now.usual.habits {
                let spot = habit.spot;
                ui.label(RichText::new(signed(spot.loss)).font(display(20.0)).color(BEHIND));
                ui.label(RichText::new(say(spot.why.text())).color(INK));
                ui.label(RichText::new(fill("Section {}, Screen {}", &[&(spot.section + 1), &spot.screen()])).color(INK));
                ui.label(RichText::new(fill("{} of {}", &[&habit.times, &count])).color(QUIET));
                ui.end_row();
            }
        });
    }

    pub fn stats(&self, ui: &mut Ui) {
        if !self.now.usual.habits.is_empty() {
            section(ui, &fill("Slow Spots, Last {} Finishes", &[&self.now.usual.count()]));
            ui.add_space(4.0);
            self.habit_list(ui);
        }
        let is_timed = |attempt: &&Attempt| attempt.outcome == Outcome::Finished && attempt.time.is_some();
        let finishes: Vec<&Attempt> = self.now.attempts.iter().filter(is_timed).collect();
        if !finishes.is_empty() {
            section(ui, say("Finishes Over Time"));
            ui.add_space(4.0);
            finish_chart(ui, &finishes);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                key(ui, ACCENT, say("PB"));
                key(ui, QUIET, say("Finish"));
            });
        }
        if self.now.level.is_some() {
            section(ui, say("Deaths + Resets by Screen"));
            ui.add_space(4.0);
            self.screen_chart(ui);
        }
    }
}

pub fn stats_row(ui: &mut Ui, stats: &[(&str, String, Color32)], divided_at: usize) {
    let width = ui.available_width();
    let lay = |size: f32| {
        let painter = ui.painter();
        let stat = |(label, value, tint): &(&str, String, Color32)| {
            let label = painter.layout_no_wrap((*label).to_owned(), FontId::proportional(size * LABEL_SHARE), QUIET);
            [painter.layout_no_wrap(value.clone(), display(size), *tint), label]
        };
        stats.iter().map(stat).collect::<Vec<_>>()
    };
    let wide = |pair: &[Arc<Galley>; 2]| pair[0].size().x.max(pair[1].size().x);
    let taken = |pairs: &[[Arc<Galley>; 2]]| pairs.iter().map(wide).sum::<f32>();
    let size = (TRIAL_SIZE * width * TEXT_SHARE / taken(&lay(TRIAL_SIZE)).max(1.0)).min(LARGEST_STAT).floor();
    let pairs = lay(size);
    let between = (width - taken(&pairs)) / pairs.len().saturating_sub(1).max(1) as f32;
    let height = pairs.iter().map(|[value, label]| value.size().y + label.size().y).fold(0.0, f32::max);
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut left = area.left();
    for (index, pair) in pairs.into_iter().enumerate() {
        if index == divided_at {
            ui.painter().vline(left - between / 2.0, area.y_range(), Stroke::new(1.0, CONTROL_LIT));
        }
        let next = left + wide(&pair) + between;
        let middle = left + wide(&pair) / 2.0;
        let [value, label] = pair;
        let below = area.top() + value.size().y;
        ui.painter().galley(pos2(middle - value.size().x / 2.0, area.top()), value, INK);
        ui.painter().galley(pos2(middle - label.size().x / 2.0, below), label, QUIET);
        left = next;
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::Pos2;

    use super::*;
    use crate::theme::{dress, load_fonts};

    const FRAMES: usize = 4;

    fn finish(id: i64, time: u32) -> Attempt {
        Attempt {
            id,
            session: None,
            date: Some("2026-12-27 20:15:00".to_owned()),
            outcome: Outcome::Finished,
            time: Some(time),
            part_one: Some(1352),
            reached: None,
            source: None,
            ended: None,
        }
    }

    fn written(shape: &egui::Shape, words: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => words.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| written(shape, words)),
            _ => {}
        }
    }

    fn drawn_with_pointer_at(context: &egui::Context, place: Pos2) -> Vec<String> {
        let finishes = [finish(7, 3000), finish(9, 2966)];
        let mut words = Vec::new();
        for _ in 0..FRAMES {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                events: vec![egui::Event::PointerMoved(place)],
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| finish_chart(ui, &finishes.iter().collect::<Vec<_>>()));
            output.textures_delta.clear();
            words.clear();
            output.shapes.iter().for_each(|clipped| written(&clipped.shape, &mut words));
        }
        words
    }

    #[test]
    fn a_dot_shows_its_finish_without_waiting() {
        let context = egui::Context::default();
        load_fonts(&context, "");
        dress(&context);
        let second = pos2(AXIS + (800.0 - AXIS - 18.0) * 0.75, HEIGHT - FOOT);
        let words = drawn_with_pointer_at(&context, second);
        assert!(["P1 13.52, P2 16.14", "Attempt 9"].iter().all(|line| words.iter().any(|word| word == line)), "{words:?}");
        let words = drawn_with_pointer_at(&context, pos2(20.0, 380.0));
        assert!(!words.iter().any(|word| word.starts_with("Attempt")), "{words:?}");
    }
}
