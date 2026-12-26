use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use ninji_tracker::area::Area;
use ninji_tracker::attempts::{Outcome, Watcher};
use ninji_tracker::bests::Reader;
use ninji_tracker::control::{Command, Message, Report, Status};
use ninji_tracker::files::{read_or_set_aside, replace};
use ninji_tracker::level::Level;
use ninji_tracker::mapper::Mapper;
use ninji_tracker::overlay::{FINISHED_RUN, LEVEL, Overlay, SESSION, run_file, write_comparison, write_level};
use ninji_tracker::progress::{Progress, Spot};
use ninji_tracker::recording::{Arrival, Follower, Frame, Source};
use ninji_tracker::study::Study;
use ninji_tracker::tally::Tally;
use ninji_tracker::timer::{self, Place, clock};

const RETRY: Duration = Duration::from_secs(3);
const LARGEST_PLACE: u64 = 4096;
const CLOCK_SEARCH: u64 = 30;
const SAVE_AGAIN: u64 = 60;
const LISTEN: Duration = Duration::from_millis(100);
const STALLED: Duration = Duration::from_secs(2);
const REDRAW: Duration = Duration::from_millis(66);
const USAGE: &str = "Usage:
  smw-ninji-tracker live <ffmpeg.exe> <camera name or app:emulator> <overlay folder> [game area]
  smw-ninji-tracker study <ffmpeg.exe> <recording.mkv or .mp4> <overlay folder>
  smw-ninji-tracker check <ffmpeg.exe> <recording.mkv or .mp4> [game area]";

fn check(ffmpeg: &Path, path: PathBuf, area: Option<Area>) -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    let mut follower = Follower::start(ffmpeg, &Source::Video(path), area)?;
    let (mut watcher, mut frame) = (Watcher::default(), Frame::default());
    let mut bests = Reader::default();
    while follower.next_frame(&mut frame) {
        if let Some(found) = watcher.place().and_then(|place| bests.feed(&frame.gray, place)) {
            println!("frame {}: Part 1, Part 2, SOB and Full Run PB {}", watcher.frame(), found.map(clock).join(" "));
        }
        if let Some(ending) = watcher.feed(&frame.gray) {
            let word = if ending.outcome == Outcome::Finished { "finished" } else { "ended" };
            println!("frame {}: {word} at {}", ending.frame, clock(ending.time));
        }
    }
    println!("{} frames in {:.1} s", watcher.frame(), started.elapsed().as_secs_f32());
    Ok(())
}

fn first_clock(ffmpeg: &Path, video: PathBuf) -> io::Result<Option<Place>> {
    let mut follower = Follower::start(ffmpeg, &Source::Video(video), None)?;
    let (mut frame, mut count) = (Frame::default(), 0_u64);
    while follower.next_frame(&mut frame) {
        if count.is_multiple_of(CLOCK_SEARCH)
            && let Some(place) = timer::find(&frame.gray)
        {
            return Ok(Some(place));
        }
        count += 1;
    }
    Ok(None)
}

fn study(ffmpeg: &Path, video: PathBuf, output: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    let log = output.join("compare-log.txt");
    let name = video.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let place = first_clock(ffmpeg, video.clone())?;
    let mut follower = Follower::start(ffmpeg, &Source::Video(video), None)?;
    let mut frames = 0_u64;
    let (mut study, mut frame) = (Study::new(place), Frame::default());
    while follower.next_frame(&mut frame) {
        frames += 1;
        study.feed(&frame.gray, &frame.color);
    }
    let place = study.place().map_or_else(|| "not found\n".to_owned(), |place| place.write());
    let finished = study.finish();
    let result = finished.as_ref().map_or_else(Clone::clone, |level| format!("Finish {}", clock(level.total)));
    replace(&log, &format!("Recording: {name}\nFrames read: {frames}\nClock position: {place}Result: {result}\n"))?;
    let level = finished.inspect_err(|reason| println!("{reason}"))?;
    write_level(output, &level)?;
    println!("{}", level.total);
    Ok(())
}

#[derive(PartialEq, Eq)]
enum Ended {
    Source,
    Closed,
}

