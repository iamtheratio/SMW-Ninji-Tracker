use std::time::SystemTime;

use eframe::egui::{self, RichText, Ui};
use ninji_tracker::bests::{self, Bests, FULL_RUN, Origin, PART_ONE, PART_TWO, Records};
use ninji_tracker::config::read_time;
use ninji_tracker::look::BESTS;
use ninji_tracker::timer::clock;

use crate::store::{Attempt, MISSED, shown};
use crate::theme::{QUIET, section};
use crate::words::{failure, say};
use crate::{Window, unix_seconds};

const TYPED: [usize; 3] = [PART_ONE, PART_TWO, FULL_RUN];
const TIME_WIDTH: f32 = 84.0;

fn still_needed(typed: Bests, has_game: bool, saved: Bests) -> Bests {
    std::array::from_fn(|index| typed[index].filter(|&time| !has_game && saved[index].is_none_or(|saved| time < saved)))
}

impl Window {
    pub fn bests(&self) -> Bests {
        self.records.shown(self.known_bests())
    }

    pub fn known_bests(&self) -> Bests {
        bests::known(self.found_bests(self.config.bests_from.unwrap_or_default()), self.config.bests, self.later_bests)
    }

    fn found_bests(&self, origin: Origin) -> Bests {
        origin.bests(self.config.game_bests, self.tracked_bests)
    }

    pub fn settle_bests(&mut self) {
        if self.config.bests_from.is_none() {
            self.config.bests_since = self.level_began();
            self.load_attempts();
            self.config.bests = still_needed(self.config.bests, self.config.game_bests.is_some(), self.tracked_bests);
            self.config.bests_from = Some(Origin::default());
        }
        self.typed_bests = self.config.bests.map(|best| best.map(clock).unwrap_or_default());
    }

    fn level_began(&self) -> i64 {
        if self.level.is_none() {
            let now = unix_seconds(SystemTime::now()).filter(|_| self.config.game_bests.is_some());
            return now.unwrap_or(self.config.bests_since);
        }
        let is_from_here = |attempt: &&Attempt| self.runs.iter().any(|&(run, _)| run == attempt.id);
        let earlier = self.attempts.iter().take_while(|attempt| !is_from_here(attempt));
        let from_another_level = earlier.filter(|attempt| self.fitting.is_from_another_level(attempt.id)).last();
        from_another_level.and_then(|attempt| attempt.ended).map_or(self.config.bests_since, |ended| ended.unix + 1)
    }

    pub fn load_later_bests(&mut self) {
        self.later_bests = [None; 4];
        let Some(store) = &self.store else { return };
        for index in TYPED.into_iter().filter(|&index| self.config.bests[index].is_some()) {
            match store.bests(self.config.bests_since.max(self.config.typed_at[index])) {
                Ok(bests) => self.later_bests[index] = bests[index],
                Err(error) => self.problem = Some(failure("Your best times could not be read: {}", &error)),
            }
        }
    }

    pub fn forget_bests(&mut self) {
        self.config.bests_since = unix_seconds(SystemTime::now()).unwrap_or(self.config.bests_since);
        self.config.old_game_bests = self.game_seen.take().or(self.config.game_bests);
        self.config.game_bests = None;
        self.config.bests = [None; 4];
        self.typed_bests = Default::default();
        self.records = Records::default();
        self.load_attempts();
    }

    pub fn personal_bests(&mut self, ui: &mut Ui) {
        section(ui, say("Personal Bests"));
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
                if ui.radio_value(&mut self.config.bests_from, Some(origin), name).changed() {
                    self.records = Records::default();
                    if origin == Origin::Game && self.config.old_game_bests.take().is_some() {
                        self.config.game_bests = self.config.game_bests.or(self.game_seen);
                    }
                }
                let times = self.found_bests(origin);
                for index in TYPED {
                    ui.label(shown(times[index]));
                }
                ui.end_row();
            }
            let name = ui.label(say("Your Own Time"));
            for index in TYPED {
                let text = &mut self.typed_bests[index];
                let typed = egui::TextEdit::singleline(text).hint_text(MISSED).desired_width(TIME_WIDTH);
                if ui.add(typed).labelled_by(name.id).changed() {
                    self.config.bests[index] = read_time(text);
                    self.config.typed_at[index] = unix_seconds(SystemTime::now()).unwrap_or(0);
                    self.load_later_bests();
                    self.records = Records::default();
                }
            }
            ui.end_row();
        });
        ui.add_space(4.0);
        if self.typed_bests.iter().any(|text| !text.trim().is_empty() && read_time(text).is_none()) {
            ui.label(say("Type each time in seconds, like 29.86."));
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
