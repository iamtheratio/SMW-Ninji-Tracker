#![windows_subsystem = "windows"]

mod area;
mod best_times;
mod compare;
mod folders;
mod history;
mod import;
mod levels;
mod live;
mod log;
mod map;
mod matching;
mod overlay;
mod pace;
mod review;
mod runs;
mod setup;
mod stats;
mod store;
mod theme;
mod tracker;
mod watch;
mod words;
mod zone;

use std::collections::HashSet;
use std::error::Error;
use std::fs::{self, File, TryLockError};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::ChildStdout;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use area::Picker;
use compare::{KnownLevel, Study};
use eframe::egui::{self, Frame, RichText, TextureHandle, Ui};
use history::Filter;
use import::Import;
use levels::{LevelData, LevelForm};
use log::{Log, Noted};
use ninji_tracker::bests::{self, Bests, GameBests, Origin, Records};
use ninji_tracker::config::{Against, Config, find_ffmpeg};
use ninji_tracker::control::{Command, Ended, Message, Report, Status};
use ninji_tracker::emulator::{can_capture, emulators, played_on};
use ninji_tracker::icons::Icon;
use ninji_tracker::language::Language;
use ninji_tracker::overlay::{SESSION, pages, saved_runs, write_bests, write_icons, write_look, write_pictures, write_worst};
use ninji_tracker::progress::Spot;
use ninji_tracker::reader;
use ninji_tracker::recording::{background, cameras};
use ninji_tracker::tally::{Counts, Tally};
use ninji_tracker::timeline::{SlowSpot, SlowSpots};
use review::Review;
use setup::Step;
use store::{Attempt, LevelName, Store};
use theme::{INK, QUIET, SIDEBAR, SURFACE, display, page_link, title};
use tracker::Tracker;
use watch::Watch;
use words::{failure, say, speak};

const RETRY: Duration = Duration::from_secs(3);
const CAMERAS_AGE: Duration = Duration::from_secs(5);
const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const LOCK: &str = "app.lock";
const UNSAVED: &str = "Your settings could not be saved";
const READING_WIDTH: f32 = 860.0;
const PREVIEW_SHARE: f32 = 0.54;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Live,
    Attempts,
    Overlay,
    Compare,
    Watch,
    Settings,
}

const PAGES: [(Page, &str); 6] = [
    (Page::Live, "Live"),
    (Page::Attempts, "Attempts"),
    (Page::Overlay, "Overlay"),
    (Page::Compare, "Compare"),
    (Page::Watch, "Watch"),
    (Page::Settings, "Settings"),
];

struct Window {
    page: Page,
    program: PathBuf,
    folder: PathBuf,
    config: Config,
    saved: Option<Config>,
    can_save: bool,
    font: String,
    font_previewed: bool,
    ffmpeg: Option<PathBuf>,
    tracker: Option<Tracker>,
    unsent: Vec<Command>,
    next_start: Instant,
    report: Option<Report>,
    counts: Counts,
    store: Option<Store>,
    levels: Vec<LevelName>,
    level_form: Option<LevelForm>,
    now: LevelData,
    shared_bests: Option<(Bests, [bool; 4])>,
    records: Records,
    game_seen: Option<GameBests>,
    replaced: Option<Option<GameBests>>,
    filter: Filter,
    removed: Vec<Vec<Attempt>>,
    removing: Vec<Attempt>,
    import: Option<Import>,
    leaving_for: Option<(u32, u32)>,
    study: Option<Study>,
    watch: Watch,
    compared: Option<Option<i64>>,
    slow: SlowSpots,
    kept: Option<u32>,
    viewable: HashSet<i64>,
    review: Option<Review>,
    shared_worst: Option<Option<SlowSpot>>,
    shortest_sent: Option<u32>,
    regenerate_sent: Option<bool>,
    spot: Option<Spot>,
    spot_is_shown: Arc<AtomicBool>,
    line: Vec<(usize, i32, i32)>,
    icons: Vec<(Icon, Option<TextureHandle>)>,
    cameras: Vec<String>,
    needs_newer_ffmpeg: bool,
    camera_list: Option<Receiver<(Vec<String>, bool)>>,
    cameras_asked: Option<Instant>,
    picker: Option<Picker>,
    picture_failed: bool,
    steps: Vec<Step>,
    step: usize,
    problem: Option<String>,
    log: Log,
    noted: Noted,
    confirming: bool,
    copied_at: Option<Instant>,
}

