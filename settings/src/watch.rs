use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, Layout, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use ninji_tracker::attempts::Outcome;
use ninji_tracker::config::{PLAYBACK_SPEEDS, Watched};
use ninji_tracker::level::{Level, SCREEN};
use ninji_tracker::overlay::{LEVEL, run_file};
use ninji_tracker::reader::WATCH_LOG;
use ninji_tracker::recording::{FOOTAGE, Footage, background};
use ninji_tracker::replay::{RUN, Replay};
use ninji_tracker::timeline::{FRAMES_PER_SECOND, Timeline, gap_at, gaps};
use ninji_tracker::timer::{Place, clock};

use crate::compare::{KnownLevel, section_map};
use crate::map::{color, mark, rival};
use crate::store::{Attempt, result, shown};
use crate::theme::{
    ACCENT, INK, QUIET, SUNKEN, WHOLE, choice, display, location, main_button, note, room_for, row, row_button, section, title,
};
use crate::words::{self, failure, fill, say};
use crate::{Window, lines_of};

const FOLDER: &str = "watch";
const MOST_SCREENS: i32 = 40;
const AFTER_THE_END: u32 = 60;
const MOST_SKIPPED: u32 = 6;
const LONGEST_TICK: f64 = 0.1;
const MAP_ICON: f32 = 26.0;
const BETWEEN: f32 = 16.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    Recording,
    #[default]
    Attempt,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Start {
    section: usize,
    screen: i32,
}

impl Start {
    fn name(self) -> String {
        let section = self.section + 1;
        if self.screen == 0 {
            fill("Section {}", &[&section])
        } else {
            fill("Section {}, Screen {}", &[&section, &(self.screen + 1)])
        }
    }
}

struct Reading {
    child: Child,
    map: Option<PathBuf>,
    remember: Option<(PathBuf, u64)>,
    lines: Receiver<String>,
    trying: Option<String>,
    percent: Option<String>,
    answer: String,
}

impl Reading {
    fn start(
        program: &Path,
        mode: &str,
        given: &[&OsStr],
        map: Option<PathBuf>,
        saved: Option<PathBuf>,
        remember: Option<(PathBuf, u64)>,
    ) -> io::Result<Self> {
        let mut command = background(program);
        command.arg(mode).args(given).args(&map).args(saved);
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let lines = lines_of(child.stdout.take(), Some, || ());
        Ok(Self { child, map, remember, lines, trying: None, percent: None, answer: String::new() })
    }

    fn hear(&mut self, line: String) {
        if let Some(name) = line.strip_prefix("trying,") {
            self.trying = Some(name.to_owned());
            self.percent = None;
        } else if let Some(percent) = line.strip_prefix("read,") {
            self.percent = Some(format!("{percent}%"));
        } else {
            self.answer = line;
        }
    }

