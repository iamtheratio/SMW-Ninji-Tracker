use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};

use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Frame, Layout, ProgressBar, Ui};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::control::{Command, Ended, Found, Scanned};
use ninji_tracker::level::Level;
use ninji_tracker::library::{named_time, saved_at};
use ninji_tracker::overlay::{ENDED, LEVEL, ended_file, level_file, run_file, write_level};
use ninji_tracker::proof::CUT_OFF;
use ninji_tracker::recording::unhurried;

use crate::compare::KnownLevel;
use crate::log::Log;
use crate::matching::{Match, is_only_match, line_up, matched};
use crate::store::Recorded;
use crate::theme::{SIDEBAR, duration, main_button, row};
use crate::watch::pick_video;
use crate::words::{failure, fill, say};
use crate::{Window, lines_of};

const FOLDER: &str = "import";
const LONGEST_REASON: u64 = 2000;
const BAR: f32 = 24.0;
const ALMOST: f32 = 0.99;
const CLEARLY_LONGER: u64 = 1000;
const FOUND_SHOWN: Duration = Duration::from_millis(1500);

type Dated = (Found, Recorded);

#[derive(Default)]
struct New {
    fitting: Vec<Dated>,
    elsewhere: Vec<Dated>,
    updates: Vec<Dated>,
}

pub struct Import {
    child: Child,
    lines: Receiver<Scanned>,
    video: PathBuf,
    length: u32,
    reached: u32,
    seen: Vec<(Outcome, u32)>,
    doing: Option<&'static str>,
    last_found: Option<(usize, Instant)>,
    found: Vec<Found>,
    unread: u32,
    is_done: bool,
    has_failed: bool,
    is_refused: bool,
    is_proven: bool,
    is_added: bool,
    new: Option<New>,
    log: Log,
}

fn panel() -> Frame {
    Frame::new().fill(SIDEBAR).inner_margin(12).corner_radius(4)
}

impl Import {
    pub fn start(
        program: &Path,
        ffmpeg: &Path,
        video: PathBuf,
        output: &Path,
        folder: &Path,
        window: egui::Context,
    ) -> io::Result<Self> {
        drop(fs::remove_dir_all(output.join(ENDED)));
        drop(fs::remove_file(output.join(LEVEL)));
        let mut command = unhurried(program);
        command.arg("scan").arg(ffmpeg).arg(&video).arg(output).arg(folder.join(LEVEL));
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let lines = lines_of(child.stdout.take(), |line| Scanned::read(&line), move || window.request_repaint());
        Ok(Self {
            child,
            lines,
            video,
            length: 0,
            reached: 0,
            seen: Vec::new(),
            doing: None,
            last_found: None,
            found: Vec::new(),
            unread: 0,
            is_done: false,
            has_failed: false,
            is_refused: false,
            is_proven: false,
            is_added: false,
            new: None,
            log: Log::new(folder),
        })
    }

    pub fn is_done(&self) -> bool {
        self.is_done
    }

    pub fn has_unadded(&mut self) -> bool {
        self.receive();
        let has_new =
            self.new.as_ref().is_none_or(|new| ![&new.fitting, &new.elsewhere, &new.updates].into_iter().all(Vec::is_empty));
        !self.has_failed && has_new
    }

