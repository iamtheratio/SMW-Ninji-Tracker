use std::time::SystemTime;

use eframe::egui::{self, RichText, Ui};
use ninji_tracker::bests::{Bests, FULL_RUN, Origin, PART_ONE, PART_TWO, Records};
use ninji_tracker::config::read_time;
use ninji_tracker::look::BESTS;

use crate::store::{Attempt, MISSED, shown};
use crate::theme::{INK, QUIET, display, row};
use crate::words::{failure, say};
use crate::{Window, unix_seconds};

pub const TYPED: [usize; 3] = [PART_ONE, PART_TWO, FULL_RUN];
const TIME_WIDTH: f32 = 84.0;

fn still_needed(typed: Bests, has_game: bool, saved: Bests) -> Bests {
    std::array::from_fn(|index| typed[index].filter(|&time| !has_game && saved[index].is_none_or(|saved| time < saved)))
}

impl Window {
    pub fn bests(&self) -> Bests {
        self.records.shown(self.known_bests())
    }

    pub fn known_bests(&self) -> Bests {
        self.now.known_bests(&self.config)
    }

    pub fn settle_bests(&mut self) {
        if self.config.bests_from.is_none() {
            self.config.bests_since = self.level_began();
            self.load_attempts();
            self.config.bests = still_needed(self.config.bests, self.config.game_bests.is_some(), self.now.tracked_bests);
            self.config.bests_from = Some(Origin::default());
        }
        self.now.show_typed_bests(&self.config);
    }

    fn level_began(&self) -> i64 {
        if self.now.level.is_none() {
            let now = unix_seconds(SystemTime::now()).filter(|_| self.config.game_bests.is_some());
            return now.unwrap_or(self.config.bests_since);
        }
        let is_from_here = |attempt: &&Attempt| self.now.runs.iter().any(|&(run, _)| run == attempt.id);
        let earlier = self.now.attempts.iter().take_while(|attempt| !is_from_here(attempt));
        let from_another_level = earlier.filter(|attempt| self.now.fitting.is_from_another_level(attempt.id)).last();
        from_another_level.and_then(|attempt| attempt.ended).map_or(self.config.bests_since, |ended| ended.unix + 1)
    }

    pub fn personal_bests(&mut self, ui: &mut Ui) {
        ui.add_space(22.0);
        row(ui, |ui| {
            ui.label(RichText::new(say("Personal Bests")).font(display(20.0)).color(INK));
            ui.add_space(12.0);
            self.level_name(ui);
            self.level_button(ui, say("Change Number"), false);
        });
        self.show_level_form(ui);
        let (config, data) = (&mut self.config, &mut self.now);
        let (mut picked, mut has_typed) = (None, false);
        egui::Grid::new("personal bests").num_columns(4).spacing([28.0, 10.0]).show(ui, |ui| {
            ui.label("");
            for index in TYPED {
                ui.label(RichText::new(say(BESTS[index])).color(QUIET));
            }
            ui.end_row();
            for origin in Origin::ALL {
                let name = match origin {
                    Origin::Fastest => say("Fastest of Both"),
                    Origin::Game => say("Game Screen"),
                    Origin::Saved => say("Saved Attempts"),
                };
                if ui.radio_value(&mut config.bests_from, Some(origin), name).changed() {
                    picked = Some(origin);
                }
                let times = origin.bests(config.game_bests, data.tracked_bests);
                for index in TYPED {
                    ui.label(shown(times[index]));
                }
                ui.end_row();
            }
            let name = ui.label(say("Your Own Time"));
            for index in TYPED {
                let text = &mut data.typed_bests[index];
                let typed = egui::TextEdit::singleline(text).hint_text(MISSED).desired_width(TIME_WIDTH);
                if ui.add(typed).labelled_by(name.id).changed() {
                    config.bests[index] = read_time(text);
                    config.typed_at[index] = unix_seconds(SystemTime::now()).unwrap_or(0);
                    has_typed = true;
                }
            }
            ui.end_row();
        });
        ui.add_space(4.0);
        if data.typed_bests.iter().any(|text| !text.trim().is_empty() && read_time(text).is_none()) {
            ui.label(say("Type each time in seconds, like 29.86."));
        }
        if picked.is_none() && !has_typed {
            return;
        }
        if let Some(Err(error)) = self.store.as_ref().map(|store| data.read_later_bests(store, config)) {
            self.problem = Some(failure("Your best times could not be read: {}", &error));
        }
        self.records = Records::default();
        if picked == Some(Origin::Game) && self.config.old_game_bests.take().is_some() {
            self.config.game_bests = self.config.game_bests.or(self.game_seen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::still_needed;

    #[test]
    fn times_typed_in_an_older_version_only_stay_when_nothing_better_is_known() {
        let (typed, saved) = ([Some(1360), Some(1600), None, Some(2980)], [Some(1354), None, None, Some(2986)]);
        assert_eq!(still_needed(typed, false, saved), [None, Some(1600), None, Some(2980)]);
        assert_eq!(still_needed(typed, true, saved), [None; 4]);
    }
}