    fn listen(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            self.hear(line);
        }
    }

    fn hear_out(&mut self) {
        while let Ok(line) = self.lines.recv() {
            self.hear(line);
        }
    }

    fn progress(&self, doing: &str) -> String {
        [Some(doing), self.trying.as_deref(), self.percent.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("\n")
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

struct Loaded {
    run: Level,
    timeline: Timeline,
    video: PathBuf,
    place: Place,
    known: Option<Rc<KnownLevel>>,
    map: PathBuf,
    asked_for: Option<PathBuf>,
    is_finish: bool,
}

impl Loaded {
    fn beginning(&self, start: Start) -> Option<(u32, u32)> {
        match start {
            Start { section: 0, screen: 0 } => Some((self.timeline.start(), 0)),
            Start { section: 1, screen: 0 } => self.timeline.part_two(&self.run),
            Start { section, screen } => {
                let time = self.run.sections.get(section)?.time_at(screen * SCREEN)?;
                Some((self.timeline.frame_of(time), time))
            }
        }
    }

    fn origin(&self, start: Start) -> u32 {
        self.beginning(start).map_or(self.timeline.start(), |(frame, _)| frame)
    }
}

#[derive(Default)]
struct Side {
    kind: Kind,
    file: Option<PathBuf>,
    attempt: Option<i64>,
    listed: Option<Outcome>,
    reading: Option<Reading>,
    problem: Option<String>,
    loaded: Option<Loaded>,
    footage: Option<Footage>,
    waiting: Option<(u32, Vec<u8>)>,
    picture: Option<TextureHandle>,
    shown: Option<u32>,
    has_ended: bool,
}

impl Side {
    fn chosen(&self) -> Watched {
        let is_recording = self.kind == Kind::Recording;
        Watched { is_recording, listed: self.listed, attempt: self.attempt, file: self.file.clone() }
    }

    fn choose(&mut self, watched: &Watched) {
        self.kind = if watched.is_recording { Kind::Recording } else { Kind::Attempt };
        self.listed = watched.listed;
        self.attempt = watched.attempt;
        self.file = watched.file.clone().filter(|file| file.is_file());
    }

    fn stop(&mut self) {
        self.footage = None;
        self.waiting = None;
        self.shown = None;
        self.has_ended = false;
    }

    fn forget(&mut self) {
        self.stop();
        self.reading = None;
        self.problem = None;
        self.loaded = None;
        self.picture = None;
    }

    fn is_opening(&self) -> bool {
        self.footage.is_some() && self.shown.is_none() && !self.has_ended
    }

    fn open(&mut self, ffmpeg: &Path, frame: u32, step: u32) {
        let Some(loaded) = &self.loaded else { return };
        let footage = Footage::start(ffmpeg, &loaded.video, loaded.place, frame, step);
        self.stop();
        match footage {
            Ok(footage) => self.footage = Some(footage),
            Err(error) => self.problem = Some(failure("That recording could not be played: {}", &error)),
        }
    }

    fn show(&mut self, context: &egui::Context, name: &str, target: u32) -> bool {
        let Some(footage) = &self.footage else { return true };
        let mut newest = None;
        loop {
            if self.waiting.is_none() {
                match footage.next() {
                    Ok(frame) => self.waiting = Some(frame),
                    Err(TryRecvError::Disconnected) => self.has_ended = true,
                    Err(TryRecvError::Empty) => {}
                }
            }
            let is_due = |(frame, _): &mut (u32, Vec<u8>)| *frame <= target || (self.shown.is_none() && newest.is_none());
            match self.waiting.take_if(is_due) {
                Some(frame) => newest = Some(frame),
                None => break,
            }
        }
        if let Some((frame, color)) = newest {
            self.shown = Some(frame);
            let image = ColorImage::from_rgb(FOOTAGE, &color);
            match &mut self.picture {
                Some(picture) => picture.set(image, TextureOptions::LINEAR),
                None => self.picture = Some(context.load_texture(name, image, TextureOptions::LINEAR)),
            }
        }
        self.has_ended || self.waiting.is_some() || self.shown.is_some_and(|shown| shown >= target)
    }
}

pub struct Watch {
    sides: [Side; 2],
    is_ready: bool,
    level: Option<u64>,
    start: Start,
    wanted: Start,
    speed: u32,
    is_playing: bool,
    position: f64,
    ticked: Instant,
    needs_seek: bool,
    skips_frames: bool,
    gaps: Option<Vec<(u32, i32)>>,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            sides: Default::default(),
            is_ready: false,
            level: None,
            start: Start::default(),
            wanted: Start::default(),
            speed: 100,
            is_playing: false,
            position: 0.0,
            ticked: Instant::now(),
            needs_seek: false,
            skips_frames: false,
            gaps: None,
        }
    }
}

impl Watch {
    pub fn problems(&self) -> [Option<String>; 2] {
        self.sides.each_ref().map(|side| side.problem.clone())
    }

    fn pair(&self) -> Option<[&Loaded; 2]> {
        Some([self.sides[0].loaded.as_ref()?, self.sides[1].loaded.as_ref()?])
    }

    fn starts(&self) -> Vec<Start> {
        let loaded: Vec<&Loaded> = self.sides.iter().filter_map(|side| side.loaded.as_ref()).collect();
        let has_screens = loaded.len() == 1 || self.gaps.is_some();
        let screens = if has_screens { 0..MOST_SCREENS } else { 0..1 };
        let all = (0..2).flat_map(|section| screens.clone().map(move |screen| Start { section, screen }));
        all.filter(|&start| loaded.iter().all(|loaded| loaded.beginning(start).is_some())).collect()
    }

    fn is_loaded(&self) -> bool {
        self.sides.iter().any(|side| side.loaded.is_some())
    }

    fn length(&self) -> f64 {
        let hold = self.hold();
        let left = |loaded: &Loaded| loaded.timeline.steps_after(loaded.origin(self.start), hold) + AFTER_THE_END;
        f64::from(self.sides.iter().filter_map(|side| side.loaded.as_ref()).map(left).max().unwrap_or(0))
    }

    fn hold(&self) -> u32 {
        let loaded = self.sides.iter().filter_map(|side| side.loaded.as_ref());
        loaded.map(|loaded| loaded.timeline.hold_after(loaded.origin(self.start))).max().unwrap_or(0)
    }

    fn frame(&self, index: usize) -> u32 {
        self.frame_at(index, self.position)
    }

    fn frame_at(&self, index: usize, position: f64) -> u32 {
        let loaded = self.sides[index].loaded.as_ref();
        let frame =
            loaded.map_or(0, |loaded| loaded.timeline.frame_after(loaded.origin(self.start), position as u32, self.hold()));
        frame.min(loaded.map_or(0, |loaded| loaded.timeline.end() + AFTER_THE_END))
    }

    fn time(&self, index: usize) -> u32 {
        self.time_at(index, self.position)
    }

    fn time_at(&self, index: usize, position: f64) -> u32 {
        self.sides[index].loaded.as_ref().map_or(0, |loaded| loaded.timeline.time_at(self.frame_at(index, position)))
    }

    fn clocks_apart(&self, position: f64) -> i64 {
        i64::from(self.time_at(0, position)) - i64::from(self.time_at(1, position))
    }

