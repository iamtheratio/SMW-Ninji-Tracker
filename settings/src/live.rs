use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::control::Command;
use ninji_tracker::look::BESTS;
use ninji_tracker::timer::clock;

use crate::overlay::GOLD;
use crate::store::Attempt;
use crate::theme::{ACCENT, CONTROL_LIT, INK, QUIET, SUNKEN, display, duration, main_button, section, title};
use crate::words::{fill, say};
use crate::{Page, Window};

const SECONDS: usize = 40;
const CHART_HEIGHT: f32 = 320.0;
const TALLEST_BRICK: f32 = 20.0;
const FAILED: Color32 = QUIET;

struct Column {
    failed: usize,
    finished: usize,
}

fn columns<'a>(attempts: impl Iterator<Item = &'a Attempt>) -> Vec<Column> {
    let mut columns: Vec<Column> = (0..SECONDS).map(|_| Column { failed: 0, finished: 0 }).collect();
    for (outcome, time) in attempts.filter_map(|attempt| Some((attempt.outcome, attempt.time?))) {
        let column = &mut columns[(time as usize / 100).min(SECONDS - 1)];
        match outcome {
            Outcome::Failed => column.failed += 1,
            Outcome::Finished => column.finished += 1,
        }
    }
    columns
}

fn summary(second: usize, Column { failed, finished }: &Column) -> String {
    if second == SECONDS - 1 {
        fill("{} deaths or resets and {} finishes after {} seconds", &[failed, finished, &second])
    } else {
        fill("{} deaths or resets and {} finishes between {} and {} seconds", &[failed, finished, &second, &(second + 1)])
    }
}

fn brick_chart(ui: &mut Ui, columns: &[Column]) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), CHART_HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, SUNKEN);
    let ground = rect.bottom() - 30.0;
    let (left, step) = (rect.left() + 16.0, (rect.width() - 40.0) / SECONDS as f32);
    let tallest = columns.iter().map(|column| column.failed + column.finished).max().unwrap_or(0).max(1);
    let brick = ((ground - rect.top() - 18.0) / tallest as f32).min(TALLEST_BRICK);
    for (second, column) in columns.iter().enumerate() {
        let x = left + second as f32 * step;
        let mut top = ground;
        for row in 0..column.failed + column.finished {
            let fill = if row < column.failed { FAILED } else { ACCENT };
            let gap = if brick > 4.0 { 1.0 } else { 0.0 };
            painter.rect_filled(Rect::from_min_max(pos2(x + 1.0, top - brick + gap), pos2(x + step - 1.0, top)), 0.0, fill);
            top -= brick;
        }
        let last = second == SECONDS - 1;
        if second % 5 == 0 || last {
            let mark = if last { format!("{second}+") } else { second.to_string() };
            painter.text(pos2(x, ground + 8.0), Align2::LEFT_TOP, mark, egui::FontId::proportional(14.0), QUIET);
        }
    }
    painter.line_segment([pos2(left, ground), pos2(rect.right() - 24.0, ground)], (1.0, CONTROL_LIT));
    if let Some(pointer) = response.hover_pos().filter(|pointer| pointer.x >= left) {
        let second = (((pointer.x - left) / step) as usize).min(SECONDS - 1);
        response.on_hover_text(summary(second, &columns[second]));
    }
}

pub fn key(ui: &mut Ui, color: Color32, label: &str) {
    let (square, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter().rect_filled(square, 2.0, color);
    ui.label(label);
    ui.add_space(12.0);
}

fn stat(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        ui.label(RichText::new(value).font(display(38.0)).color(color));
        ui.label(label);
    });
}

impl Window {
    pub fn live(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            title(ui, say("Live"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.session_buttons(ui));
        });
        let counts = self.counts;
        ui.add_space(8.0);
        let (bests, golden) = (self.bests(), self.records.golden());
        egui::Grid::new("stats").spacing([36.0, 16.0]).show(ui, |ui| {
            for (index, label) in BESTS.into_iter().enumerate() {
                let time = bests[index].map_or_else(|| "--".to_owned(), clock);
                stat(ui, say(label), &time, if golden[index] { GOLD } else { INK });
            }
            ui.end_row();
            stat(ui, say("Attempts"), &counts.attempts.to_string(), INK);
            stat(ui, say("Death + Resets"), &counts.failed.to_string(), INK);
            stat(ui, say("Finishes"), &counts.finished.to_string(), INK);
            stat(ui, say("Best Tracked Finish"), &counts.best.map_or_else(|| say("None").to_owned(), clock), INK);
            stat(ui, say("Time Played"), &duration(counts.played_seconds), INK);
        });

        section(ui, say("Attempts by Time"));
        let session = self.session();
        brick_chart(ui, &columns(self.attempts.iter().filter(|attempt| Some(attempt.session) == session)));
        ui.horizontal(|ui| {
            key(ui, FAILED, say("Death or Reset"));
            key(ui, ACCENT, say("Finish"));
        });
    }

    fn session_buttons(&mut self, ui: &mut Ui) {
        let Some(report) = self.report else { return };
        if self.confirming {
            if ui.button(say("Cancel")).clicked() {
                self.confirming = false;
            }
            if main_button(ui, say("Start New Session")) {
                self.start_session(ui.ctx());
                self.confirming = false;
            }
            ui.label(say("Live numbers go back to 0. Your attempts are kept."));
            return;
        }
        self.confirming = ui.button(say("New Session")).clicked();
        let latest = self.attempts.iter().rev().map(|attempt| attempt.id).find(|attempt| self.viewable.contains(attempt));
        if let Some(latest) = latest.filter(|_| self.level.is_some() && ui.button(say("Last Run")).clicked()) {
            self.page = Page::Attempts;
            self.open_review(latest);
        }
        if ui.button(if report.paused { say("Resume Counting") } else { say("Pause Counting") }).clicked() {
            self.send(if report.paused { Command::Resume } else { Command::Pause });
        }
    }
}