impl Window {
    fn new(program: &Path, home: &Path, context: &egui::Context) -> Self {
        let folder = folders::settle(home);
        let log = Log::new(&folder);
        let loaded = Config::load(&folder.join("settings.txt"));
        let mut config = loaded.as_ref().cloned().unwrap_or_default();
        let is_set_up = config.set_up;
        speak(*config.language.get_or_insert_with(|| if is_set_up { Language::English } else { words::of_windows() }));
        let mut window = Self {
            page: Page::Live,
            program: program.to_path_buf(),
            font: config.look.font.clone(),
            font_previewed: theme::load_fonts(context, &config.look.font),
            folder,
            config,
            saved: None,
            can_save: loaded.is_ok(),
            ffmpeg: None,
            tracker: None,
            unsent: Vec::new(),
            next_start: Instant::now(),
            report: None,
            counts: Tally::default().counts(),
            store: None,
            levels: Vec::new(),
            level_form: None,
            now: LevelData::default(),
            shared_bests: None,
            records: Records::default(),
            game_seen: None,
            replaced: None,
            filter: Filter::default(),
            removed: Vec::new(),
            removing: Vec::new(),
            import: None,
            leaving_for: None,
            study: None,
            watch: Watch::default(),
            compared: None,
            slow: SlowSpots::default(),
            kept: None,
            viewable: HashSet::new(),
            review: None,
            shared_worst: None,
            shortest_sent: None,
            regenerate_sent: None,
            spot: None,
            spot_is_shown: Arc::default(),
            line: Vec::new(),
            icons: Vec::new(),
            cameras: Vec::new(),
            needs_newer_ffmpeg: false,
            camera_list: None,
            cameras_asked: None,
            picker: None,
            picture_failed: false,
            steps: Vec::new(),
            step: 0,
            problem: loaded.err().map(|error| {
                failure("Your settings could not be read, so changes won't be saved. Open the app again. {}", &error)
            }),
            log,
            noted: Noted::default(),
            confirming: false,
            copied_at: None,
        };
        window.recover_map();
        window.now.level = KnownLevel::load(&window.folder, context);
        if let Some(known) = &window.now.level {
            drop(write_pictures(&window.folder, &known.level));
        }
        window.config.look = window.config.look.clone().with_room_for_level();
        window.find_ffmpeg(context);
        if !window.config.set_up && window.config.personal_best.is_none() {
            window.config.against = Against::LatestBest;
        }
        window.open_store();
        window.counts = Tally::load(&window.folder.join(SESSION)).unwrap_or_default().counts();
        window.viewable = saved_runs(&window.folder).into_iter().collect();
        window.find_runs();
        let since = window.config.bests_from.map_or(0, |_| window.config.bests_since);
        let is_sure = window.config.old_game_bests.is_some() || window.config.game_bests.is_none();
        window.settle_bests();
        window.settle_levels(since, is_sure);
        let is_new = window.levels.len() == 1 && window.now.attempts.is_empty();
        window.steps = Step::needed(is_new, window.ffmpeg.is_some());
        window.load_icons(context);
        window
    }

    fn open_store(&mut self) {
        match open_store(&self.folder, self.config.level) {
            Ok(store) => self.store = Some(store),
            Err(error) => self.problem = Some(failure("Your attempts can't be saved: {}", &error)),
        }
        self.load_attempts();
    }

    pub fn language(&self) -> Language {
        self.config.language.unwrap_or_default()
    }

    fn session(&self) -> Option<i64> {
        self.store.as_ref().map(Store::session)
    }

    fn load_attempts(&mut self) {
        let Some(store) = &self.store else { return };
        if let Err(error) = self.now.read_attempts(store, &self.config) {
            self.problem = Some(failure("Your attempts could not be read: {}", &error));
        }
    }

    fn share_bests(&mut self) {
        let (bests, golden) = (self.bests(), self.records.golden());
        if self.shared_bests != Some((bests, golden)) && write_bests(&self.folder, bests, golden).is_ok() {
            self.shared_bests = Some((bests, golden));
        }
    }

    fn share_worst(&mut self) {
        if self.shared_worst != Some(self.now.worst) && write_worst(&self.folder, self.now.worst).is_ok() {
            self.shared_worst = Some(self.now.worst);
        }
    }