    fn usual_distance(&self) -> i64 {
        let mut seen: Vec<i64> = (0..FRAMES_PER_SECOND).map(|position| self.clocks_apart(f64::from(position))).collect();
        seen.sort_unstable();
        let longest = seen.chunk_by(|one, other| one == other).max_by_key(|same| same.len());
        longest.map_or(0, |same| same[0])
    }

    fn matching(&self, from: f64, step: f64) -> f64 {
        let usual = self.usual_distance();
        let places = (0..MOST_SKIPPED).map(|count| (from + f64::from(count) * step).clamp(0.0, self.length()));
        places.into_iter().find(|&place| self.clocks_apart(place) == usual).unwrap_or(from.clamp(0.0, self.length()))
    }

    fn move_to(&mut self, position: f64) {
        self.position = position;
        self.needs_seek = true;
    }

    fn pause(&mut self) {
        self.is_playing = false;
    }

    fn play(&mut self) {
        self.is_playing = true;
        self.needs_seek |= self.speed > 100 && !self.skips_frames;
        if self.position >= self.length() {
            self.move_to(0.0);
        }
    }

    fn settle(&mut self) {
        self.pause();
        self.position = self.matching(self.position.floor(), 1.0);
        self.needs_seek |= self.skips_frames;
    }

    fn step(&mut self, frames: f64) {
        self.pause();
        self.position = self.matching(self.position.floor() + frames, frames);
        self.needs_seek |= frames < 0.0 || self.skips_frames;
    }

    pub fn leave(&mut self) {
        if self.is_playing || self.sides.iter().any(|side| side.footage.is_some()) {
            self.pause();
            self.sides.iter_mut().for_each(Side::stop);
            self.needs_seek = true;
        }
        for side in &mut self.sides {
            self.needs_seek |= side.problem.take().is_some();
        }
    }

    fn advance(&mut self, ffmpeg: &Path, context: &egui::Context) {
        let passed = self.ticked.elapsed().as_secs_f64().min(LONGEST_TICK);
        self.ticked = Instant::now();
        if !self.is_loaded() {
            return;
        }
        if self.needs_seek && !self.sides.iter().any(Side::is_opening) {
            self.needs_seek = false;
            self.skips_frames = self.is_playing && self.speed > 100;
            let step = if self.skips_frames { 2 } else { 1 };
            for index in 0..2 {
                let frame = self.frame(index);
                self.sides[index].open(ffmpeg, frame, step);
            }
        }
        let targets = [self.frame(0), self.frame(1)];
        let names = ["video-1", "video-2"];
        let ready: Vec<bool> = self
            .sides
            .iter_mut()
            .zip(names)
            .zip(targets)
            .map(|((side, name), target)| side.show(context, name, target))
            .collect();
        let is_opening = self.sides.iter().any(Side::is_opening);
        let is_ready = ready.iter().all(|&ready| ready);
        if self.is_playing && !self.needs_seek && !is_opening && is_ready {
            self.position += passed * f64::from(self.speed * FRAMES_PER_SECOND) / 100.0;
            if self.position >= self.length() {
                self.position = self.length();
                self.pause();
            }
        }
        if self.is_playing || self.needs_seek || is_opening || !is_ready {
            context.request_repaint();
        }
    }

    fn compare(&mut self) {
        let gaps = self
            .pair()
            .filter(|[ours, theirs]| ours.map == theirs.map)
            .map(|[ours, theirs]| gaps(&ours.run, &theirs.run, ours.is_finish && theirs.is_finish));
        self.gaps = gaps;
        self.start = if self.starts().contains(&self.wanted) { self.wanted } else { Start::default() };
        self.sides.iter_mut().for_each(Side::stop);
        self.pause();
        self.move_to(0.0);
    }

    fn controls(&mut self, ui: &mut Ui) {
        let length = self.length();
        row(ui, |ui| {
            if main_button(ui, if self.is_playing { say("Pause") } else { say("Play") }) {
                if self.is_playing { self.settle() } else { self.play() }
            }
            ui.add_space(12.0);
            for speed in PLAYBACK_SPEEDS {
                let name = format!("{}x", f64::from(speed) / 100.0);
                if choice(ui, &name, self.speed == speed) && self.speed != speed {
                    self.speed = speed;
                    self.needs_seek = true;
                }
            }
            ui.add_space(12.0);
            let mut start = self.start;
            let name = ui.label(say("Start From"));
            let list = egui::ComboBox::from_id_salt("start").width(200.0).selected_text(start.name()).show_ui(ui, |ui| {
                for place in self.starts() {
                    ui.selectable_value(&mut start, place, place.name());
                }
            });
            list.response.labelled_by(name.id);
            if start != self.start {
                (self.start, self.wanted) = (start, start);
                self.move_to(0.0);
            }
        });
        ui.add_space(8.0);
        row(ui, |ui| {
            let mut position = self.position;
            if row_button(ui, say("- Frame")) {
                self.step(-1.0);
            }
            ui.spacing_mut().slider_width = ui.available_width() - room_for(ui, &[say("+ Frame")]);
            if ui.add(egui::Slider::new(&mut position, 0.0..=length.max(1.0)).show_value(false)).changed() {
                self.move_to(self.matching(position.floor(), 1.0));
            }
            if row_button(ui, say("+ Frame")) {
                self.step(1.0);
            }
        });
    }

