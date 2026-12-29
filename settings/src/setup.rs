use std::path::Path;

use eframe::egui::{self, Frame, Ui};
use ninji_tracker::config::{Against, LONGEST_IGNORED};
use ninji_tracker::control::Status;
use ninji_tracker::emulator::{self, label};
use ninji_tracker::language::Language;
use ninji_tracker::recording::background;

use crate::area::Picker;
use crate::theme::{
    SURFACE, location, main_button, main_button_when, note, room_for, row, row_button, section, step, title, title_with,
};
use crate::watch::choose_recordings;
use crate::words::{failure, fill, say};
use crate::{Page, Window, scrolling};

const NOTEPAD: &str = "C:/Windows/System32/notepad.exe";
const NO_VIDEO: &str = "No Video Yet";
const PICK_VIDEO: &str = "Pick your capture card or your emulator. Open the emulator first so it shows in the list.";
const FFMPEG_DOWNLOAD: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
pub const FFMPEG_STEPS: [&str; 3] = [
    "1. Download the zip. It comes from gyan.dev, one of the Windows builds ffmpeg.org links to.",
    "2. Right-click the zip, choose Extract All, and put it somewhere you'll keep it.",
    "3. Click Browse, open the bin folder inside, and pick ffmpeg.exe.",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Language { with_level: bool },
    Ffmpeg,
    GameVideo,
    Comparison,
    Recordings,
}

impl Step {
    pub fn needed(is_new: bool, has_ffmpeg: bool) -> Vec<Self> {
        let first = Self::Language { with_level: is_new };
        let all = [first, Self::Ffmpeg, Self::GameVideo, Self::Comparison, Self::Recordings];
        all.into_iter().filter(|&step| step != Self::Ffmpeg || !has_ffmpeg).collect()
    }
}

