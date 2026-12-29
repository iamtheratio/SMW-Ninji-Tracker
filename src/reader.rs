use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::area::Area;
use crate::attempts::{Outcome, Watcher};
use crate::bests::Reader;
use crate::control::{Command, Message, Report, Status};
use crate::files::{numbers, read_or_set_aside, replace};
use crate::level::Level;
use crate::library::{Moment, recordings_of, seconds_long, videos_in};
use crate::mapper::Mapper;
use crate::overlay::{LEVEL, Overlay, SESSION, run_file, save_ended, write_comparison, write_level};
use crate::progress::{Progress, Spot};
use crate::proof::CUT_OFF;
use crate::recording::{Arrival, Follower, Frame, Source};
use crate::replay::{self, Goal, NO_ATTEMPT, Replay};
use crate::scan::scan;
use crate::study::Study;
use crate::tally::Tally;
use crate::timeline::FRAMES_PER_SECOND;
use crate::timeline::SlowSpots;
use crate::timer::{self, Place, clock};

const RETRY: Duration = Duration::from_secs(3);
const LARGEST_PLACE: u64 = 4096;
const CLOCK_SEARCH: u32 = 30;
const SAVE_AGAIN: u64 = 60;
const LISTEN: Duration = Duration::from_millis(100);
const STALLED: Duration = Duration::from_secs(2);
const REDRAW: Duration = Duration::from_millis(66);
const BEFORE_THE_RUN: u32 = 12;
const AFTER_THE_RUN: u32 = 8;
const NOT_RECORDED: &str = "No recording of this attempt was found in your recordings folder. Recording in MP4? Stop recording, then open Watch again. MKV works while you record.";
const NO_FOLDER: &str = "Your recordings folder could not be opened.";
const NO_VIDEOS: &str = "There are no MKV or MP4 videos in your recordings folder.";
const NO_CLOCK: &str = "The game clock was not found in that recording.";
pub const WATCH_LOG: &str = "watch-log.txt";
pub const COMPARE_LOG: &str = "compare-log.txt";
const TELL_EVERY: u32 = 300;
const LOOK_EVERY_KEYFRAMES: u32 = 2;
const USAGE: &str = r#"Usage:
  "Ninji Tracker.exe" live <ffmpeg.exe> <camera name or app:emulator> <data folder> [game area]
  "Ninji Tracker.exe" study <ffmpeg.exe> <recording.mkv or .mp4> <data folder>
  "Ninji Tracker.exe" replay <ffmpeg.exe> <recording.mkv or .mp4> <folder> [level.bin]
  "Ninji Tracker.exe" find <ffmpeg.exe> <recordings folder> <ended at,minutes behind UTC,time,1 if finished> <folder> [level.bin] [run.bin]
  "Ninji Tracker.exe" scan <ffmpeg.exe> <recording.mkv or .mp4> <folder> [level.bin]
  "Ninji Tracker.exe" check <ffmpeg.exe> <recording.mkv or .mp4> [game area]"#;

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

fn around_run(ended: u32, total: u32) -> (u32, u32) {
    let from = ended.saturating_sub(total / 100 + 1 + BEFORE_THE_RUN);
    (from, ended + AFTER_THE_RUN - from)
}

fn import(ffmpeg: &Path, video: &Path, output: &Path, map: Option<Level>) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    let draw = |ended: u32, total: u32| {
        read_part(ffmpeg, video, None, Some(around_run(ended, total)), &mut None, Goal::Finish(total))
            .ok()
            .map(|replay| replay.run)
    };
    scan(ffmpeg, video, output, map, draw)
}

enum Sight {
    Clock(Place),
    NoClock,
    NoFrames,
}

impl Sight {
    fn place(&self) -> Option<Place> {
        if let Self::Clock(place) = self { Some(*place) } else { None }
    }
}

fn look_for_clock(mut follower: Follower, every: u32) -> Sight {
    let (mut frame, mut count) = (Frame::default(), 0_u32);
    while follower.next_frame(&mut frame) {
        if count.is_multiple_of(every)
            && let Some(place) = timer::find(&frame.gray)
        {
            return Sight::Clock(place);
        }
        count += 1;
    }
    if count == 0 { Sight::NoFrames } else { Sight::NoClock }
}