    fn show_gap(&self, ui: &Ui, row: Rect) {
        let Some(gaps) = &self.gaps else { return };
        let gap = gap_at(gaps, self.time(0));
        let beginnings = self.pair().map(|pair| pair.map(|loaded| loaded.beginning(self.start)));
        let ahead = beginnings.and_then(|[ours, theirs]| Some(ours?.1 as i32 - theirs?.1 as i32));
        let is_later = self.start != Start::default();
        let from_here = gap.zip(ahead).filter(|_| is_later).map(|(gap, ahead)| gap - ahead);
        let mut right = row.right();
        for (name, gap) in [(say("From Here"), from_here), (say("Gap"), gap)] {
            let Some(gap) = gap else { continue };
            let write = |right: f32, text: String, font, shade| {
                ui.painter().text(pos2(right, row.center().y), Align2::RIGHT_CENTER, text, font, shade).left()
            };
            right = write(right, signed(gap), display(22.0), color(Some(gap))) - 8.0;
            right = write(right, name.to_owned(), egui::TextStyle::Body.resolve(ui.style()), QUIET) - 20.0;
        }
    }
}

fn watch_folder(folder: &Path, index: usize) -> PathBuf {
    folder.join(FOLDER).join((index + 1).to_string())
}

impl Window {
    pub fn forget_replays(&mut self, attempts: &[i64]) {
        for &attempt in attempts {
            drop(fs::remove_dir_all(found_folder(&self.folder, attempt)));
        }
        let is_changed = |side: &&mut Side| side.attempt.is_some_and(|attempt| attempts.contains(&attempt));
        self.watch.sides.iter_mut().filter(is_changed).for_each(Side::forget);
    }
}

fn found_folder(folder: &Path, attempt: i64) -> PathBuf {
    folder.join(FOLDER).join(format!("attempt-{attempt}"))
}

fn is_watchable(attempt: &&Attempt) -> bool {
    attempt.ended.is_some() && attempt.time.is_some()
}

fn is_finish(attempt: &&Attempt) -> bool {
    attempt.outcome == Outcome::Finished && is_watchable(attempt)
}

fn pick(listed: &[&Attempt], picked: Option<i64>, other: Option<i64>) -> Option<i64> {
    let is_free = |attempt: &&&Attempt| Some(attempt.id) != other;
    let latest = || {
        let finish = listed.iter().filter(is_free).rfind(|attempt| is_finish(attempt));
        finish.or_else(|| listed.iter().rfind(is_free)).or(listed.last()).map(|attempt| attempt.id)
    };
    picked.filter(|&picked| listed.iter().any(|attempt| attempt.id == picked)).or_else(latest)
}

pub fn pick_video(folder: Option<&Path>) -> Option<PathBuf> {
    let mut picker = rfd::FileDialog::new().add_filter(say("Video"), &["mkv", "mp4"]);
    if let Some(folder) = folder {
        picker = picker.set_directory(folder);
    }
    picker.pick_file()
}

fn summary(attempt: &Attempt) -> String {
    let [part_one, part_two, total] = [attempt.part_one, attempt.part_two(), attempt.time].map(shown);
    let result = say(if attempt.outcome == Outcome::Finished { "Finished" } else { result(attempt.outcome) });
    fill("Attempt {}: (P1: {}, P2: {}, Total: {}) - {}", &[&attempt.id, &part_one, &part_two, &total, &result])
}

fn signed(gap: i32) -> String {
    let sign = match gap.signum() {
        1 => "+",
        -1 => "-",
        _ => "",
    };
    format!("{sign}{}", clock(gap.unsigned_abs()))
}

pub fn choose_recordings(ui: &mut Ui, recordings: &mut Option<PathBuf>) {
    ui.horizontal(|ui| {
        let chosen = recordings.as_ref().map(|path| path.display().to_string());
        location(ui, chosen.as_deref(), say("No Folder"), room_for(ui, &[say("Browse")]));
        if row_button(ui, say("Browse"))
            && let Some(folder) = rfd::FileDialog::new().pick_folder()
        {
            *recordings = Some(folder);
        }
    });
}

impl Window {
    pub fn icon(&self, runner: usize) -> Option<&TextureHandle> {
        let chosen = &self.config.look.icons[runner];
        self.icons.iter().find(|(icon, _)| icon == chosen).and_then(|(_, picture)| picture.as_ref())
    }