impl Window {
    pub fn setup(&mut self, ui: &mut Ui) {
        let frame = Frame::new().fill(SURFACE).inner_margin(26);
        egui::Panel::bottom("setup buttons").show_separator_line(false).frame(frame).show(ui, |ui| self.setup_buttons(ui));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            self.show_problem(ui);
            scrolling(ui, |ui| {
                title_with(ui, say("Set Up Ninji Tracker"), &fill("Step {} of {}", &[&(self.step + 1), &self.steps.len()]));
                match self.steps[self.step] {
                    Step::Language { with_level } => {
                        self.choose_language(ui);
                        if with_level {
                            step(ui, say("Current Ninji Level"), "");
                            self.choose_first_level(ui);
                        }
                        step(ui, say("Short Resets"), "");
                        self.ignore_short_resets(ui);
                        ui.add_space(22.0);
                        note(ui, say("You can change these in Settings at any time."));
                    }
                    Step::Ffmpeg => self.ffmpeg_source(ui),
                    Step::GameVideo => self.setup_video(ui),
                    Step::Comparison => {
                        step(ui, say("Compare Against"), "");
                        self.choose_first_comparison(ui);
                    }
                    Step::Recordings => self.recordings_source(ui, say("Recordings Folder")),
                }
            });
        });
    }

    fn setup_video(&mut self, ui: &mut Ui) {
        step(ui, say("Game Video"), if self.sees_game() { say("Configured") } else { "" });
        note(ui, say(PICK_VIDEO));
        self.choose_camera(ui);
        if self.needs_newer_ffmpeg && emulator::program(&self.config.camera).is_some() {
            self.get_ffmpeg(ui);
            self.choose_ffmpeg(ui);
        }
        self.show_game(ui);
    }

    fn choose_first_comparison(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.radio_value(&mut self.config.against, Against::LatestBest, say("Latest PB"));
        note(ui, say("Select this option to race against your latest personal best run tracked using this application."));
        ui.add_space(10.0);
        ui.radio_value(&mut self.config.against, Against::Recording, say("Recording"));
        note(ui, say("Select this option to race against any recording file."));
        if self.config.against == Against::Recording {
            self.choose_recording(ui);
        }
        self.map_progress(ui);
    }

    fn sees_game(&self) -> bool {
        self.picker.as_ref().is_some_and(Picker::has_picture)
    }

    fn setup_buttons(&mut self, ui: &mut Ui) {
        let is_last = self.step + 1 == self.steps.len();
        let ready = match self.steps[self.step] {
            Step::Ffmpeg => self.ffmpeg.is_some(),
            Step::GameVideo => self.sees_game(),
            Step::Comparison => self.config.against != Against::Recording || self.config.personal_best.is_some(),
            Step::Language { .. } | Step::Recordings => true,
        };
        ui.horizontal(|ui| {
            if self.step > 0 && ui.button(say("Back")).clicked() {
                self.step -= 1;
            } else if main_button_when(ui, ready, if is_last { say("Finish Setup") } else { say("Next") }) {
                if !is_last {
                    self.step += 1;
                } else {
                    self.config.set_up = true;
                    self.page = Page::Live;
                    self.picker = None;
                    self.restart(ui.ctx());
                }
            }
        });
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        title(ui, say("Settings"));
        self.choose_language(ui);
        self.ffmpeg_source(ui);
        self.video_source(ui);
        section(ui, say("Short Resets"));
        self.ignore_short_resets(ui);
        self.personal_bests(ui);
        self.recordings_source(ui, say("Recordings"));
        section(ui, say("Log"));
        if ui.button(say("Open Log")).clicked()
            && let Err(error) = background(Path::new(NOTEPAD)).arg(self.log.file()).spawn()
        {
            self.problem = Some(failure("The log could not be opened: {}", &error));
        }
        ui.add_space(20.0);
    }

    fn ignore_short_resets(&mut self, ui: &mut Ui) {
        row(ui, |ui| {
            let name = ui.label(say("Ignore Attempts Under"));
            let mut seconds = f64::from(self.config.shortest_attempt) / 100.0;
            let longest = f64::from(LONGEST_IGNORED) / 100.0;
            let value = egui::DragValue::new(&mut seconds).range(0.0..=longest).speed(0.1).max_decimals(1);
            if ui.add(value).labelled_by(name.id).changed() {
                self.config.shortest_attempt = (seconds * 100.0).round() as u32;
            }
            ui.label(say("Seconds"));
        });
    }

    fn choose_language(&mut self, ui: &mut Ui) {
        step(ui, say("Language"), "");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            for language in Language::ALL {
                ui.radio_value(&mut self.config.language, Some(language), language.name());
            }
        });
        ui.add_space(4.0);
    }

    fn recordings_source(&mut self, ui: &mut Ui, name: &str) {
        let mut recordings = self.config.recordings.clone();
        step(ui, name, if recordings.is_some() { say("Configured") } else { say("Optional") });
        note(ui, say("Record with OBS, Streamlabs or Meld? Pick the folder they save to, and you can watch your finished runs."));
        choose_recordings(ui, &mut recordings);
        self.use_recordings(recordings);
    }

    fn ffmpeg_source(&mut self, ui: &mut Ui) {
        step(ui, "FFmpeg", if self.ffmpeg.is_some() { say("Configured") } else { say("Not Configured") });
        note(ui, say("This tracker uses FFmpeg, a free video program, to read and analyze your video."));
        if self.ffmpeg.is_none() {
            self.get_ffmpeg(ui);
        }
        self.choose_ffmpeg(ui);
    }

    fn video_source(&mut self, ui: &mut Ui) {
        let state = match self.report.map(|report| report.status) {
            None | Some(Status::WaitingForCamera) => NO_VIDEO,
            Some(Status::LookingForTimer | Status::Counting) => "Configured",
            Some(status @ Status::ClockCutOff) => status.text(),
        };
        step(ui, say("Game Video"), say(state));
        note(ui, say(PICK_VIDEO));
        self.choose_camera(ui);
        if emulator::program(&self.config.camera).is_none() {
            self.choose_area(ui);
        } else if state == NO_VIDEO {
            note(ui, say("Click your game to carry on. Some emulators pause when you click another window."));
        }
    }

    fn choose_camera(&mut self, ui: &mut Ui) {
        let mut camera = self.config.camera.clone();
        let shown = if camera.is_empty() { say("Choose Game Video") } else { label(&self.config.camera) };
        let list = egui::ComboBox::from_id_salt("camera").width(320.0).selected_text(shown).show_ui(ui, |ui| {
            if self.cameras.is_empty() {
                ui.label(say("Nothing Found Yet"));
            }
            for found in &self.cameras {
                ui.selectable_value(&mut camera, found.clone(), label(found));
            }
        });
        if list.inner.is_some() {
            self.list_cameras(ui.ctx());
        }
        if self.needs_newer_ffmpeg && emulator::program(&self.config.camera).is_some() {
            note(ui, say("Your FFmpeg is too old to read an emulator. Get version 8.1 or newer, then pick it here."));
        }
        if camera != self.config.camera {
            self.receive(ui.ctx());
            self.config.camera = camera;
            self.picture_failed = false;
            self.use_area(None, ui.ctx());
            self.restart(ui.ctx());
        }
    }

    fn get_ffmpeg(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if main_button(ui, say("Download FFmpeg"))
            && let Err(error) = background(Path::new("C:/Windows/explorer.exe")).arg(FFMPEG_DOWNLOAD).spawn()
        {
            self.problem = Some(failure("Your browser could not be opened: {}", &error));
        }
        ui.add_space(6.0);
        for line in FFMPEG_STEPS {
            ui.label(say(line));
        }
        ui.add_space(10.0);
    }

    fn choose_ffmpeg(&mut self, ui: &mut Ui) {
        let place = self.ffmpeg.as_ref().map(|path| path.display().to_string());
        let browse = |ui: &mut Ui| {
            location(ui, place.as_deref(), say("Choose ffmpeg.exe"), room_for(ui, &[say("Browse")]));
            row_button(ui, say("Browse"))
        };
        let picked = ui.horizontal(browse).inner;
        if picked && let Some(path) = rfd::FileDialog::new().add_filter("FFmpeg", &["exe"]).pick_file() {
            self.config.ffmpeg = Some(path);
            self.find_ffmpeg(ui.ctx());
            self.restart(ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Step;

    #[test]
    fn level_and_ffmpeg_are_only_asked_for_when_missing() {
        let rest = [Step::GameVideo, Step::Comparison, Step::Recordings];
        let first = |with_level| Step::Language { with_level };
        assert_eq!(Step::needed(false, true), [&[first(false)], &rest[..]].concat());
        assert_eq!(Step::needed(false, false), [&[first(false), Step::Ffmpeg], &rest[..]].concat());
        assert_eq!(Step::needed(true, true), [&[first(true)], &rest[..]].concat());
    }
}
