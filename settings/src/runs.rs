use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::thread;

use eframe::egui::{self, Ui};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::config::Against;
use ninji_tracker::control::Command;
use ninji_tracker::level::Level;
use ninji_tracker::overlay::{keep_ended, run_file, save_run};
use ninji_tracker::timeline::worst;
use ninji_tracker::timer::clock;
use ninji_tracker::trace::last_tries;

use crate::Window;
use crate::compare::KnownLevel;
use crate::levels::LevelData;
use crate::store::Attempt;
use crate::theme::{note, section};
use crate::words::{failure, fill, say};

const KEPT_MAP: &str =
    "Your finish didn't match this map, so the map wasn't changed. Press New Level on the Live page to start over.";

const READERS: usize = 8;

enum Fit {
    Same(u32),
    Other,
    Unclear,
}

#[derive(Default)]
pub struct Fitting {
    level: Option<u64>,
    fits: HashMap<i64, Fit>,
}

impl Fitting {
    fn learn(&mut self, folder: &Path, recorded: &Level, finishes: &[i64]) {
        let key = Some(recorded.key());
        if self.level != key {
            *self = Self { level: key, ..Self::default() };
        }
        let unread: Vec<i64> = finishes.iter().copied().filter(|attempt| !self.fits.contains_key(attempt)).collect();
        let read = |&attempt: &i64| {
            let fit = match Level::load(&run_file(folder, attempt)).filter(Level::is_whole_run) {
                Some(run) if recorded.is_same_level(&run) => Fit::Same(run.total),
                Some(_) => Fit::Other,
                None => Fit::Unclear,
            };
            (attempt, fit)
        };
        let part = unread.len().div_ceil(READERS).max(1);
        thread::scope(|scope| {
            let start = |part| scope.spawn(move || <[i64]>::iter(part).map(read).collect::<Vec<_>>());
            let readers: Vec<_> = unread.chunks(part).map(start).collect();
            self.fits.extend(readers.into_iter().flat_map(|reader| reader.join().unwrap_or_default()));
        });
    }

    fn forget(&mut self, attempt: i64) {
        self.fits.remove(&attempt);
    }

    fn total(&self, attempt: i64) -> Option<u32> {
        match self.fits.get(&attempt)? {
            Fit::Same(total) => Some(*total),
            Fit::Other | Fit::Unclear => None,
        }
    }

    pub fn is_from_another_level(&self, attempt: i64) -> bool {
        matches!(self.fits.get(&attempt), Some(Fit::Other))
    }
}

pub fn fastest(runs: &[(i64, u32)]) -> Option<i64> {
    runs.iter().rev().min_by_key(|&&(_, time)| time).map(|&(attempt, _)| attempt)
}

fn holds_best(runs: &[(i64, u32)], best: Option<u32>) -> bool {
    runs.iter().any(|&(_, time)| best.is_none_or(|best| time <= best))
}

fn choose(against: Against, has_recording: bool, runs: &[(i64, u32)], best: Option<u32>) -> Option<i64> {
    match against {
        Against::Recording if has_recording => None,
        Against::LatestBest if has_recording && !holds_best(runs, best) => None,
        Against::Attempt(attempt) if runs.iter().any(|&(run, _)| run == attempt) => Some(attempt),
        _ => fastest(runs),
    }
}

pub fn describe(attempt: &Attempt) -> String {
    let time = attempt.time.map(clock).unwrap_or_default();
    let date = attempt.date.as_deref().unwrap_or(say("Unknown Date"));
    fill("Attempt {}: {}, {}", &[&attempt.id, &time, &date])
}

impl LevelData {
    pub fn find_runs(&mut self, folder: &Path, viewable: &HashSet<i64>) {
        let Some(known) = &self.level else {
            self.runs.clear();
            self.worst = None;
            return;
        };
        let is_saved = |attempt: &&Attempt| attempt.outcome == Outcome::Finished && viewable.contains(&attempt.id);
        let finishes: Vec<i64> = self.attempts.iter().filter(is_saved).map(|attempt| attempt.id).collect();
        self.fitting.learn(folder, &known.recorded, &finishes);
        let total = |&attempt: &i64| self.fitting.total(attempt).map(|total| (attempt, total));
        self.runs = finishes.iter().filter_map(total).collect();
        self.find_worst(folder);
    }

    pub fn find_worst(&mut self, folder: &Path) {
        let latest = self.runs.last().and_then(|&(attempt, _)| Level::load(&run_file(folder, attempt)));
        self.worst = self
            .level
            .as_ref()
            .zip(latest)
            .and_then(|(known, run)| worst(&last_tries(&known.level, &run), &last_tries(&known.level, &known.level)));
    }
}

impl Window {
    pub fn find_runs(&mut self) {
        self.now.find_runs(&self.folder, &self.viewable);
    }

    pub fn keep_run(&mut self, attempt: i64, is_finish: bool) {
        let Some(number) = self.kept.take() else { return };
        self.keep_path(&self.folder.clone(), number, attempt);
        if is_finish {
            self.find_runs();
        }
    }

    pub fn keep_path(&mut self, from: &Path, number: u32, attempt: i64) {
        match keep_ended(from, &self.folder, number, attempt) {
            Ok(()) => {
                self.now.fitting.forget(attempt);
                self.viewable.insert(attempt);
            }
            Err(error) => self.problem = Some(failure("That run could not be saved: {}", &error)),
        }
    }

