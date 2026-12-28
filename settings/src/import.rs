use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{self, Ui};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::control::{Found, Scanned};
use ninji_tracker::library::{named_time, saved_at};
use ninji_tracker::overlay::LEVEL;
use ninji_tracker::recording::background;

use crate::Window;
use crate::matching::{Match, line_up, matched};
use crate::store::Recorded;
use crate::theme::{main_button, row};
use crate::watch::pick_video;
use crate::words::{failure, fill, say};

const FOLDER: &str = "import";

type Dated = (Found, Recorded);

pub struct Import {
    child: Child,
    lines: Receiver<Scanned>,
    video: PathBuf,
    length: u32,
    reached: u32,
    found: Vec<Found>,
    is_done: bool,
    has_failed: bool,
    new: Option<Vec<Dated>>,
}

impl Import {
    fn start(program: &Path, ffmpeg: &Path, video: PathBuf, folder: &Path, window: egui::Context) -> io::Result<Self> {
        let output = folder.join(FOLDER);
        drop(fs::remove_dir_all(&output));
        let mut command = background(program);
        command.arg("scan").arg(ffmpeg).arg(&video).arg(output).arg(folder.join(LEVEL));
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (sender, lines) = mpsc::channel();
        if let Some(output) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok).filter_map(|line| Scanned::read(&line)) {
                    if sender.send(line).is_err() {
                        break;
                    }
                    window.request_repaint();
                }
                drop(sender);
                window.request_repaint();
            });
        }
        Ok(Self { child, lines, video, length: 0, reached: 0, found: Vec::new(), is_done: false, has_failed: false, new: None })
    }

    fn receive(&mut self) {
        while !self.is_done {
            match self.lines.try_recv() {
                Ok(Scanned::Length(seconds)) => self.length = seconds,
                Ok(Scanned::Reached(second)) => self.reached = second,
                Ok(Scanned::Found(found)) => self.found.push(found),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.is_done = true;
                    self.has_failed = !self.child.wait().is_ok_and(|ended| ended.success());
                }
            }
        }
    }

    fn progress(&self) -> String {
        match (self.reached * 100).checked_div(self.length) {
            Some(percent) => fill("Reading Recording: {}%", &[&percent.min(100)]),
            None => say("Reading Recording").to_owned(),
        }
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
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Window {
    pub fn can_import(&self) -> bool {
        self.import.is_none() && self.now.level.is_some() && self.ffmpeg.is_some() && self.store.is_some()
    }

    pub fn choose_import(&mut self, context: &egui::Context) {
        let Some(ffmpeg) = &self.ffmpeg else { return };
        let Some(video) = pick_video(self.config.recordings.as_deref()) else { return };
        match Import::start(&self.program, ffmpeg, video, &self.folder, context.clone()) {
            Ok(import) => self.import = Some(import),
            Err(error) => self.problem = Some(failure("The recording could not be opened: {}", &error)),
        }
    }

    fn new_attempts(&mut self, import: &Import) -> Vec<Dated> {
        let Some(store) = &self.store else { return Vec::new() };
        let known = match store.known() {
            Ok(known) => known,
            Err(error) => {
                self.problem = Some(failure("Your attempts could not be read: {}", &error));
                return Vec::new();
            }
        };
        let shortest = self.config.shortest_attempt;
        let counts = |found: &&Found| found.ended.time.is_some_and(|time| found.ended.outcome.counts(time, shortest));
        let counted: Vec<Found> = import.found.iter().filter(counts).copied().collect();
        let starts = line_up(&known, &counted, &import.likely_starts(|local| store.to_utc(local)));
        let matches = matched(&known, &counted, &starts);
        let dated = counted.into_iter().zip(starts).zip(matches).filter_map(|((found, start), matched)| {
            let untimed = match matched {
                Match::Known => return None,
                Match::Untimed(attempt) => Some(attempt),
                Match::New => None,
            };
            let ended_at = start.map(|start| start + i64::from(found.second));
            Some((found, Recorded { ended: found.ended, ended_at, untimed }))
        });
        dated.collect()
    }

    pub fn show_import(&mut self, ui: &mut Ui) {
        let Some(mut import) = self.import.take() else { return };
        import.receive();
        ui.add_space(6.0);
        if !import.is_done {
            let mut cancelled = false;
            row(ui, |ui| {
                ui.spinner();
                ui.label(import.progress());
                cancelled = ui.button(say("Cancel")).clicked();
            });
            self.import = Some(import).filter(|_| !cancelled);
            return;
        }
        if import.has_failed {
            self.problem = Some(say("That recording could not be read, or it has no Ninji timer.").to_owned());
            return;
        }
        let new = import.new.take().unwrap_or_else(|| self.new_attempts(&import));
        let finishes = new.iter().filter(|(found, _)| found.ended.outcome == Outcome::Finished).count();
        let (mut adding, mut only_finishes, mut closed) = (false, false, false);
        row(ui, |ui| {
            if new.is_empty() {
                ui.label(say("No New Attempts"));
                closed = ui.button(say("Dismiss")).clicked();
                return;
            }
            ui.label(format!("{}: {finishes}", say("Finishes")));
            ui.label(format!("{}: {}", say("Death + Resets"), new.len() - finishes));
            adding = main_button(ui, say("Add All"));
            only_finishes = finishes > 0 && ui.button(say("Add Finishes")).clicked();
            closed = ui.button(say("Cancel")).clicked();
        });
        if adding || only_finishes {
            let wanted = |(found, _): &Dated| adding || found.ended.outcome == Outcome::Finished;
            self.add_recorded(&new.into_iter().filter(wanted).collect::<Vec<_>>());
        } else if !closed {
            import.new = Some(new);
            self.import = Some(import);
        }
    }

    fn add_recorded(&mut self, new: &[Dated]) {
        let output = self.folder.join(FOLDER);
        let Some(store) = &self.store else { return };
        let added = match store.add_recorded(new.iter().map(|&(_, recorded)| recorded)) {
            Ok(added) => added,
            Err(error) => {
                self.problem = Some(failure("An attempt could not be saved: {}", &error));
                return;
            }
        };
        for ((found, _), attempt) in new.iter().zip(added) {
            if let Some(path) = found.path {
                self.keep_path(&output, path, attempt);
            }
        }
        self.load_attempts();
        self.find_runs();
        drop(fs::remove_dir_all(output));
    }
}