    fn record(&mut self, ended: Ended, at: SystemTime) {
        let finish = ended.finish();
        let beaten = self.records.ended(ended.part_one, finish, self.known_bests());
        self.config.game_bests = self.config.game_bests.map(|times| bests::absorb(times, beaten));
        let added = self.store.as_ref().map(|store| store.add(ended, unix_seconds(at), Some(played_on(&self.config.camera))));
        self.load_attempts();
        match added {
            Some(Ok(attempt)) => self.keep_run(attempt, finish.is_some()),
            Some(Err(error)) => self.problem = Some(failure("An attempt could not be saved: {}", &error)),
            _ => {}
        }
    }

    fn start_session(&mut self, context: &egui::Context) {
        self.receive(context);
        self.send(Command::StartOver);
        if let Some(Err(error)) = self.store.as_mut().map(Store::start_session) {
            self.problem = Some(failure("A new session could not be saved: {}", &error));
        }
    }

    fn find_ffmpeg(&mut self, context: &egui::Context) {
        let home = self.program.parent().unwrap_or(Path::new("."));
        self.ffmpeg = find_ffmpeg(self.config.ffmpeg.as_deref(), home);
        self.cameras_asked = None;
        self.list_cameras(context);
        if self.now.level.is_none() && self.study.is_none() {
            self.start_study();
        }
    }

    fn list_cameras(&mut self, context: &egui::Context) {
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        if self.cameras_asked.is_none_or(|asked| asked.elapsed() > CAMERAS_AGE) {
            self.cameras_asked = Some(Instant::now());
            self.camera_list = Some(in_background(context, move || {
                let mut found = cameras(&ffmpeg).unwrap_or_default();
                found.extend(emulators().unwrap_or_default());
                (found, !can_capture(&ffmpeg))
            }));
        }
    }

    fn save(&mut self) {
        if !self.can_save || self.saved.as_ref() == Some(&self.config) {
            return;
        }
        let look = &self.config.look;
        let same_icons = self.saved.as_ref().is_some_and(|saved| saved.look.icons == look.icons);
        let icons = if same_icons { Ok(()) } else { write_icons(&self.folder, &look.icons) };
        let written = icons.and_then(|()| write_look(&self.folder, look, self.language()));
        match written.and_then(|()| self.config.save(&self.folder.join("settings.txt"))) {
            Ok(()) => {
                self.saved = Some(self.config.clone());
                self.problem.take_if(|problem| problem.starts_with(say(UNSAVED)));
            }
            Err(error) => self.problem = Some(format!("{}: {error}", say(UNSAVED))),
        }
    }

    fn receive(&mut self, context: &egui::Context) {
        let messages = self.tracker.as_ref().map(Tracker::messages).unwrap_or_default();
        for (message, at) in messages {
            match message {
                Message::Report(report) => {
                    self.report = Some(report);
                    self.counts = report.counts;
                }
                Message::Map => self.use_new_map(context),
                Message::Regenerated(is_same_level) => self.use_regenerated_map(is_same_level, context),
                Message::Split(part_one) => self.records.split(part_one, self.known_bests()),
                Message::Bests(times) => {
                    self.game_seen = Some(times);
                    if self.config.old_game_bests == Some(times) {
                        continue;
                    }
                    self.config.old_game_bests = None;
                    if self.config.game_bests != Some(times) {
                        if self.config.bests_from == Some(Origin::Game) {
                            self.records.game_shows(times);
                        }
                        self.replaced = Some(self.config.game_bests.replace(times));
                    }
                }
                Message::Slow(spots) => self.slow = spots,
                Message::Gone => self.spot = None,
                Message::Kept(number) => self.kept = Some(number),
                Message::Ended(ended) => {
                    self.spot = None;
                    self.record(ended, at);
                }
                Message::Spot(spot) => {
                    if self.spot.is_none_or(|before| spot.time < before.time) {
                        self.line.clear();
                    }
                    self.line.extend(spot.gap.map(|gap| (spot.section, spot.x, gap)));
                    self.spot = Some(spot);
                }
            }
        }
    }