fn study(ffmpeg: &Path, video: PathBuf, output: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    let log = output.join(COMPARE_LOG);
    let name = video.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let follower = Follower::start(ffmpeg, &Source::Video(video.clone()), None)?;
    let place = look_for_clock(follower, CLOCK_SEARCH).place();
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

fn tell_part(count: u32, seconds: u32) {
    if count.is_multiple_of(TELL_EVERY) && seconds > 0 {
        println!("read,{}", (count / FRAMES_PER_SECOND * 100 / seconds).min(100));
    }
}

fn read_with(
    ffmpeg: &Path,
    video: &Path,
    part: Option<(u32, u32)>,
    seconds: u32,
    place: &mut Option<Place>,
    begin: impl FnOnce(Option<Place>, u32) -> replay::Reader,
) -> io::Result<replay::Reader> {
    let mut follower = Follower::start_steady(ffmpeg, video, part)?;
    let mut held: Vec<Frame> = Vec::new();
    let (mut count, mut first) = (0_u32, 0);
    while place.is_none() {
        let mut frame = Frame::default();
        if !follower.next_frame(&mut frame) {
            follower = Follower::start_steady(ffmpeg, video, part)?;
            held.clear();
            first = 0;
            break;
        }
        if count.is_multiple_of(CLOCK_SEARCH) {
            *place = timer::find(&frame.gray);
            if place.is_none() {
                held.clear();
                first = count;
            }
        }
        held.push(frame);
        count += 1;
        tell_part(count, seconds);
    }
    let mut reader = begin(*place, part.map_or(0, |(from, _)| from * FRAMES_PER_SECOND) + first);
    held.iter().for_each(|frame| reader.feed(frame));
    let held_count = first + held.len() as u32;
    drop(held);
    let mut frame = Frame::default();
    count = held_count;
    while !reader.is_done() && follower.next_frame(&mut frame) {
        reader.feed(&frame);
        count += 1;
        tell_part(count, seconds);
    }
    Ok(reader)
}

fn read_part(
    ffmpeg: &Path,
    video: &Path,
    map: Option<Level>,
    part: Option<(u32, u32)>,
    place: &mut Option<Place>,
    goal: Goal,
) -> Result<Replay, Box<dyn Error>> {
    let seconds = part.map(|(_, seconds)| seconds).or_else(|| seconds_long(ffmpeg, video)).unwrap_or(0);
    let mut read = |map: Option<Level>| {
        read_with(ffmpeg, video, part, seconds, place, |place, first| replay::Reader::new(place, map, first, goal))
    };
    if map.is_some() {
        let reader = read(map)?;
        let could_be_drawn = match goal {
            Goal::Fastest => true,
            Goal::Finish(_) => reader.has_found(),
            Goal::Death { .. } => false,
        };
        match reader.finish() {
            Err(reason) if !could_be_drawn => return Err(reason.into()),
            Err(_) => {}
            Ok(replay) => return Ok(replay),
        }
    }
    Ok(read(None)?.finish()?)
}

fn read_replay(ffmpeg: &Path, video: &Path, output: &Path, map: Option<Level>) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    read_part(ffmpeg, video, map, None, &mut None, Goal::Fastest).inspect_err(|reason| println!("{reason}"))?.save(output)?;
    println!("{}", video.display());
    Ok(())
}