    pub fn receive(&mut self) {
        while !self.is_done {
            match self.lines.try_recv() {
                Ok(Scanned::Length(seconds)) => self.length = seconds,
                Ok(Scanned::Reached(second)) => self.reached = second,
                Ok(Scanned::Seen(outcome, time)) => self.seen.push((outcome, time)),
                Ok(Scanned::Unread(seconds)) => self.unread = seconds,
                Ok(Scanned::BuildingMap) => self.doing = Some("Building Map..."),
                Ok(Scanned::Refused) => self.is_refused = true,
                Ok(Scanned::Proven) => self.is_proven = true,
                Ok(Scanned::Processing) => self.doing = Some("Processing Attempts..."),
                Ok(Scanned::Found(found)) => self.found.push(found),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.is_done = true;
                    self.has_failed = !self.child.wait().is_ok_and(|ended| ended.success());
                    self.note_result();
                }
            }
        }
    }

    fn note_result(&mut self) {
        if self.has_failed {
            let mut reason = String::new();
            if let Some(errors) = self.child.stderr.take() {
                drop(errors.take(LONGEST_REASON).read_to_string(&mut reason));
            }
            self.log.write(&format!("Import: failed at second {} of {}\n{reason}", self.reached, self.length));
        } else {
            let (found, unread) = (self.found.len(), self.unread);
            self.log.write(&format!("Import: finished, {found} attempts and resets found, {unread} seconds unreadable"));
        }
    }

    fn doing(&mut self, counted: usize) -> String {
        if counted > self.last_found.map_or(0, |(count, _)| count) {
            self.last_found = Some((counted, Instant::now()));
        }
        let just_found = self.last_found.filter(|(_, at)| at.elapsed() < FOUND_SHOWN);
        match (self.doing, just_found) {
            (Some(doing), _) => say(doing).to_owned(),
            (None, Some((count, _))) => fill("Found Attempt {}...", &[&count]),
            (None, None) if self.reached == 0 => say("Initializing...").to_owned(),
            (None, None) => say("Scanning Video...").to_owned(),
        }
    }

    fn show_progress(&mut self, ui: &mut Ui, shortest: u32) -> bool {
        let counted = self.seen.iter().filter(|&&(outcome, time)| outcome.counts(time, shortest)).count();
        let doing = self.doing(counted);
        let mut cancelled = false;
        row(ui, |ui| {
            ui.label(doing);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                cancelled = ui.button(say("Cancel")).clicked();
                ui.label(fill("Attempts Found: {}", &[&counted]));
            });
        });
        let part = (self.reached as f32 / self.length.max(1) as f32).min(ALMOST);
        let bar = ProgressBar::new(part).desired_height(BAR).corner_radius(4);
        ui.add(if self.length > 0 { bar.text(format!("{}%", (part * 100.0) as u32)) } else { bar });
        cancelled
    }

    fn likely_starts(&self, to_utc: impl Fn(i64) -> i64) -> Vec<i64> {
        let length = i64::from(if self.length > 0 { self.length } else { self.reached });
        let named = named_time(&self.video).map(to_utc);
        let saved = saved_at(&self.video);
        let is_replay = self.video.file_stem().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with("replay"));
        let ended = named.map(|named| named - length);
        let named = if is_replay { [ended, named] } else { [named, ended] };
        named.into_iter().chain([saved.map(|saved| saved - length)]).flatten().collect()
    }
}