    fn save_run(&mut self, attempt: i64, run: &Level) {
        if let Err(error) = save_run(&self.folder, attempt, run) {
            self.problem = Some(failure("That run could not be saved for comparing: {}", &error));
        } else {
            self.now.fitting.forget(attempt);
            self.viewable.insert(attempt);
        }
        self.find_runs();
    }

    pub fn use_new_map(&mut self, context: &egui::Context) {
        self.now.level = KnownLevel::load(&self.folder, context);
        self.compared = None;
        let Some(run) = self.now.level.as_ref().map(|known| known.recorded.run()) else { return };
        let look = &mut self.config.look;
        look.height = look.height.max(look.best_height());
        let made_from = |attempt: &&Attempt| attempt.outcome == Outcome::Finished && attempt.time == Some(run.total);
        match self.now.attempts.iter().rev().find(made_from).map(|attempt| attempt.id) {
            Some(attempt) => self.save_run(attempt, &run),
            None => self.find_runs(),
        }
    }

    pub fn use_regenerated_map(&mut self, is_same_level: bool, context: &egui::Context) {
        self.config.regenerate_map = false;
        if is_same_level {
            self.now.level = KnownLevel::load(&self.folder, context);
            self.compared = None;
            self.find_runs();
        } else {
            self.problem = Some(say(KEPT_MAP).to_owned());
        }
    }

    pub fn chosen_run(&self) -> Option<i64> {
        choose(self.config.against, self.config.personal_best.is_some(), &self.now.runs, self.full_run_best())
    }

    fn full_run_best(&self) -> Option<u32> {
        self.bests()[3]
    }

    fn describe_best(&self) -> String {
        let chosen = self.chosen_run().and_then(|run| self.now.attempts.iter().find(|attempt| attempt.id == run));
        let raced = chosen.map_or_else(|| say("your recording").to_owned(), describe);
        match self.full_run_best().filter(|&best| !holds_best(&self.now.runs, Some(best))) {
            Some(best) => fill("Your {} PB has no saved run, so you're racing {} until you beat it.", &[&clock(best), &raced]),
            None => raced,
        }
    }

    pub fn keep_comparison(&mut self) {
        let chosen = self.chosen_run();
        if self.compared == Some(chosen) || self.tracker.is_none() {
            return;
        }
        let Some(known) = &mut self.now.level else { return };
        let run = chosen.and_then(|attempt| Level::load(&run_file(&self.folder, attempt)));
        known.follow_run(run.as_ref());
        self.line.clear();
        self.compared = Some(chosen);
        self.now.find_worst(&self.folder);
        self.send(Command::Compare(chosen));
    }

    pub fn choose_comparison(&mut self, ui: &mut Ui) {
        section(ui, say("Compare Against"));
        let picked = match self.config.against {
            Against::Attempt(attempt) => attempt,
            _ => self.now.runs.last().map_or(0, |&(attempt, _)| attempt),
        };
        let against = &mut self.config.against;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            ui.radio_value(against, Against::Recording, say("Recording"));
            ui.radio_value(against, Against::LatestBest, say("Latest PB"));
            ui.radio_value(against, Against::Attempt(picked), say("Another Finished Run"));
        });
        ui.add_space(8.0);
        if self.config.against == Against::Recording {
            self.choose_recording(ui);
            return;
        }
        if self.config.against == Against::LatestBest && (self.config.personal_best.is_some() || !self.now.runs.is_empty()) {
            note(ui, &self.describe_best());
            return;
        }
        if self.now.runs.is_empty() {
            note(ui, say("Finish a run to compare against it. Each finish from now on is saved."));
            return;
        }
        let finished = |id: i64| self.now.attempts.iter().find(|attempt| attempt.id == id);
        let shown = self.chosen_run().and_then(finished).map(describe).unwrap_or_default();
        let against = &mut self.config.against;
        egui::ComboBox::from_id_salt("against").width(320.0).selected_text(shown).show_ui(ui, |ui| {
            for attempt in self.now.runs.iter().rev().filter_map(|&(run, _)| finished(run)) {
                ui.selectable_value(against, Against::Attempt(attempt.id), describe(attempt));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Against, choose};

    #[test]
    fn a_choice_always_leads_to_a_run_that_exists() {
        let runs = [(4, 3154), (9, 2986), (12, 2986), (20, 3374)];
        assert_eq!(choose(Against::Recording, true, &runs, Some(2986)), None);
        assert_eq!(choose(Against::Recording, false, &runs, Some(2986)), Some(12));
        assert_eq!(choose(Against::LatestBest, true, &runs, Some(2986)), Some(12));
        assert_eq!(choose(Against::LatestBest, true, &runs, None), Some(12));
        assert_eq!(choose(Against::LatestBest, true, &runs, Some(2972)), None);
        assert_eq!(choose(Against::LatestBest, false, &runs, Some(2972)), Some(12));
        assert_eq!(choose(Against::Attempt(4), true, &runs, Some(2972)), Some(4));
        assert_eq!(choose(Against::Attempt(5), true, &runs, Some(2972)), Some(12));
        assert_eq!(choose(Against::LatestBest, true, &[], Some(2972)), None);
        assert_eq!(choose(Against::LatestBest, true, &[(30, 2986), (12, 2986)], None), Some(12));
    }
}