    pub fn watch(&mut self, ui: &mut Ui) {
        self.prepare_watch(ui.ctx());
        self.check_readings(ui.ctx());
        if let Some(ffmpeg) = self.ffmpeg.clone() {
            self.watch.advance(&ffmpeg, ui.ctx());
        }
        title(ui, say("Watch"));
        self.explain_attempts(ui);
        ui.spacing_mut().item_spacing.x = BETWEEN;
        ui.columns(2, |sides| {
            for (index, ui) in sides.iter_mut().enumerate() {
                ui.spacing_mut().item_spacing.x = 10.0;
                self.choose_run(ui, index);
                self.show_run(ui, index);
            }
        });
        ui.spacing_mut().item_spacing.x = 10.0;
        if !self.watch.is_loaded() {
            return;
        }
        ui.add_space(4.0);
        self.watch.controls(ui);
        self.config.playback_speed = self.watch.speed;
        self.config.watch_from = (self.watch.wanted.section, self.watch.wanted.screen);
        if self.watch.pair().is_some() && self.watch.gaps.is_none() {
            note(ui, say("These runs are on different levels, so there is no gap to show."));
        }
        self.watch_map(ui);
        ui.add_space(20.0);
    }

    fn watchable(&self) -> Vec<&Attempt> {
        let has_map = self.now.level.is_some();
        self.now.attempts.iter().filter(|attempt| is_finish(attempt) || (has_map && is_watchable(attempt))).collect()
    }

    fn explain_attempts(&mut self, ui: &mut Ui) {
        if self.watch.sides.iter().all(|side| side.kind == Kind::Recording) {
            return;
        }
        if self.config.recordings.is_none() {
            section(ui, say("Recordings Folder"));
            note(
                ui,
                say(
                    "The Watch page uses your local recordings to play back each attempt. Select the folder where OBS, Streamlabs or Meld recordings are saved.",
                ),
            );
            let mut recordings = None;
            choose_recordings(ui, &mut recordings);
            self.use_recordings(recordings);
        } else if self.watchable().is_empty() {
            ui.add_space(8.0);
            note(
                ui,
                say(
                    "You don't have any attempts to watch yet. Keep this app open and record while you play, and your attempts will show up here after your first finish. To watch a video you already have, select Recording.",
                ),
            );
        }
    }

    fn prepare_watch(&mut self, context: &egui::Context) {
        let level = self.now.level.as_ref().map(|known| known.recorded.key());
        if !self.watch.is_ready {
            self.watch.is_ready = true;
            self.watch.speed = self.config.playback_speed;
            self.watch.level = level;
            let (section, screen) = self.config.watch_from;
            self.watch.wanted = Start { section, screen };
            self.watch.sides[0].attempt = self.now.attempts.iter().rfind(is_finish).map(|attempt| attempt.id);
            if let Some(watched) = &self.config.watched {
                self.watch.sides.iter_mut().zip(watched).for_each(|(side, watched)| side.choose(watched));
            } else if self.config.personal_best.is_some() {
                self.watch.sides[1].kind = Kind::Recording;
                self.watch.sides[1].file.clone_from(&self.config.personal_best);
            }
        } else if self.watch.level != level {
            self.watch.level = level;
            self.watch.sides.iter_mut().for_each(Side::forget);
        }
        for index in 0..2 {
            let side = &self.watch.sides[index];
            if side.loaded.is_some() || side.reading.is_some() || side.problem.is_some() {
                continue;
            }
            let map = self.now.level.is_some().then(|| self.folder.join(LEVEL));
            self.read_run(index, map, context);
        }
    }

    fn read_run(&mut self, index: usize, map: Option<PathBuf>, context: &egui::Context) {
        let side = &self.watch.sides[index];
        let picked = side.attempt.filter(|_| side.kind == Kind::Attempt);
        let is_current = map.as_ref() == Some(&self.folder.join(LEVEL));
        let level = self.now.level.as_ref().filter(|_| is_current).map(|known| known.recorded.key());
        let remember = picked.zip(level).map(|(attempt, level)| (found_folder(&self.folder, attempt), level));
        let found = remember.clone().and_then(|(folder, level)| Replay::recall(&folder, level).zip(Some(folder)));
        if let Some(((replay, video), folder)) = found {
            self.show_replay(index, replay, &folder, video, map, context);
            return;
        }
        let saved = picked.filter(|attempt| map.is_some() && self.viewable.contains(attempt));
        let saved = saved.map(|attempt| run_file(&self.folder, attempt));
        let side = &mut self.watch.sides[index];
        let Some(ffmpeg) = &self.ffmpeg else { return };
        let folder = watch_folder(&self.folder, index);
        let started = match (side.kind, &side.file, &self.config.recordings) {
            (Kind::Recording, Some(video), _) => {
                Reading::start(&self.program, "replay", &[ffmpeg.as_ref(), video.as_ref(), folder.as_ref()], map, None, None)
            }
            (Kind::Attempt, _, Some(recordings)) => {
                let attempt = self.now.attempts.iter().find(|attempt| Some(attempt.id) == side.attempt);
                let Some((ended, time)) = attempt.and_then(|attempt| attempt.ended.zip(attempt.time)) else { return };
                let is_finish = attempt.as_ref().is_some_and(is_finish);
                let run = format!("{},{},{time},{}", ended.unix, ended.minutes_behind_utc, u8::from(is_finish));
                let given = [ffmpeg.as_ref(), recordings.as_ref(), run.as_ref(), folder.as_ref()];
                Reading::start(&self.program, "find", &given, map, saved, remember)
            }
            _ => return,
        };
        match started {
            Ok(reading) => side.reading = Some(reading),
            Err(error) => side.problem = Some(failure("The recording could not be opened: {}", &error)),
        }
    }