    fn keep_tracking(&mut self, context: &egui::Context) {
        if !self.config.set_up && self.ffmpeg.is_some() {
            return;
        }
        self.receive(context);
        if let Some(tracker) = &mut self.tracker {
            if tracker.is_running() {
                return;
            }
            self.tracker = None;
            self.report = None;
            self.spot = None;
            self.next_start = Instant::now() + RETRY;
        }
        if Instant::now() < self.next_start || self.picker.as_ref().is_some_and(Picker::is_waiting) {
            return;
        }
        self.next_start = Instant::now() + RETRY;
        if self.ffmpeg.is_none() {
            self.find_ffmpeg(context);
        }
        let Some(ffmpeg) = &self.ffmpeg else { return };
        match Tracker::start(&self.program, ffmpeg, &self.config, &self.folder, context.clone(), Arc::clone(&self.spot_is_shown))
        {
            Ok(tracker) => {
                self.tracker = Some(tracker);
                self.compared = None;
                self.shortest_sent = None;
                self.regenerate_sent = None;
                for command in std::mem::take(&mut self.unsent) {
                    self.send(command);
                }
            }
            Err(error) => self.problem = Some(failure("The tracker could not start: {}", &error)),
        }
    }

    fn share_shortest(&mut self) {
        let shortest = self.config.shortest_attempt;
        if self.tracker.is_some() && self.shortest_sent != Some(shortest) {
            self.shortest_sent = Some(shortest);
            self.send(Command::Shortest(shortest));
        }
    }

    fn share_regenerate(&mut self) {
        let wanted = self.config.regenerate_map;
        if self.tracker.is_some() && self.regenerate_sent != Some(wanted) {
            self.regenerate_sent = Some(wanted);
            self.send(Command::Regenerate(wanted));
        }
    }

    fn restart(&mut self, context: &egui::Context) {
        self.receive(context);
        self.tracker = None;
        self.report = None;
        self.spot = None;
        self.next_start = Instant::now();
    }

    fn send(&mut self, command: Command) {
        if !self.tracker.as_mut().is_some_and(|tracker| tracker.send(command)) {
            self.unsent.push(command);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Ninji Tracker").font(display(24.0)).color(INK));
        ui.add_space(14.0);
        self.level_picker(ui);
        ui.add_space(14.0);
        for (page, name) in PAGES {
            if page_link(ui, say(name), self.page == page) {
                self.page = page;
                self.picker = None;
                self.review = None;
                theme::hide_locations(ui);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.label(RichText::new(VERSION).small().color(QUIET));
            let needed = match self.report.map(|report| report.status) {
                _ if self.ffmpeg.is_none() => say("FFmpeg Is Missing").to_owned(),
                Some(status @ (Status::WaitingForCamera | Status::LookingForTimer | Status::ClockCutOff)) => {
                    say(status.text()).to_owned()
                }
                _ => return,
            };
            ui.label(RichText::new(needed).color(QUIET));
        });
    }

    fn pages(&mut self, ui: &mut Ui) {
        let side = Frame::new().fill(SIDEBAR).inner_margin(18);
        egui::Panel::left("pages").exact_size(234.0).resizable(false).show_separator_line(false).frame(side).show(ui, |ui| {
            self.sidebar(ui);
        });
        egui::CentralPanel::default().frame(Frame::new().fill(SURFACE).inner_margin(26)).show(ui, |ui| {
            self.show_problem(ui);
            match self.page {
                Page::Live => scrolling_within(ui, f32::INFINITY, |ui| self.live(ui)),
                Page::Attempts => self.history(ui),
                Page::Overlay => {
                    title(ui, say("Overlay"));
                    ui.add_space(8.0);
                    self.preview(ui, ui.available_height() * PREVIEW_SHARE);
                    scrolling(ui, |ui| self.overlay(ui));
                }
                Page::Compare => scrolling(ui, |ui| self.compare(ui)),
                Page::Watch => scrolling_within(ui, f32::INFINITY, |ui| self.watch(ui)),
                Page::Settings => scrolling(ui, |ui| self.settings(ui)),
            }
        });
    }

    fn show_problem(&mut self, ui: &mut Ui) {
        let Some(problem) = &self.problem else { return };
        let dismiss = |ui: &mut Ui| {
            let dismissed = ui.button(say("Dismiss")).clicked();
            ui.add(egui::Label::new(RichText::new(problem).color(ui.visuals().error_fg_color)).wrap());
            dismissed
        };
        if ui.horizontal(dismiss).inner {
            self.problem = None;
        }
    }
}

fn open_store(folder: &Path, level: Option<i64>) -> Result<Store, Box<dyn Error>> {
    fs::create_dir_all(folder)?;
    let earlier_file = folder.join(SESSION);
    let mut store = Store::open(&folder.join("attempts.db"))?;
    store.use_level(level)?;
    if store.is_empty()? {
        store.import(Tally::load(&earlier_file)?.endings())?;
    }
    if let Some(saved) = fs::metadata(&earlier_file).and_then(|details| details.modified()).ok().and_then(unix_seconds) {
        store.fill_days(saved)?;
    }
    Ok(store)
}

fn in_background<T: Send + 'static>(context: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, result) = mpsc::channel();
    let context = context.clone();
    thread::spawn(move || {
        let _ = sender.send(work());
        context.request_repaint();
    });
    result
}