struct Session<'a> {
    ffmpeg: &'a Path,
    source: Source,
    area: Option<Area>,
    seen_as: String,
    folder: PathBuf,
    mapper: Option<Mapper>,
    overlay: Overlay,
    tally: Tally,
    save_file: PathBuf,
    is_saved: bool,
    place_file: PathBuf,
    place: Option<Place>,
    commands: Receiver<Command>,
    reported: Option<Report>,
    progress: Progress,
    shown: Option<Spot>,
    drawn: Instant,
}

fn listen() -> Receiver<Command> {
    let (sender, commands) = mpsc::channel();
    thread::spawn(move || {
        let words = io::stdin().lines().map_while(Result::ok);
        for command in words.filter_map(|word| Command::read(&word)) {
            if sender.send(command).is_err() {
                break;
            }
        }
    });
    commands
}

impl<'a> Session<'a> {
    fn open(ffmpeg: &'a Path, camera: &str, output: &Path, area: Option<Area>) -> Result<Self, Box<dyn Error>> {
        let overlay = Overlay::create(output)?;
        let save_file = output.join(SESSION);
        let tally = Tally::load(&save_file)?;
        let place_file = output.join("timer-place.txt");
        let seen_as = format!("{camera} {}", area.map(|area| area.write()).unwrap_or_default());
        let remembered = read_or_set_aside(&place_file, LARGEST_PLACE).unwrap_or_default();
        let place = remembered.split_once('\n').filter(|(name, _)| *name == seen_as).and_then(|(_, place)| Place::parse(place));
        let level = Level::load(&output.join(LEVEL));
        let mapper = level.is_none().then(|| Mapper::start(place));
        let progress = Progress::new(level.unwrap_or_default());
        overlay.show_progress(&progress);
        Ok(Self {
            ffmpeg,
            source: Source::Live(camera.to_owned()),
            area,
            seen_as,
            folder: output.to_path_buf(),
            mapper,
            overlay,
            tally,
            save_file,
            is_saved: true,
            place_file,
            place,
            commands: listen(),
            reported: None,
            progress,
            shown: None,
            drawn: Instant::now(),
        })
    }

    fn save(&mut self) {
        self.is_saved = self.tally.save(&self.save_file).is_ok();
    }

    fn obey(&mut self, command: Command) {
        if let Command::Compare(run) = command {
            self.compare(run);
        } else {
            command.apply(&mut self.tally);
            self.save();
        }
    }

    fn compare(&mut self, run: Option<i64>) {
        let Some(mut level) = Level::load(&self.folder.join(LEVEL)) else { return };
        if let Some(run) = run.and_then(|run| Level::load(&run_file(&self.folder, run))).filter(|run| level.is_same_level(run)) {
            level.follow_run(&run);
        }
        if write_comparison(&self.folder, &level).is_ok() {
            self.progress.compare(level.run());
            self.overlay.show_progress(&self.progress);
        }
    }

    fn build_map(&mut self, frame: &Frame) -> io::Result<()> {
        if let Some(level) = self.mapper.as_ref().and_then(|mapper| mapper.feed(frame)) {
            self.mapper = None;
            if write_level(&self.folder, &level).is_ok() {
                self.progress = Progress::new(level);
                self.overlay.show_progress(&self.progress);
                writeln!(io::stdout(), "{}", Message::MAP)?;
            }
        }
        Ok(())
    }

    fn keep_run(&self, total: u32) {
        let file = self.folder.join(FINISHED_RUN);
        if self.progress.finished(total).is_none_or(|run| run.save(&file).is_err()) {
            drop(fs::remove_file(file));
        }
    }

    fn report(&mut self, status: Status) -> io::Result<()> {
        let counts = self.tally.counts();
        self.overlay.update(counts);
        let report = Report { status, paused: self.tally.paused(), counts };
        if self.reported != Some(report) {
            self.reported = Some(report);
            writeln!(io::stdout(), "{}", report.line())?;
        }
        Ok(())
    }

    fn draw(&mut self, now: bool) -> io::Result<()> {
        let spot = self.progress.spot();
        if now || (spot != self.shown && self.drawn.elapsed() > REDRAW) {
            self.shown = spot;
            self.drawn = Instant::now();
            self.overlay.show_progress(&self.progress);
            if let Some(spot) = spot {
                writeln!(io::stdout(), "{}", spot.line())?;
            }
        }
        Ok(())
    }