    fn check_readings(&mut self, context: &egui::Context) {
        for index in 0..2 {
            let side = &mut self.watch.sides[index];
            side.reading.iter_mut().for_each(Reading::listen);
            let Some(Ok(Some(ended))) = side.reading.as_mut().map(|reading| reading.child.try_wait()) else {
                continue;
            };
            let Some(mut reading) = side.reading.take() else { continue };
            reading.hear_out();
            let folder = watch_folder(&self.folder, index);
            let reason = reading.answer.trim();
            let asked = side.file.as_ref().filter(|_| side.kind == Kind::Recording).and_then(|file| file.file_name());
            let asked = asked.map_or_else(String::new, |name| format!("Recording: {}\n", name.to_string_lossy()));
            let result = if ended.success() { "found" } else { reason };
            let details = format!("{asked}Result: {result}");
            self.log.take_in(&format!("Watch, Video {}", index + 1), &folder.join(WATCH_LOG), &details);
            let Some(replay) = Replay::load(&folder).filter(|_| ended.success()) else {
                let problem = words::reason(if reason.is_empty() { "That recording could not be read." } else { reason });
                side.problem = Some(reading.trying.iter().fold(problem, |text, name| format!("{text}\n{name}")));
                continue;
            };
            let video = side.file.clone().filter(|_| side.kind == Kind::Recording).unwrap_or_else(|| PathBuf::from(reason));
            if let Some((found, level)) = &reading.remember {
                drop(replay.remember(found, *level, &video));
            }
            let asked_for = reading.map.take();
            self.show_replay(index, replay, &folder, video, asked_for, context);
        }
        if self.watch.sides.iter().any(|side| side.reading.is_some()) {
            context.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    fn show_replay(
        &mut self,
        index: usize,
        replay: Replay,
        folder: &Path,
        video: PathBuf,
        asked_for: Option<PathBuf>,
        context: &egui::Context,
    ) {
        let own_map = replay.has_own_map().then(|| folder.join(RUN));
        let known = match &own_map {
            Some(_) => Some(Rc::new(KnownLevel::show(replay.run.clone(), &format!("watch-{index}"), context))),
            None => self.now.level.clone().map(Rc::new),
        };
        let map = own_map.or_else(|| asked_for.clone()).unwrap_or_default();
        let Replay { run, timeline, place } = replay;
        let side = &mut self.watch.sides[index];
        let picked = self.now.attempts.iter().find(|attempt| side.kind == Kind::Attempt && Some(attempt.id) == side.attempt);
        let is_finish = picked.is_none_or(|attempt| attempt.outcome == Outcome::Finished);
        side.loaded = Some(Loaded { run, timeline, video, place, known, map, asked_for, is_finish });
        self.share_map(context);
        self.watch.compare();
    }

    fn share_map(&mut self, context: &egui::Context) {
        let Some([first, second]) = self.watch.pair() else { return };
        let map = first.map.clone();
        if first.map == second.map || second.asked_for.as_ref() == Some(&map) {
            if let (true, Some(known)) = (first.map == second.map, first.known.clone()) {
                self.watch.sides[1].loaded.as_mut().into_iter().for_each(|second| second.known = Some(known.clone()));
            }
            return;
        }
        self.watch.sides[1].forget();
        self.read_run(1, Some(map), context);
    }

    fn choose_run(&mut self, ui: &mut Ui, index: usize) {
        section(ui, [say("Video 1"), say("Video 2")][index]);
        let before = {
            let side = &self.watch.sides[index];
            (side.kind, side.attempt, side.file.clone())
        };
        let has_map = self.now.level.is_some();
        let has_folder = self.config.recordings.is_some();
        let watchable: Vec<Attempt> = self.watchable().into_iter().cloned().collect();
        let other = self.watch.sides[1 - index].attempt;
        let side = &mut self.watch.sides[index];
        let mut offered = side.chosen();
        row(ui, |ui| {
            ui.radio_value(&mut side.kind, Kind::Recording, say("Recording"));
            ui.radio_value(&mut side.kind, Kind::Attempt, say("Attempt"));
            if side.kind == Kind::Attempt && has_map && has_folder {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (name, outcome) in
                        [(say("Deaths"), Some(Outcome::Failed)), (say("Finishes"), Some(Outcome::Finished)), (say("All"), None)]
                    {
                        if choice(ui, name, side.listed == outcome) {
                            side.listed = outcome;
                        }
                    }
                });
            }
        });
        ui.add_space(4.0);
        if side.kind == Kind::Recording {
            ui.horizontal(|ui| {
                let chosen = side.file.as_ref().map(|path| path.display().to_string());
                location(ui, chosen.as_deref(), say("Choose a Video"), room_for(ui, &[say("Browse")]));
                if row_button(ui, say("Browse"))
                    && let Some(path) = pick_video(None)
                {
                    side.file = Some(path);
                    side.forget();
                }
            });
        } else {
            let is_listed = |attempt: &&Attempt| side.listed.is_none_or(|outcome| attempt.outcome == outcome);
            let listed: Vec<&Attempt> = watchable.iter().filter(is_listed).collect();
            side.attempt = pick(&listed, side.attempt, other);
            offered.attempt = side.attempt;
            let picked = listed.iter().find(|attempt| Some(attempt.id) == side.attempt);
            let shown = picked.map_or_else(|| say("No Attempts").to_owned(), |attempt| summary(attempt));
            let list = egui::ComboBox::from_id_salt(("run", index)).width(ui.available_width()).selected_text(shown);
            ui.add_enabled_ui(has_folder && !watchable.is_empty(), |ui| {
                list.show_ui(ui, |ui| {
                    for attempt in listed.iter().rev() {
                        let is_picked = side.attempt == Some(attempt.id);
                        let color = if is_finish(attempt) && !is_picked { ACCENT } else { INK };
                        ui.selectable_value(&mut side.attempt, Some(attempt.id), RichText::new(summary(attempt)).color(color));
                    }
                });
            });
        }
        if before != (side.kind, side.attempt, side.file.clone()) {
            side.forget();
            self.watch.pause();
        }
        if self.watch.sides[index].chosen() != offered {
            self.config.watched = Some([self.watch.sides[0].chosen(), self.watch.sides[1].chosen()]);
        }
    }

