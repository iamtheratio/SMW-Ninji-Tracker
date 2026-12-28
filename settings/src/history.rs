use std::fs;

use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::bests::Records;
use ninji_tracker::config::Against;
use ninji_tracker::control::{Command, Ended};
use ninji_tracker::timer::clock;

use crate::Window;
use crate::store::{self, Attempt, Format};
use crate::theme::{ACCENT, INK, QUIET, SUNKEN, ask, choice, compare_button, menu, title, trash_button, view_button};
use crate::words::{failure, fill, say};

const NEEDS_MAP: &str = "Finish a run first, so the app has a map of this level.";
const ROW: f32 = 36.0;
const NARROWEST: [f32; 11] = [58.0, 52.0, 122.0, 103.0, 39.0, 39.0, 50.0, 50.0, 52.0, 47.0, 92.0];
const FIRST_TO_HIDE: [usize; 4] = [7, 1, 10, 2];
const EDGE: f32 = 12.0;
const LEAST_GAP: f32 = 18.0;
const MOST_GAP: f32 = 40.0;
const TO_THE_MINUTE: usize = 16;
const ACTIONS: f32 = 136.0;
const OUTCOMES: [(&str, Option<Outcome>); 3] =
    [("All Results", None), ("Finishes", Some(Outcome::Finished)), ("Death + Resets", Some(Outcome::Failed))];
const SESSIONS: [(&str, bool); 2] = [("All Sessions", false), ("This Session", true)];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Filter {
    outcome: Option<Outcome>,
    this_session: bool,
}

impl Filter {
    fn name(self) -> String {
        format!("{}, {}", label(&OUTCOMES, self.outcome), label(&SESSIONS, self.this_session))
    }
}

fn label<T: PartialEq>(choices: &[(&'static str, T)], chosen: T) -> &'static str {
    choices.iter().find(|(_, choice)| *choice == chosen).map_or("", |(name, _)| say(name))
}

fn widths(ui: &Ui) -> [f32; 11] {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let wide = |text: &str| ui.painter().layout_no_wrap(say(text).to_owned(), font.clone(), INK).size().x.ceil();
    let mut widths = NARROWEST;
    for (width, name) in widths.iter_mut().zip(store::COLUMNS) {
        *width = width.max(wide(name));
    }
    for outcome in [Outcome::Failed, Outcome::Finished] {
        widths[3] = widths[3].max(wide(store::result(outcome)));
    }
    for source in ["Capture Card", "Virtual Camera"] {
        widths[10] = widths[10].max(wide(source));
    }
    widths
}

fn arrange(room: f32, widths: &[f32; 11]) -> (&'static [usize], f32) {
    let gap = |count: usize| {
        let saved: f32 = FIRST_TO_HIDE[..count].iter().map(|&column| widths[column]).sum();
        let spare = room - EDGE - ACTIONS - (widths.iter().sum::<f32>() - saved);
        spare / (widths.len() - count) as f32
    };
    let count = (0..FIRST_TO_HIDE.len()).find(|&count| gap(count) >= LEAST_GAP).unwrap_or(FIRST_TO_HIDE.len());
    (&FIRST_TO_HIDE[..count], gap(count).clamp(0.0, MOST_GAP))
}

fn cells(ui: &mut Ui, shaded: bool, texts: [RichText; 11], widths: &[f32; 11], action: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), egui::Sense::hover());
    if shaded {
        ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
    }
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    inside.spacing_mut().item_spacing.x = 0.0;
    inside.add_space(EDGE);
    let (hidden, gap) = arrange(rect.width(), widths);
    for (column, (text, width)) in texts.into_iter().zip(*widths).enumerate() {
        if hidden.contains(&column) {
            continue;
        }
        inside.allocate_ui_with_layout(vec2(width, ROW), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(text).truncate());
        });
        inside.add_space(gap);
    }
    inside.with_layout(Layout::right_to_left(Align::Center), action);
}