fn find_attempt(
    ffmpeg: &Path,
    folder: &Path,
    run: &str,
    output: &Path,
    map: Option<Level>,
    saved: Option<Level>,
) -> Result<(), Box<dyn Error>> {
    let [unix, behind, total, finished] = numbers::<i64, 4>(run).ok_or("That attempt is not allowed")?;
    let (minutes_behind_utc, total) = (i32::try_from(behind)?, u32::try_from(total)?);
    fs::create_dir_all(output)?;
    let is_finish = finished == 1;
    let fits = |map: &Level, run: &Level| if is_finish { map.is_same_level(run) } else { map.holds(run) };
    let known = map.as_ref().zip(saved).filter(|(map, saved)| saved.total == total && fits(map, saved)).map(|(_, saved)| saved);
    let mut log = vec![
        format!(
            "Attempt: {} {}, ended {unix}, {behind} minutes behind UTC",
            if is_finish { "finish" } else { "death" },
            clock(total)
        ),
        format!("Folder: {}", folder.display()),
    ];
    let give_up = |mut log: Vec<String>, reason: &'static str| {
        log.push(format!("Result: {reason}"));
        drop(replace(&output.join(WATCH_LOG), &(log.join("\n") + "\n")));
        println!("{reason}");
        Err(reason.into())
    };
    let videos = match videos_in(folder) {
        Ok(videos) => videos,
        Err(error) => {
            log.push(format!("Error: {error}"));
            return give_up(log, NO_FOLDER);
        }
    };
    log.push(format!("Videos: {}", videos.len()));
    if videos.is_empty() {
        return give_up(log, NO_VIDEOS);
    }
    let mut closest: Option<(PathBuf, &'static str)> = None;
    for (video, ended) in recordings_of(ffmpeg, videos, Moment { unix, minutes_behind_utc }) {
        let name = video.file_name().unwrap_or_default().to_string_lossy().into_owned();
        println!("trying,{name}");
        let range = around_run(ended, total);
        let goal = if is_finish { Goal::Finish(total) } else { Goal::Death { time: total, frame: ended * FRAMES_PER_SECOND } };
        let mut sight = look_for_clock(Follower::start_keyframes(ffmpeg, &video, range.0, range.1)?, LOOK_EVERY_KEYFRAMES);
        if matches!(sight, Sight::NoClock) {
            sight = look_for_clock(Follower::start_between(ffmpeg, &video, range.0, range.1)?, CLOCK_SEARCH);
        }
        let mut place = sight.place();
        let read: Result<Replay, Box<dyn Error>> = match &known {
            _ if matches!(sight, Sight::NoClock) => Err(NO_CLOCK.into()),
            Some(known) => {
                let begin = |place, first| replay::Reader::knowing(place, known.clone(), first, goal);
                read_with(ffmpeg, &video, Some(range), range.1, &mut place, begin)?.finish().map_err(Into::into)
            }
            None => read_part(ffmpeg, &video, map.clone(), Some(range), &mut place, goal),
        };
        let clock_at = place.map_or_else(|| "not found".to_owned(), |place| place.write().trim_end().to_owned());
        log.push(format!("Recording: {name}, second {ended}, clock {clock_at}"));
        match read {
            Ok(read) => {
                read.save(output)?;
                log.push("Result: found".to_owned());
                drop(replace(&output.join(WATCH_LOG), &(log.join("\n") + "\n")));
                println!("{}", video.display());
                return Ok(());
            }
            Err(reason) => {
                log.push(format!("  {reason}"));
                let is_cut_off = reason.to_string() == CUT_OFF;
                let without = if place.is_some() { NO_ATTEMPT } else { NO_CLOCK };
                let reason = if is_cut_off { CUT_OFF } else { without };
                if closest.as_ref().is_none_or(|(_, before)| *before == NO_CLOCK && reason != NO_CLOCK) {
                    closest = Some((video, reason));
                }
            }
        }
    }
    if let Some((video, reason)) = closest {
        println!("trying,{}", video.file_name().unwrap_or_default().to_string_lossy());
        return give_up(log, reason);
    }
    give_up(log, NOT_RECORDED)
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
    has_map: bool,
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
    slow: SlowSpots,
    kept: u32,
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
        let has_map = level.is_some();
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
            has_map,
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
            slow: SlowSpots::default(),
            kept: 0,
            drawn: Instant::now(),
        })
    }

    fn save(&mut self) {
        self.is_saved = self.tally.save(&self.save_file).is_ok();
    }

    fn obey(&mut self, command: Command) -> bool {
        match command {
            Command::Compare(run) => self.compare(run),
            Command::Regenerate(wanted) if self.has_map => self.mapper = wanted.then(|| Mapper::start(self.place)),
            Command::Regenerate(_) => {}
            _ => {
                command.apply(&mut self.tally);
                return true;
            }
        }
        false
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
        let Some(latest) = self.mapper.as_ref().and_then(|mapper| mapper.feed(frame)) else { return Ok(()) };
        self.mapper = None;
        let level = if self.has_map {
            Level::load(&self.folder.join(LEVEL)).and_then(|before| before.regenerated(latest))
        } else {
            Some(latest)
        };
        let written = level.filter(|level| write_level(&self.folder, level).is_ok());
        let is_written = written.is_some();
        if let Some(level) = written {
            self.progress = Progress::new(level);
            self.overlay.show_progress(&self.progress);
        }
        if self.has_map {
            writeln!(io::stdout(), "{}", Message::regenerated(is_written))?;
        } else if is_written {
            self.has_map = true;
            writeln!(io::stdout(), "{}", Message::MAP)?;
        }
        Ok(())
    }

    fn keep_run(&mut self, run: &Level) -> io::Result<()> {
        self.kept += 1;
        if save_ended(&self.folder, self.kept, run).is_ok() {
            writeln!(io::stdout(), "{}", Message::kept(self.kept))?;
        }
        Ok(())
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
            let before = std::mem::replace(&mut self.shown, spot);
            self.drawn = Instant::now();
            self.overlay.show_progress(&self.progress);
            if let Some(spot) = spot {
                writeln!(io::stdout(), "{}", spot.line())?;
            } else if before.is_some() {
                writeln!(io::stdout(), "{}", Message::GONE)?;
            }
            if self.progress.slow() != self.slow {
                self.slow = self.progress.slow();
                writeln!(io::stdout(), "{}", Message::slow(&self.slow))?;
            }
        }
        Ok(())
    }

    fn wait(&mut self) -> io::Result<Ended> {
        let until = Instant::now() + RETRY;
        loop {
            self.report(Status::WaitingForCamera)?;
            match self.commands.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(command) => {
                    self.obey_all(Some(command));
                }
                Err(RecvTimeoutError::Timeout) => return Ok(Ended::Source),
                Err(RecvTimeoutError::Disconnected) => return Ok(Ended::Closed),
            }
        }
    }

    fn obey_all(&mut self, first: Option<Command>) -> Ended {
        let mut is_changed = first.is_some_and(|command| self.obey(command));
        let ended = loop {
            match self.commands.try_recv() {
                Ok(command) => is_changed |= self.obey(command),
                Err(TryRecvError::Empty) => break Ended::Source,
                Err(TryRecvError::Disconnected) => break Ended::Closed,
            }
        };
        if is_changed {
            self.save();
        }
        ended
    }

    fn watch(&mut self) -> Result<Ended, Box<dyn Error>> {
        self.save();
        let mut follower = Follower::start(self.ffmpeg, &self.source, self.area)?;
        let (mut watcher, mut frame) = (Watcher::knowing(self.place), Frame::default());
        let (mut bests, mut split) = (Reader::default(), None);
        let mut arrived = Instant::now();
        loop {
            if self.obey_all(None) == Ended::Closed {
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
            let is_real = ending.is_some_and(|ending| self.tally.is_real(&ending));
            let ran = ending.filter(|_| is_real).and_then(|ending| self.progress.ran(ending.time));
            let reached = ending.and_then(|_| self.progress.end(is_real));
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
                if is_real && !self.tally.paused() {
                    if let Some(ran) = &ran {
                        self.keep_run(ran)?;
                    }
                    writeln!(io::stdout(), "{}", Message::ended(ending, reached))?;
                }
                self.save();
                bests.look_again();
            } else if !self.is_saved && watcher.frame().is_multiple_of(SAVE_AGAIN) {
                self.save();
            }
            let seen = if watcher.timer_lost() { Status::LookingForTimer } else { Status::Counting };
            self.report(if watcher.is_cut_off() { Status::ClockCutOff } else { seen })?;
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

const MODES: [&str; 6] = ["live", "study", "replay", "find", "scan", "check"];

pub fn is_asked_for(mode: &OsStr) -> bool {
    MODES.iter().any(|&known| known == mode)
}

pub fn run(mode: &OsStr, rest: &[PathBuf]) -> Result<(), Box<dyn Error>> {
    let area = |text: &PathBuf| Area::parse(&text.to_string_lossy()).ok_or("That game area is not allowed");
    match (mode.to_str(), rest) {
        (Some("check"), [ffmpeg, recording]) => check(ffmpeg, recording.clone(), None),
        (Some("check"), [ffmpeg, recording, chosen]) => check(ffmpeg, recording.clone(), Some(area(chosen)?)),
        (Some("scan"), [ffmpeg, video, output]) => import(ffmpeg, video, output, None),
        (Some("scan"), [ffmpeg, video, output, map]) => import(ffmpeg, video, output, Level::load(map)),
        (Some("study"), [ffmpeg, video, output]) => study(ffmpeg, video.clone(), output),
        (Some("replay"), [ffmpeg, video, output]) => read_replay(ffmpeg, video, output, None),
        (Some("replay"), [ffmpeg, video, output, map]) => read_replay(ffmpeg, video, output, Level::load(map)),
        (Some("find"), [ffmpeg, folder, run, output]) => find_attempt(ffmpeg, folder, &run.to_string_lossy(), output, None, None),
        (Some("find"), [ffmpeg, folder, run, output, map]) => {
            find_attempt(ffmpeg, folder, &run.to_string_lossy(), output, Level::load(map), None)
        }
        (Some("find"), [ffmpeg, folder, run, output, map, saved]) => {
            find_attempt(ffmpeg, folder, &run.to_string_lossy(), output, Level::load(map), Level::load(saved))
        }
        (Some("live"), [ffmpeg, camera, output]) => live(ffmpeg, &camera.to_string_lossy(), output, None),
        (Some("live"), [ffmpeg, camera, output, chosen]) => live(ffmpeg, &camera.to_string_lossy(), output, Some(area(chosen)?)),
        _ => Err(USAGE.into()),
    }
}