    fn wait(&mut self) -> io::Result<Ended> {
        let until = Instant::now() + RETRY;
        loop {
            self.report(Status::WaitingForCamera)?;
            match self.commands.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(command) => self.obey(command),
                Err(RecvTimeoutError::Timeout) => return Ok(Ended::Source),
                Err(RecvTimeoutError::Disconnected) => return Ok(Ended::Closed),
            }
        }
    }

    fn obey_waiting(&mut self) -> Ended {
        loop {
            match self.commands.try_recv() {
                Ok(command) => self.obey(command),
                Err(TryRecvError::Empty) => return Ended::Source,
                Err(TryRecvError::Disconnected) => return Ended::Closed,
            }
        }
    }

    fn watch(&mut self) -> Result<Ended, Box<dyn Error>> {
        self.save();
        let mut follower = Follower::start(self.ffmpeg, &self.source, self.area)?;
        let (mut watcher, mut frame) = (Watcher::knowing(self.place), Frame::default());
        let (mut bests, mut split) = (Reader::default(), None);
        let mut arrived = Instant::now();
        loop {
            if self.obey_waiting() == Ended::Closed {
                return Ok(Ended::Closed);
            }
            match follower.wait_for_frame(&mut frame, LISTEN) {
                Arrival::Frame => arrived = Instant::now(),
                Arrival::Nothing => {
                    if arrived.elapsed() > STALLED {
                        self.report(Status::WaitingForCamera)?;
                    }
                    continue;
                }
                Arrival::End => return Ok(Ended::Source),
            }
            self.build_map(&frame)?;
            let ending = watcher.feed(&frame.gray);
            if watcher.place().is_some() && watcher.place() != self.place {
                self.place = watcher.place();
                let place = self.place.map(|place| place.write()).unwrap_or_default();
                let _ = replace(&self.place_file, &format!("{}\n{place}", self.seen_as));
            }
            let reached = ending.and_then(|_| self.progress.end());
            if let (Some(place), Some(time), 0) = (self.place, watcher.running(), watcher.frame() % 2) {
                self.progress.follow(&frame.gray, &frame.color, place, time);
            }
            if split != watcher.part_one() {
                split = watcher.part_one();
                if let Some(part_one) = split.filter(|_| !self.tally.paused()) {
                    writeln!(io::stdout(), "{}", Message::split(part_one))?;
                }
            }
            if let Some(found) = self.place.and_then(|place| bests.feed(&frame.gray, place)) {
                writeln!(io::stdout(), "{}", Message::bests(found))?;
            }
            self.draw(ending.is_some())?;
            self.tally.advance(watcher.frame(), ending, watcher.running());
            if let Some(ending) = ending {
                if ending.outcome == Outcome::Finished {
                    self.keep_run(ending.time);
                }
                if !self.tally.paused() {
                    writeln!(io::stdout(), "{}", Message::ended(ending, reached))?;
                }
                self.save();
                bests.look_again();
            } else if !self.is_saved && watcher.frame().is_multiple_of(SAVE_AGAIN) {
                self.save();
            }
            self.report(if watcher.timer_lost() { Status::LookingForTimer } else { Status::Counting })?;
        }
    }
}

fn live(ffmpeg: &Path, camera: &str, output: &Path, area: Option<Area>) -> Result<(), Box<dyn Error>> {
    let mut session = Session::open(ffmpeg, camera, output, area)?;
    loop {
        session.tally.resume();
        let ended = session.watch()?;
        if ended == Ended::Closed || session.wait()? == Ended::Closed {
            return Ok(());
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut given = std::env::args_os().skip(1);
    let mode = given.next().unwrap_or_default();
    let rest: Vec<PathBuf> = given.map(PathBuf::from).collect();
    let area = |text: &PathBuf| Area::parse(&text.to_string_lossy()).ok_or("That game area is not allowed");
    match (mode.to_str(), rest.as_slice()) {
        (Some("check"), [ffmpeg, recording]) => check(ffmpeg, recording.clone(), None),
        (Some("check"), [ffmpeg, recording, chosen]) => check(ffmpeg, recording.clone(), Some(area(chosen)?)),
        (Some("study"), [ffmpeg, video, output]) => study(ffmpeg, video.clone(), output),
        (Some("live"), [ffmpeg, camera, output]) => live(ffmpeg, &camera.to_string_lossy(), output, None),
        (Some("live"), [ffmpeg, camera, output, chosen]) => live(ffmpeg, &camera.to_string_lossy(), output, Some(area(chosen)?)),
        _ => Err(USAGE.into()),
    }
}