    pub fn use_recordings(&mut self, recordings: Option<PathBuf>) {
        if self.config.recordings != recordings {
            self.config.recordings = recordings;
            self.watch.sides.iter_mut().filter(|side| side.kind == Kind::Attempt).for_each(Side::forget);
        }
    }

    fn show_run(&self, ui: &mut Ui, index: usize) {
        ui.add_space(8.0);
        let wide = ui.available_width();
        let (area, _) = ui.allocate_exact_size(vec2(wide, wide * 0.75), Sense::hover());
        ui.painter().rect_filled(area, 4.0, SUNKEN);
        let side = &self.watch.sides[index];
        let time = self.watch.time(index);
        match (&side.loaded, &side.picture) {
            (Some(_), Some(picture)) => {
                ui.painter().image(picture.id(), area, WHOLE, Color32::WHITE);
            }
            _ => {
                let doing = if side.kind == Kind::Attempt { say("Finding your recording") } else { say("Reading your video") };
                let waiting = side.reading.as_ref().map(|reading| reading.progress(doing));
                if let Some(text) = side.problem.clone().or(waiting) {
                    let text = RichText::new(text).color(if side.problem.is_some() { INK } else { QUIET });
                    ui.put(area.shrink(24.0), egui::Label::new(text).wrap());
                }
            }
        }
        if side.loaded.is_some() {
            let (row, _) = ui.allocate_exact_size(vec2(wide, 30.0), Sense::hover());
            ui.painter().text(row.left_center(), Align2::LEFT_CENTER, clock(time), display(22.0), INK);
            if index == 0 {
                self.watch.show_gap(ui, row);
            }
        }
    }