impl Window {
    pub fn history(&mut self, ui: &mut Ui) {
        if self.review.is_some() {
            self.show_review(ui);
            return;
        }
        title(ui, say("Attempts"));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (label, outcome) in OUTCOMES {
                if choice(ui, say(label), self.filter.outcome == outcome) {
                    self.filter.outcome = outcome;
                }
            }
            ui.add_space(14.0);
            for (label, this_session) in SESSIONS {
                if choice(ui, say(label), self.filter.this_session == this_session) {
                    self.filter.this_session = this_session;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                menu(ui, say("Export"), |ui| {
                    for (label, format, ending) in
                        [(say("Text"), Format::Text, "txt"), ("CSV", Format::Csv, "csv"), ("JSON", Format::Json, "json")]
                    {
                        if ui.button(label).clicked() {
                            ui.close();
                            self.export(format, ending);
                        }
                    }
                });
                let import = ui.add_enabled(self.can_import(), egui::Button::new(say("Import")));
                if import.clicked() {
                    self.choose_import(ui.ctx());
                }
                if self.now.level.is_none() {
                    import.on_disabled_hover_text(say(NEEDS_MAP));
                }
                menu(ui, say("Add Missed"), |ui| {
                    for outcome in [Outcome::Failed, Outcome::Finished] {
                        if ui.button(say(store::result(outcome))).clicked() {
                            ui.close();
                            self.add_missed(outcome);
                        }
                    }
                });
            });
        });
        if let Some(removed) = self.removed.last() {
            let text = match removed.as_slice() {
                [attempt] => fill("Attempt {} was removed.", &[&attempt.id]),
                attempts => fill("{} attempts were removed.", &[&attempts.len()]),
            };
            ui.horizontal(|ui| {
                ui.label(text);
                if ui.button(say("Undo")).clicked() {
                    self.undo_removal();
                }
            });
        }
        self.show_import(ui);
        ui.add_space(6.0);
        self.table(ui);
    }

    fn shown(&self) -> Vec<&Attempt> {
        let Filter { outcome, this_session } = self.filter;
        let session = self.session();
        let wanted = |attempt: &&Attempt| {
            outcome.is_none_or(|outcome| attempt.outcome == outcome) && (!this_session || attempt.session == session)
        };
        self.now.attempts.iter().filter(wanted).collect()
    }

    fn table(&mut self, ui: &mut Ui) {
        let shown = self.shown();
        if shown.is_empty() {
            ui.label(say("No attempts here yet."));
            return;
        }
        let (mut removing, mut comparing, mut viewing) = (Vec::new(), None, None);
        let compared = self.chosen_run();
        let widths = widths(ui);
        egui::Frame::new().fill(SUNKEN).corner_radius(4).show(ui, |ui| {
            cells(ui, false, store::COLUMNS.map(|name| RichText::new(say(name)).strong().color(INK)), &widths, |ui| {
                ui.add_space(EDGE);
                if trash_button(ui, say("Remove All Shown")).clicked() {
                    removing = shown.iter().copied().cloned().collect();
                }
            });
        });
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("attempts").auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, rows| {
            for index in rows {
                let attempt = shown[shown.len() - 1 - index];
                let unknown = || say("Unknown").to_owned();
                let missed = || store::MISSED.to_owned();
                let quiet = |text: String| RichText::new(text).color(QUIET);
                let color = if attempt.outcome == Outcome::Finished { ACCENT } else { QUIET };
                let texts = [
                    quiet(attempt.id.to_string()),
                    quiet(attempt.session.map_or_else(|| "-".to_owned(), |session| session.to_string())),
                    quiet(attempt.date.as_ref().map_or_else(unknown, |date| date.chars().take(TO_THE_MINUTE).collect())),
                    RichText::new(say(store::result(attempt.outcome))).color(color),
                    quiet(attempt.part_one.map_or_else(missed, clock)),
                    quiet(attempt.part_two().map_or_else(missed, clock)),
                    RichText::new(attempt.time.map_or_else(unknown, clock)).color(INK),
                    quiet(store::frames(attempt.time).map_or_else(unknown, |frames| frames.to_string())),
                    quiet(attempt.reached.map_or_else(|| "-".to_owned(), |reached| reached.section.to_string())),
                    quiet(attempt.reached.map_or_else(|| "-".to_owned(), |reached| reached.screen.to_string())),
                    quiet(say(attempt.source.as_deref().unwrap_or("-")).to_owned()),
                ];
                cells(ui, index % 2 == 1, texts, &widths, |ui| {
                    ui.add_space(EDGE);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if trash_button(ui, say("Remove")).clicked() {
                        removing = vec![attempt.clone()];
                    }
                    let can_view = self.viewable.contains(&attempt.id);
                    let button = ui.add_enabled(can_view, |ui: &mut Ui| view_button(ui, say("View")));
                    if button.on_disabled_hover_text(say("The path of this attempt wasn't saved.")).clicked() {
                        viewing = Some(attempt.id);
                    }
                    if attempt.outcome == Outcome::Finished {
                        let chosen = compared == Some(attempt.id);
                        let is_saved = self.now.runs.iter().any(|&(run, _)| run == attempt.id);
                        let name = if chosen { say("Comparing") } else { say("Compare") };
                        let button = ui.add_enabled(is_saved, |ui: &mut Ui| compare_button(ui, name, chosen));
                        if button.on_disabled_hover_text(say("The path of this run wasn't saved on the current map.")).clicked() {
                            comparing = Some(attempt.id);
                        }
                    }
                });
            }
        });
        if !removing.is_empty() {
            self.removing = removing;
        }
        if let Some(attempt) = viewing {
            self.open_review(attempt);
        }
        if let Some(attempt) = comparing {
            self.config.against = Against::Attempt(attempt);
        }
        self.confirm_removal(ui);
    }

    fn confirm_removal(&mut self, ui: &mut Ui) {
        let (name, text) = match self.removing.as_slice() {
            [] => return,
            [attempt] => (fill("Remove Attempt {}?", &[&attempt.id]), say("It will no longer count in your numbers.").to_owned()),
            attempts => (fill("Remove {} Attempts?", &[&attempts.len()]), self.filter.name()),
        };
        let Some(confirmed) = ask(ui, &name, &text, say("Remove")) else { return };
        let attempts = std::mem::take(&mut self.removing);
        if confirmed {
            self.remove(attempts);
        }
    }

    pub fn remove(&mut self, attempts: Vec<Attempt>) {
        if self.set_removed(&attempts, true) {
            self.removed.push(attempts);
        }
    }

    pub fn undo_removal(&mut self) {
        let Some(attempts) = self.removed.pop() else { return };
        if !self.set_removed(&attempts, false) {
            self.removed.push(attempts);
        }
    }

    fn set_removed(&mut self, attempts: &[Attempt], removed: bool) -> bool {
        let Some(store) = &self.store else { return false };
        if let Err(error) = store.set_removed(attempts.iter().map(|attempt| attempt.id), removed) {
            self.problem = Some(failure("Your attempts could not be changed: {}", &error));
            return false;
        }
        let session = self.session();
        for &Attempt { outcome, time, .. } in attempts.iter().filter(|attempt| attempt.session == session) {
            self.send(if removed { Command::Remove(outcome, time) } else { Command::Add(outcome, time) });
        }
        let live = self.now.attempts.iter().filter(|attempt| attempt.session.is_some());
        let latest = live.map(|attempt| attempt.id).max();
        if removed && attempts.iter().any(|attempt| Some(attempt.id) == latest) {
            self.records = Records::default();
        }
        self.load_attempts();
        self.find_runs();
        true
    }

    fn add_missed(&mut self, outcome: Outcome) {
        self.record(Ended { outcome, time: None, part_one: None, reached: None }, std::time::SystemTime::now());
        self.send(Command::Add(outcome, None));
    }

    fn export(&mut self, format: Format, ending: &str) {
        let text = store::export(&self.shown(), format);
        let chosen =
            rfd::FileDialog::new().add_filter(ending, &[ending]).set_file_name(format!("Ninji Attempts.{ending}")).save_file();
        if let Some(Err(error)) = chosen.map(|file| fs::write(file, text)) {
            self.problem = Some(failure("The export could not be saved: {}", &error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_make_room_for_the_buttons() {
        assert!(arrange(1100.0, &NARROWEST).0.is_empty());
        for room in 670..1400 {
            let (hidden, gap) = arrange(room as f32, &NARROWEST);
            let kept = NARROWEST.iter().enumerate().filter(|(column, _)| !hidden.contains(column));
            assert!(gap >= LEAST_GAP);
            assert!(EDGE + kept.map(|(_, width)| width + gap).sum::<f32>() + ACTIONS <= room as f32 + 0.1);
        }
    }
}