fn lines_of<T: Send + 'static>(
    output: Option<ChildStdout>,
    read: impl Fn(String) -> Option<T> + Send + 'static,
    wake: impl Fn() + Send + 'static,
) -> Receiver<T> {
    let (sender, lines) = mpsc::channel();
    if let Some(output) = output {
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok).filter_map(read) {
                if sender.send(line).is_err() {
                    break;
                }
                wake();
            }
            drop(sender);
            wake();
        });
    }
    lines
}

fn registry(key: &str, name: Option<&str>) -> Option<String> {
    let value = name.map(|name| ["/v", name]);
    let mut command = background(Path::new("C:/Windows/System32/reg.exe"));
    let output = command.args(["query", key]).args(value.into_iter().flatten()).output().ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn unix_seconds(at: SystemTime) -> Option<i64> {
    at.duration_since(UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_secs()).ok())
}

fn scrolling(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    scrolling_within(ui, READING_WIDTH, contents);
}

fn scrolling_within(ui: &mut Ui, widest: f32, contents: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(widest) - 12.0);
        contents(ui);
    });
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        speak(self.language());
        if let Some(list) = self.camera_list.as_ref().and_then(|list| list.try_recv().ok()) {
            (self.cameras, self.needs_newer_ffmpeg) = list;
        }
        self.check_snapshot(&context);
        self.keep_tracking(&context);
        self.check_study(&context);
        self.keep_comparison();
        self.share_shortest();
        self.share_regenerate();
        if self.page != Page::Watch {
            self.watch.leave();
        }
        self.spot_is_shown.store(self.config.set_up && matches!(self.page, Page::Live | Page::Overlay), Ordering::Relaxed);
        if self.config.set_up {
            self.pages(ui);
        } else {
            self.setup(ui);
        }
        self.save();
        self.share_bests();
        self.share_worst();
        self.note_changes();
        context.request_repaint_after(Duration::from_secs(1));
    }
}

fn only_one(home: &Path) -> Result<Option<File>, ()> {
    let folder = folders::data(home);
    let earlier = pages(&folder).join(LOCK);
    if earlier.exists() {
        drop(hold(&earlier)?);
        drop(fs::remove_file(earlier));
    }
    drop(fs::create_dir_all(&folder));
    hold(&folder.join(LOCK))
}

fn hold(file: &Path) -> Result<Option<File>, ()> {
    let Ok(file) = File::create(file) else { return Ok(None) };
    let started = Instant::now();
    while let Err(TryLockError::WouldBlock) = file.try_lock() {
        if started.elapsed() > RETRY {
            return Err(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(Some(file))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut given = std::env::args_os().skip(1);
    if let Some(mode) = given.next().filter(|mode| reader::is_asked_for(mode)) {
        return reader::run(&mode, &given.map(PathBuf::from).collect::<Vec<_>>());
    }
    open_window()?;
    Ok(())
}

fn open_window() -> eframe::Result {
    let program = std::env::current_exe().unwrap_or_default();
    let home = program.parent().unwrap_or(Path::new(".")).to_path_buf();
    let Ok(_lock) = only_one(&home) else {
        let folder = folders::data(&home);
        let saved = [folder.clone(), pages(&folder)].map(|folder| folder.join("settings.txt"));
        let saved = saved.into_iter().find(|file| file.exists()).and_then(|file| Config::load(&file).ok());
        speak(saved.and_then(|config| config.language).unwrap_or_default());
        rfd::MessageDialog::new().set_title("SMW Ninji Tracker").set_description(say("Ninji Tracker is already open.")).show();
        return Ok(());
    };
    let viewport = egui::ViewportBuilder::default().with_inner_size([1220.0, 860.0]).with_min_inner_size([1200.0, 560.0]);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png"));
    let viewport = icon.into_iter().fold(viewport, egui::ViewportBuilder::with_icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "SMW Ninji Tracker",
        options,
        Box::new(move |creation| {
            theme::dress(&creation.egui_ctx);
            let window = Window::new(&program, &home, &creation.egui_ctx);
            window.log.write(&format!("Ninji Tracker {VERSION} opened"));
            Ok(Box::new(window))
        }),
    )
}