    fn watch_map(&self, ui: &mut Ui) {
        let Some(pair) = self.watch.pair().filter(|_| self.watch.gaps.is_some()) else { return };
        let Some(known) = &pair[0].known else { return };
        let spots = [0, 1].map(|index| rival(&pair[index].run, self.watch.time(index)));
        let sections = &known.level.sections;
        let room = ui.available_width() - BETWEEN * sections.len().saturating_sub(1) as f32;
        let scale = room / sections.iter().map(|section| section.width).sum::<usize>().max(1) as f32;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = BETWEEN;
            for index in 0..sections.len() {
                let area = section_map(ui, known, index, scale, false);
                let painter = ui.painter_at(area);
                for runner in [1, 0] {
                    if let Some((_, (x, y))) = spots[runner].filter(|&(section, _)| section == index) {
                        mark(&painter, self.icon(runner), area.min + vec2(x as f32, y as f32) * scale, MAP_ICON, None);
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Loaded, Side, Start, Watch, pick};
    use crate::store::Attempt;
    use ninji_tracker::attempts::Outcome;
    use ninji_tracker::level::{Level, Section, Step};
    use ninji_tracker::library::Moment;
    use ninji_tracker::timeline::Timeline;
    use ninji_tracker::timer::Place;

    #[test]
    fn a_filter_moves_to_the_newest_attempt_it_lists() {
        let attempt = |id, outcome| Attempt {
            id,
            session: Some(1),
            date: None,
            outcome,
            time: Some(1000),
            part_one: None,
            reached: None,
            source: None,
            ended: Some(Moment { unix: id, minutes_behind_utc: 0 }),
        };
        let [first, death, finish, latest] =
            [(1, Outcome::Failed), (2, Outcome::Failed), (3, Outcome::Finished), (4, Outcome::Failed)]
                .map(|(id, outcome)| attempt(id, outcome));
        let deaths = [&first, &death, &latest];
        assert_eq!(pick(&deaths, Some(3), None), Some(4));
        assert_eq!(pick(&deaths, Some(3), Some(4)), Some(2));
        assert_eq!(pick(&deaths, Some(1), None), Some(1));
        assert_eq!(pick(&[&first, &death, &finish, &latest], None, None), Some(3));
        assert_eq!(pick(&[&finish], Some(4), Some(3)), Some(3));
        assert_eq!(pick(&[], Some(3), None), None);
    }

    fn loaded(pace: u32, first_frame: u32) -> Loaded {
        let path = |from: u32| {
            let step = |index: u32| Step { time: from + index * pace, camera: (0, 0), mario: Some((index as i32 * 8, 0)) };
            Section { path: (0..=100).map(step).collect(), ..Section::default() }
        };
        let run = Level { total: 200 * pace + 2, sections: vec![path(0), path(100 * pace + 2)] };
        let mut timeline = Timeline::default();
        for (index, section) in (0..).zip(&run.sections) {
            for step in &section.path {
                timeline.add(first_frame + step.time / 2 + index * 134, step.time);
            }
        }
        let place = Place { left: 0.0, top: 0.0, wide: 1.0, tall: 1.0 };
        Loaded {
            run,
            timeline,
            video: Default::default(),
            place,
            known: None,
            map: Default::default(),
            asked_for: None,
            is_finish: true,
        }
    }

    #[test]
    fn both_videos_step_one_frame_at_a_time() {
        let mut watch = Watch::default();
        for (side, first) in watch.sides.iter_mut().zip([0, 500]) {
            let mut run = loaded(4, 0);
            run.timeline = Timeline::default();
            (0..100).for_each(|step| run.timeline.add(first + step, step * 2));
            side.loaded = Some(run);
        }
        watch.is_playing = true;
        watch.position = 10.7;
        watch.step(1.0);
        assert_eq!((watch.frame(0), watch.frame(1)), (11, 511));
        assert!(!watch.is_playing && !watch.needs_seek);
        watch.step(-1.0);
        assert_eq!((watch.frame(0), watch.frame(1)), (10, 510));
        assert!(watch.needs_seek);
        watch.move_to(0.0);
        watch.step(-1.0);
        assert_eq!((watch.frame(0), watch.frame(1)), (0, 500));
        watch.move_to(watch.length());
        watch.step(1.0);
        assert_eq!(watch.position, watch.length());
    }

    #[test]
    fn leaving_the_page_lets_a_failed_search_run_again() {
        let mut watch = Watch::default();
        watch.sides[1].problem = Some("not found".to_owned());
        watch.leave();
        assert!(watch.sides.iter().all(|side| side.problem.is_none()));
    }

    #[test]
    fn a_side_remembers_what_was_chosen() {
        let mut side = Side { kind: Kind::Attempt, listed: Some(Outcome::Failed), attempt: Some(349), ..Side::default() };
        let mut restored = Side::default();
        restored.choose(&side.chosen());
        assert!(restored.chosen() == side.chosen());
        side.kind = Kind::Recording;
        side.file = Some("Z:/moved away.mkv".into());
        restored.choose(&side.chosen());
        assert!(restored.kind == Kind::Recording && restored.file.is_none());
    }

    #[test]
    fn steps_pass_over_frames_missing_from_a_recording() {
        let mut watch = Watch::default();
        let (mut steady, mut uneven) = (loaded(4, 0), loaded(4, 0));
        steady.timeline = Timeline::default();
        uneven.timeline = Timeline::default();
        (0..200).for_each(|frame| steady.timeline.add(frame, frame * 2));
        (0..200).filter(|frame| frame % 5 != 3).for_each(|frame| uneven.timeline.add(frame, frame * 2));
        watch.sides[0].loaded = Some(steady);
        watch.sides[1].loaded = Some(uneven);
        let clocks = |watch: &Watch| (watch.time(0), watch.time(1));
        let forward: Vec<_> = (0..4)
            .map(|_| {
                watch.step(1.0);
                clocks(&watch)
            })
            .collect();
        assert_eq!(forward, [(2, 2), (4, 4), (8, 8), (10, 10)]);
        watch.step(-1.0);
        watch.step(-1.0);
        assert_eq!(clocks(&watch), (4, 4));
        watch.position = 3.4;
        watch.settle();
        assert_eq!(clocks(&watch), (8, 8));
    }

    #[test]
    fn both_runs_start_from_the_same_place() {
        let (fast, slow) = (loaded(4, 0), loaded(6, 500));
        let beginnings = |section, screen| [&fast, &slow].map(|run| run.beginning(Start { section, screen }));
        assert_eq!(beginnings(0, 0), [Some((0, 0)), Some((500, 0))]);
        assert_eq!(beginnings(0, 2), [Some((128, 256)), Some((692, 384))]);
        assert_eq!(beginnings(1, 0), [Some((335, 400)), Some((935, 600))]);
        assert_eq!(beginnings(0, 4), [None, None]);
        assert_eq!(Start { section: 1, screen: 2 }.name(), "Section 2, Screen 3");
    }
}
