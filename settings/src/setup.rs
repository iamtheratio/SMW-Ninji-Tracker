use std::path::Path;

use eframe::egui::{self, Ui};
use ninji_tracker::config::LONGEST_IGNORED;
use ninji_tracker::control::Status;
use ninji_tracker::emulator::{self, label};
use ninji_tracker::recording::background;

use crate::Window;
use crate::theme::{BUTTON, location, main_button, note, row, row_button, section, step, title};
use crate::watch::choose_recordings;

const NO_VIDEO: &str = "No Video Yet";
const FFMPEG_DOWNLOAD: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
const FFMPEG_STEPS: [&str; 3] = [
    "1. Download the zip. It comes from gyan.dev, one of the Windows builds ffmpeg.org links to.",
    "2. Right-click the zip, choose Extract All, and put it somewhere you'll keep it.",
    "3. Click Browse, open the bin folder inside, and pick ffmpeg.exe.",
];

impl Window {
    pub fn setup(&mut self, ui: &mut Ui) {
        title(ui, "Set Up Ninji Tracker");
        self.sources(ui, ["1. FFmpeg", "2. Game Video"]);
        step(ui, "3. Comparison Run", if self.config.personal_best.is_some() { "Configured" } else { "Optional" });
        note(ui, "Pick a recording of your personal best or the world record, or skip this and finish a run.");
        self.choose_recording(ui);
        step(ui, "4. Overlay", "");
        self.browser_source(ui);
        ui.add_space(28.0);
        if main_button(ui, "Finish Setup") {
            self.config.set_up = true;
        }
        ui.add_space(20.0);
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        title(ui, "Settings");
        self.sources(ui, ["FFmpeg", "Game Video"]);
        section(ui, "Short Resets");
        row(ui, |ui| {
            let name = ui.label("Ignore Attempts Under");
            let mut seconds = f64::from(self.config.shortest_attempt) / 100.0;
            let longest = f64::from(LONGEST_IGNORED) / 100.0;
            let value = egui::DragValue::new(&mut seconds).range(0.0..=longest).speed(0.1).max_decimals(1);
            if ui.add(value).labelled_by(name.id).changed() {
                self.config.shortest_attempt = (seconds * 100.0).round() as u32;
            }
            ui.label("Seconds");
        });
        let mut recordings = self.config.recordings.clone();
        step(ui, "Recordings", if recordings.is_some() { "Configured" } else { "Optional" });
        note(ui, "Record with OBS, Streamlabs or Meld? Pick the folder they save to, and you can watch your finished runs.");
        choose_recordings(ui, &mut recordings);
        self.use_recordings(recordings);
    }

    fn sources(&mut self, ui: &mut Ui, [ffmpeg, video]: [&str; 2]) {
        step(ui, ffmpeg, if self.ffmpeg.is_some() { "Configured" } else { "Not Configured" });
        note(ui, "This tracker uses FFmpeg, a free video program, to read and analyze your video.");
        if self.ffmpeg.is_none() {
            self.get_ffmpeg(ui);
        }
        self.choose_ffmpeg(ui);
        let state = match self.report.map(|report| report.status) {
            None | Some(Status::WaitingForCamera) => NO_VIDEO,
            Some(Status::LookingForTimer) => "Start a Run to Begin",
            Some(Status::Counting) => "Configured",
        };
        step(ui, video, state);
        note(ui, "Pick your capture card or your emulator. Open the emulator first so it shows in the list.");
        self.choose_camera(ui);
        if emulator::program(&self.config.camera).is_none() {
            self.choose_area(ui);
        } else if state == NO_VIDEO {
            note(ui, "Click your game to carry on. Some emulators pause when you click another window.");
        }
    }

    fn choose_camera(&mut self, ui: &mut Ui) {
        let mut camera = self.config.camera.clone();
        let list =
            egui::ComboBox::from_id_salt("camera").width(320.0).selected_text(label(&self.config.camera)).show_ui(ui, |ui| {
                for found in &self.cameras {
                    ui.selectable_value(&mut camera, found.clone(), label(found));
                }
            });
        if list.inner.is_some() {
            self.list_cameras(ui.ctx());
        }
        if self.needs_newer_ffmpeg && emulator::program(&self.config.camera).is_some() {
            note(ui, "Your FFmpeg is too old to read an emulator. Get version 8.1 or newer, then pick it above.");
        }
        if camera != self.config.camera {
            self.receive(ui.ctx());
            self.config.camera = camera;
            self.use_area(None, ui.ctx());
            self.restart(ui.ctx());
        }
    }

    fn get_ffmpeg(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if main_button(ui, "Download FFmpeg")
            && let Err(error) = background(Path::new("C:/Windows/explorer.exe")).arg(FFMPEG_DOWNLOAD).spawn()
        {
            self.problem = Some(format!("Your browser could not be opened: {error}"));
        }
        ui.add_space(6.0);
        for line in FFMPEG_STEPS {
            ui.label(line);
        }
        ui.add_space(10.0);
    }

    fn choose_ffmpeg(&mut self, ui: &mut Ui) {
        let place = self.ffmpeg.as_ref().map(|path| path.display().to_string());
        let browse = |ui: &mut Ui| {
            location(ui, place.as_deref(), "Choose ffmpeg.exe", BUTTON + 10.0);
            row_button(ui, "Browse")
        };
        let picked = ui.horizontal(browse).inner;
        if picked && let Some(path) = rfd::FileDialog::new().add_filter("FFmpeg", &["exe"]).pick_file() {
            self.config.ffmpeg = Some(path);
            self.find_ffmpeg(ui.ctx());
            self.restart(ui.ctx());
        }
    }
}