impl Drop for Import {
    fn drop(&mut self) {
        if !self.is_done {
            self.log.write(&format!("Import: stopped at second {} of {}", self.reached, self.length));
        }
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Window {
    pub fn import_folder(&self) -> PathBuf {
        self.folder.join(FOLDER).join(self.config.level.unwrap_or_default().to_string())
    }

    pub fn can_import(&self) -> bool {
        self.import.is_none() && self.ffmpeg.is_some() && self.store.is_some()
    }

    pub fn choose_import(&mut self, context: &egui::Context) {
        let Some(ffmpeg) = &self.ffmpeg else { return };
        let Some(video) = pick_video(self.config.recordings.as_deref()) else { return };
        let name = video.file_name().unwrap_or_default().to_string_lossy();
        let megabytes = fs::metadata(&video).map_or(0, |details| details.len() >> 20);
        self.log.write(&format!("Import: started, {name}, {megabytes} MB"));
        match Import::start(&self.program, ffmpeg, video, &self.import_folder(), &self.folder, context.clone()) {
            Ok(import) => self.import = Some(import),
            Err(error) => self.problem = Some(failure("The recording could not be opened: {}", &error)),
        }
    }

    fn new_attempts(&mut self, import: &Import) -> Option<[Vec<Dated>; 2]> {
        let store = self.store.as_ref()?;
        let known = match store.known() {
            Ok(known) => known,
            Err(error) => {
                self.problem = Some(failure("Your attempts could not be read: {}", &error));
                return None;
            }
        };
        let shortest = self.config.shortest_attempt;
        let counts = |found: &&Found| found.ended.time.is_some_and(|time| found.ended.outcome.counts(time, shortest));
        let counted: Vec<Found> = import.found.iter().filter(counts).copied().collect();
        let starts = line_up(&known, &counted, &import.likely_starts(|local| store.to_utc(local)));
        let matches = matched(&known, &counted, &starts);
        let (mut new, mut updates) = (Vec::new(), Vec::new());
        for (index, (&found, &matched)) in counted.iter().zip(&matches).enumerate() {
            let ended_at = starts[index].map(|start| start + i64::from(found.second));
            let update = |attempt| (found, Recorded { ended: found.ended, ended_at: None, known: Some(attempt) });
            match matched {
                Match::New => new.push((found, Recorded { ended: found.ended, ended_at, known: None })),
                Match::Untimed(attempt) => new.push((found, Recorded { ended: found.ended, ended_at, known: Some(attempt) })),
                Match::Known(attempt) if self.has_longer_line(&found, attempt) => updates.push(update(attempt)),
                Match::Changed(attempt) if import.is_proven && is_only_match(&known, &counted, &starts, index) => {
                    updates.push(update(attempt));
                }
                Match::Known(_) | Match::Changed(_) | Match::Skipped => {}
            }
        }
        updates.retain(|(found, _)| found.path.is_some());
        Some([new, updates])
    }

    fn has_longer_line(&self, found: &Found, attempt: i64) -> bool {
        let size = |file: PathBuf| fs::metadata(file).map_or(0, |file| file.len());
        let ours = size(run_file(&self.folder, attempt));
        found.path.is_some_and(|path| size(ended_file(&self.import_folder(), path)) > ours + CLEARLY_LONGER)
    }

    fn is_other_level(&self, map: &Level) -> bool {
        let others = self.levels.iter().filter(|level| Some(level.id) != self.config.level);
        others.filter_map(|level| Level::load(&level_file(&self.folder, level.id))).any(|other| other.is_same_level(map))
    }

    fn sorted(&mut self, import: &Import) -> Option<New> {
        let [new, updates] = self.new_attempts(import)?;
        let built = Level::load(&self.import_folder().join(LEVEL));
        if self.now.level.is_none() && built.is_none() {
            return Some(New { fitting: new, updates, ..New::default() });
        }
        if self.now.level.is_none() && built.is_some_and(|map| self.is_other_level(&map)) {
            return Some(New { elsewhere: new, ..New::default() });
        }
        let (fitting, elsewhere) = new.into_iter().partition(|(found, _)| found.path.is_some());
        Some(New { fitting, elsewhere, updates })
    }

    fn sort(&mut self, import: &Import) -> Option<New> {
        let new = self.sorted(import)?;
        let New { fitting, elsewhere, updates } = &new;
        let counts = [fitting, elsewhere, updates].map(Vec::len);
        self.log.write(&format!("Import: {} new, {} from another level, {} to update", counts[0], counts[1], counts[2]));
        Some(new)
    }

    pub fn show_import(&mut self, ui: &mut Ui) {
        let Some(mut import) = self.import.take() else { return };
        import.receive();
        ui.add_space(6.0);
        if !import.is_done {
            let shortest = self.config.shortest_attempt;
            let cancelled = panel().show(ui, |ui| import.show_progress(ui, shortest)).inner;
            self.import = Some(import).filter(|_| !cancelled);
            return;
        }
        if import.has_failed {
            let unread = say("That recording could not be read, or it has no Ninji timer.");
            self.problem = Some(if import.is_refused { say(CUT_OFF) } else { unread }.to_owned());
            return;
        }
        let Some(sorted) = import.new.take().or_else(|| self.sort(&import)) else {
            let mut closed = false;
            panel().show(ui, |ui| closed = ui.button(say("Cancel")).clicked());
            self.import = Some(import).filter(|_| !closed);
            return;
        };
        let New { fitting: new, elsewhere, updates } = sorted;
        let is_empty = new.is_empty() && updates.is_empty();
        let is_elsewhere = is_empty && !elsewhere.is_empty();
        let finishes = new.iter().filter(|(found, _)| found.ended.outcome == Outcome::Finished).count();
        let (mut adding, mut only_finishes, mut closed, mut adding_anyway) = (false, false, false, false);
        let choices = |ui: &mut Ui| {
            if is_elsewhere && !import.is_added {
                ui.label(say("That recording is from another level."));
            } else if is_empty && !is_elsewhere {
                ui.label(say("No New Attempts"));
            } else if !new.is_empty() {
                ui.label(format!("{}: {finishes}", say("Finishes")));
                ui.label(format!("{}: {}", say("Death + Resets"), new.len() - finishes));
            }
            if !updates.is_empty() {
                ui.label(format!("{}: {}", say("Attempts to Update"), updates.len()));
            }
            if (!is_elsewhere || import.is_added) && !elsewhere.is_empty() {
                ui.label(format!("{}: {}", say("From Another Level"), elsewhere.len()));
            }
            if import.unread > 0 {
                ui.label(fill("Unreadable Video: {}", &[&duration(u64::from(import.unread))]));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                closed = ui.button(if is_empty { say("Dismiss") } else { say("Cancel") }).clicked();
                only_finishes = finishes > 0 && ui.button(say("Add Finishes")).clicked();
                let add = if new.is_empty() { say("Update") } else { say("Add All") };
                adding = !is_empty && main_button(ui, add);
                adding_anyway = is_elsewhere && ui.button(say("Add Anyway")).clicked();
            });
        };
        panel().show(ui, |ui| row(ui, choices));
        if adding_anyway {
            if !self.add_recorded(&elsewhere, ui.ctx()) {
                import.new = Some(New { elsewhere, ..New::default() });
                self.import = Some(import);
            }
        } else if adding || only_finishes {
            let wanted = |(found, _): &Dated| adding || found.ended.outcome == Outcome::Finished;
            let chosen: Vec<Dated> = new.iter().chain(&updates).filter(|dated| wanted(dated)).copied().collect();
            if !self.add_recorded(&chosen, ui.ctx()) {
                import.new = Some(New { fitting: new, elsewhere, updates });
                self.import = Some(import);
            } else if adding && !elsewhere.is_empty() {
                import.is_added = true;
                import.new = Some(New { elsewhere, ..New::default() });
                self.import = Some(import);
            }
        } else if closed && is_empty {
            drop(fs::remove_dir_all(self.import_folder()));
        } else if !closed {
            import.new = Some(New { fitting: new, elsewhere, updates });
            self.import = Some(import);
        }
    }

    fn use_imported_map(&mut self, output: &Path, context: &egui::Context) {
        if self.now.level.is_some() {
            return;
        }
        let Some(map) = Level::load(&output.join(LEVEL)) else { return };
        if let Err(error) = write_level(&self.folder, &map) {
            self.problem = Some(failure("That run could not be saved: {}", &error));
            return;
        }
        self.now.level = KnownLevel::load(&self.folder, context);
        let look = &mut self.config.look;
        look.height = look.height.max(look.best_height());
        self.restart(context);
    }

    fn correct_live(&mut self, new: &[Dated]) {
        let session = self.session();
        let updated: Vec<(i64, Ended)> = new.iter().filter_map(|(_, new)| Some((new.known?, new.ended))).collect();
        for &(id, Ended { outcome, time, .. }) in &updated {
            let before = self.now.attempts.iter().find(|attempt| attempt.id == id && attempt.session == session);
            let changed = before.map(|before| (before.outcome, before.time)).filter(|&before| before != (outcome, time));
            if let Some((old_outcome, old_time)) = changed {
                self.send(Command::Remove(old_outcome, old_time));
                self.send(Command::Add(outcome, time));
            }
        }
        if !updated.is_empty() {
            self.forget_replays(&updated.iter().map(|&(id, _)| id).collect::<Vec<_>>());
            self.now.forget_paces();
        }
    }

    fn add_recorded(&mut self, new: &[Dated], context: &egui::Context) -> bool {
        let output = self.import_folder();
        let Some(store) = &self.store else { return false };
        let added = match store.add_recorded(new.iter().map(|&(_, recorded)| recorded)) {
            Ok(added) => added,
            Err(error) => {
                self.problem = Some(failure("An attempt could not be saved: {}", &error));
                return false;
            }
        };
        self.log.write(&format!("Import: {} added or updated", new.len()));
        for ((found, _), attempt) in new.iter().zip(added) {
            if let Some(path) = found.path {
                self.keep_path(&output, path, attempt);
            }
        }
        self.correct_live(new);
        self.use_imported_map(&output, context);
        self.load_attempts();
        self.find_runs();
        self.compared = None;
        drop(fs::remove_dir_all(output));
        true
    }
}
