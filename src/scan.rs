use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;

use crate::attempts::{Ending, Outcome, Watcher};
use crate::control::{Message, Scanned};
use crate::level::Level;
use crate::library::seconds_long;
use crate::overlay::{LEVEL, save_ended};
use crate::progress::{Progress, Spot};
use crate::proof::{CUT_OFF, Proof};
use crate::recording::{Follower, Frame};
use crate::saved::{Pass, Saved};
use crate::timeline::FRAMES_PER_SECOND;
use crate::timer::{self, Place, Row};

const SHORTEST_PART: u32 = 60;
const LONGEST_PART: u32 = 240;
const PARTS_PER_READER: u32 = 4;
const LONGEST: u32 = 7 * 24 * 3600;
const THREADS_PER_READER: usize = 3;
const MOST_READERS: usize = 8;
const TELL_EVERY: u64 = 300;
const SAME_ENDING: u64 = 30;
const GIVE_UP_AFTER: u64 = 1800;
const SEARCH_EVERY_KEYFRAMES: u32 = 3;
const SEARCH_EVERY_FRAMES: u64 = 720;
const MOST_LOOKS: usize = 12;
const AGREED: usize = 3;
const SURELY_CUT_OFF: usize = 2;
const SAME_SPOT: f32 = 0.5;
const SAME_SIZE: f32 = 0.005;
const MAPS_TRIED: usize = 5;
const LAST_FRAMES: u64 = 60;
const TAIL: u32 = 15;
const TICKS_PER_STEP: u32 = 4;
const LEAST_FOLLOWED: u32 = 3;
const FROZEN: u64 = 600;
const WHOLE: u32 = 100;
const FIRST_LOOK: u32 = 35;

pub(crate) struct Attempt {
    pub ending: Ending,
    pub reached: Option<Spot>,
    pub run: Option<Level>,
    pub place: Option<Place>,
}

#[derive(Default)]
pub(crate) struct Part {
    pub found: Vec<Attempt>,
    pub first_start: Option<u64>,
    pub open: Option<Attempt>,
    pub missing: u32,
    pub proofs: Vec<(Place, Proof)>,
    pub is_cut_off: bool,
}

struct Read {
    attempts: Vec<Attempt>,
    missing: u32,
    is_refused: bool,
    is_proven: bool,
    parts: u32,
}

enum News {
    Read(u32, u32),
    Seen(Ending),
    Done(u32, Part),
}

enum Clock {
    At(Place),
    Missing,
    CutOff,
    Unreadable,
    PastTheEnd,
}

struct Scan<'a> {
    ffmpeg: &'a Path,
    video: &'a Path,
    seconds: Option<u32>,
    part_length: u32,
    saved: &'a Saved,
}

fn readers() -> usize {
    let threads = thread::available_parallelism().map_or(1, usize::from);
    (threads / THREADS_PER_READER).clamp(1, MOST_READERS)
}

fn part_length(seconds: Option<u32>) -> u32 {
    let wanted = seconds.map(|seconds| seconds / (readers() as u32 * PARTS_PER_READER));
    wanted.map_or(LONGEST_PART, |wanted| wanted.clamp(SHORTEST_PART, LONGEST_PART))
}

fn second_of(frame: u64) -> u32 {
    u32::try_from(frame / u64::from(FRAMES_PER_SECOND)).unwrap_or(u32::MAX)
}

fn is_followed(run: &Level, time: u32) -> bool {
    let steps: usize = run.sections.iter().map(|section| section.path.len()).sum();
    steps as u32 * TICKS_PER_STEP * LEAST_FOLLOWED >= time
}

fn is_same(one: &Place, other: &Place) -> bool {
    let near = |a: f32, b: f32, most: f32| (a - b).abs() <= most;
    near(one.left, other.left, SAME_SPOT)
        && near(one.top, other.top, SAME_SPOT)
        && near(one.wide, other.wide, SAME_SIZE)
        && near(one.tall, other.tall, SAME_SIZE)
}

fn whole_proof(place: &Place, all: &[(Place, Proof)]) -> Proof {
    let mut proof = Proof::default();
    all.iter().filter(|(other, _)| is_same(place, other)).for_each(|(_, more)| proof.join(more));
    proof
}

fn most_agreed(places: &[Place]) -> Option<(usize, Place)> {
    let votes = |place: &Place| places.iter().filter(|other| is_same(place, other)).count();
    places.iter().rev().map(|place| (votes(place), *place)).max_by_key(|&(votes, _)| votes)
}

struct Layouts<'a> {
    places: Mutex<Vec<Place>>,
    measuring: Mutex<()>,
    saved: &'a Saved,
}

impl<'a> Layouts<'a> {
    fn new(saved: &'a Saved) -> Self {
        Self { places: Mutex::new(saved.clocks()), measuring: Mutex::default(), saved }
    }

    fn is_empty(&self) -> bool {
        self.places.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    fn known(&self, frame: &Frame) -> Option<Place> {
        let places = self.places.lock().unwrap_or_else(PoisonError::into_inner).clone();
        places.into_iter().find(|&place| timer::read(&frame.gray, place, Row::Total).is_some())
    }

    fn measure(&self, first: Place, follower: &mut Follower, frame: &mut Frame) -> Place {
        let _one_at_a_time = self.measuring.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(place) = self.known(frame) {
            return place;
        }
        let mut looks = vec![first];
        while looks.len() < MOST_LOOKS
            && most_agreed(&looks).is_none_or(|(votes, _)| votes < AGREED)
            && follower.next_frame(frame)
        {
            looks.extend(timer::find(&frame.gray).filter(|place| !place.is_cut_off()));
        }
        let place = most_agreed(&looks).map_or(first, |(_, place)| place);
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        places.push(place);
        drop(self.saved.keep_clocks(&places));
        place
    }
}

#[derive(Default)]
struct Still {
    picture: Vec<u8>,
    since: u64,
}

impl Still {
    fn frozen(&self, now: u64) -> Option<(u64, u64)> {
        (now - self.since >= FROZEN).then_some((self.since, now))
    }

    fn ended_by(&mut self, picture: &[u8], now: u64) -> Option<(u64, u64)> {
        if self.picture == picture {
            return None;
        }
        let frozen = self.frozen(now);
        self.picture.clear();
        self.picture.extend_from_slice(picture);
        self.since = now;
        frozen
    }
}

fn joined(parts: impl IntoIterator<Item = Part>) -> Vec<Attempt> {
    let mut all: Vec<Attempt> = Vec::new();
    let mut open: Option<Attempt> = None;
    for part in parts {
        if let Some(start) = part.first_start
            && let Some(mut attempt) = open.take().filter(|attempt| start > attempt.ending.frame)
        {
            attempt.ending.frame = start;
            all.push(attempt);
        }
        let covered = all.last().map_or(0, |attempt| attempt.ending.frame + SAME_ENDING);
        let is_new = |attempt: &Attempt| all.is_empty() || attempt.ending.frame > covered;
        let new: Vec<Attempt> = part.found.into_iter().filter(is_new).collect();
        all.extend(new);
        open = part.open.or(open);
    }
    all
}

impl Scan<'_> {
    fn first_frame(&self, part: u32) -> u64 {
        u64::from(part * self.part_length * FRAMES_PER_SECOND)
    }

    fn find_clock(&self, part: u32, layouts: &Layouts) -> io::Result<Clock> {
        let mut follower = Follower::start_keyframes(self.ffmpeg, self.video, part * self.part_length, self.part_length)?;
        let (mut frame, mut count, mut cut_off) = (Frame::default(), 0_u32, Vec::new());
        while follower.next_frame(&mut frame) {
            if let Some(place) = layouts.known(&frame) {
                return Ok(Clock::At(place));
            }
            if count.is_multiple_of(SEARCH_EVERY_KEYFRAMES)
                && let Some(first) = timer::find(&frame.gray)
            {
                if !first.is_cut_off() {
                    return Ok(Clock::At(layouts.measure(first, &mut follower, &mut frame)));
                }
                cut_off.push(first);
            }
            count += 1;
        }
        if most_agreed(&cut_off).is_some_and(|(votes, _)| votes >= SURELY_CUT_OFF) {
            return Ok(Clock::CutOff);
        }
        let start = part * self.part_length;
        if count > 0 {
            let tail = self.part_length.min(TAIL);
            return Ok(match self.find_clock_between(start + self.part_length - tail, tail, layouts)? {
                Clock::At(place) => Clock::At(place),
                _ => Clock::Missing,
            });
        }
        File::open(self.video)?;
        match self.find_clock_between(start, self.part_length, layouts)? {
            Clock::Unreadable if self.seconds.is_none() || self.is_last(part) => Ok(Clock::PastTheEnd),
            clock => Ok(clock),
        }
    }

    fn seconds_read(&self, parts: u32) -> io::Result<u32> {
        let before = parts.saturating_sub(1) * self.part_length;
        let mut follower = Follower::start_between(self.ffmpeg, self.video, before, self.part_length)?;
        let (mut frame, mut count) = (Frame::default(), 0);
        while follower.next_frame(&mut frame) {
            count += 1;
        }
        Ok(before + second_of(count))
    }

    fn is_last(&self, part: u32) -> bool {
        self.seconds.is_some_and(|seconds| (part + 1) * self.part_length >= seconds)
    }

    fn find_clock_between(&self, from: u32, seconds: u32, layouts: &Layouts) -> io::Result<Clock> {
        let mut follower = Follower::start_between(self.ffmpeg, self.video, from, seconds)?;
        let (mut frame, mut count) = (Frame::default(), 0_u64);
        while follower.next_frame(&mut frame) {
            if count.is_multiple_of(SEARCH_EVERY_FRAMES)
                && let Some(place) = layouts.known(&frame).or_else(|| timer::find(&frame.gray))
                && !place.is_cut_off()
            {
                return Ok(Clock::At(layouts.measure(place, &mut follower, &mut frame)));
            }
            count += 1;
        }
        Ok(if count == 0 { Clock::Unreadable } else { Clock::Missing })
    }

    fn lost_between(&self, part: u32, (from, to): (u64, u64)) -> io::Result<bool> {
        let (from, to) = (second_of(from) + 1, second_of(to));
        let mut follower = Follower::start_between(self.ffmpeg, self.video, part * self.part_length + from, to - from)?;
        let is_lost = !follower.next_frame(&mut Frame::default());
        if is_lost {
            File::open(self.video)?;
        }
        Ok(is_lost)
    }

    fn read(&self, part: u32, place: Place, map: Option<&Level>, told: &Sender<News>) -> io::Result<Part> {
        let mut follower = Follower::start_at(self.ffmpeg, self.video, part * self.part_length)?;
        let (mut watcher, mut frame) = (Watcher::proven_later(place), Frame::default());
        let mut progress = Progress::only_path(map.cloned().unwrap_or_default());
        let mut read = Part::default();
        let (start, own) = (self.first_frame(part), self.first_frame(1));
        let (mut lost_since, mut is_whole, mut still, mut missing) = (0, false, Still::default(), 0);
        let own_frames = |(from, to): (u64, u64)| to.min(own) - from.min(own);
        while follower.next_frame(&mut frame) {
            if let Some(frozen) = still.ended_by(&frame.gray, watcher.frame())
                && self.lost_between(part, frozen)?
            {
                missing += own_frames(frozen);
                watcher.forget_run();
                progress.end(false);
            }
            let ending = watcher.feed(&frame.gray);
            let now = watcher.frame();
            if let Some(mut ending) = ending {
                let run = progress.ran(ending.time);
                ending.frame = start + now;
                let _ = told.send(News::Seen(ending));
                read.found.push(Attempt { ending, reached: progress.end(false), run, place: watcher.place() });
            }
            if watcher.running().is_some() {
                read.first_start.get_or_insert(start + now);
            }
            if let (Some(place), Some(time), 0) = (watcher.place(), watcher.running(), now % 2) {
                progress.follow(&frame.gray, &frame.color, place, time);
            }
            if now <= own && now.is_multiple_of(TELL_EVERY) {
                let _ = told.send(News::Read(part, second_of(now)));
            }
            if !watcher.timer_lost() {
                lost_since = now;
            }
            let is_over = ending.is_some() || watcher.running().is_none() || now - lost_since > GIVE_UP_AFTER;
            if now >= own && is_over {
                is_whole = true;
                break;
            }
        }
        if let Some(frozen) = still.frozen(watcher.frame())
            && self.lost_between(part, frozen)?
        {
            missing += own_frames(frozen);
            watcher.forget_run();
        }
        if !is_whole && self.seconds.is_some() && !self.is_last(part) {
            File::open(self.video)?;
            let expected = u64::from(self.seconds.unwrap_or(0) * FRAMES_PER_SECOND);
            let reached = start + watcher.frame();
            if reached + LAST_FRAMES < expected {
                missing += own.saturating_sub(watcher.frame()).max(1);
            }
        }
        read.proofs = watcher.proofs().to_vec();
        read.missing = missing.div_ceil(u64::from(FRAMES_PER_SECOND)) as u32;
        if read.found.last().is_some_and(|attempt| attempt.ending.frame >= start + own) {
            return Ok(read);
        }
        read.open = watcher.running().map(|time| {
            let ending = Ending { outcome: Outcome::Failed, frame: start + watcher.frame(), time, part_one: watcher.part_one() };
            let run = progress.ran(time);
            Attempt { ending, reached: progress.end(false), run, place: watcher.place() }
        });
        Ok(read)
    }

    fn attempts(
        &self,
        layouts: &Layouts,
        pass: Pass,
        map: Option<&Level>,
        tell: impl Fn(u32),
        seen: impl Fn(&Ending),
    ) -> io::Result<Read> {
        let parts = self.seconds.unwrap_or(LONGEST).div_ceil(self.part_length).max(1);
        let (next, end) = (AtomicU32::new(0), AtomicU32::new(parts));
        let mut done: BTreeMap<u32, Part> = (0..parts).filter_map(|part| Some((part, self.saved.part(pass, part)?))).collect();
        let already: BTreeSet<u32> = done.keys().copied().collect();
        for attempt in done.values().flat_map(|part| &part.found) {
            seen(&attempt.ending);
        }
        if !done.is_empty() {
            tell(done.len() as u32 * self.part_length);
        }
        let (sender, news) = mpsc::channel();
        let read_parts = |told: Sender<News>| -> io::Result<()> {
            loop {
                let part = next.fetch_add(1, Ordering::Relaxed);
                if part >= end.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if already.contains(&part) {
                    continue;
                }
                let read = match self.find_clock(part, layouts)? {
                    Clock::At(place) => self.read(part, place, map, &told)?,
                    Clock::Missing => Part::default(),
                    Clock::CutOff => Part { is_cut_off: true, ..Part::default() },
                    Clock::Unreadable => Part { missing: self.part_length, ..Part::default() },
                    Clock::PastTheEnd => {
                        end.fetch_min(part, Ordering::Relaxed);
                        continue;
                    }
                };
                if told.send(News::Done(part, read)).is_err() {
                    return Ok(());
                }
            }
        };
        thread::scope(|scope| {
            let read_parts = &read_parts;
            let start = |told| scope.spawn(move || read_parts(told));
            let working: Vec<_> = (0..readers()).map(|_| start(sender.clone())).collect();
            drop(sender);
            let mut partly = BTreeMap::new();
            for news in news {
                match news {
                    News::Seen(ending) => seen(&ending),
                    News::Read(part, seconds) => drop(partly.insert(part, seconds)),
                    News::Done(part, read) => {
                        partly.remove(&part);
                        if read.missing == 0 {
                            drop(self.saved.keep_part(pass, part, &read));
                        }
                        done.insert(part, read);
                    }
                }
                tell(done.len() as u32 * self.part_length + partly.values().sum::<u32>());
            }
            for worker in working {
                worker.join().map_err(|_| io::Error::other("A part of the recording could not be read"))??;
            }
            let proofs: Vec<(Place, Proof)> = done.values().flat_map(|part| part.proofs.clone()).collect();
            let is_enough = |place: &Place| whole_proof(place, &proofs).is_enough_for(place);
            let mut is_refused = false;
            for part in done.values_mut() {
                if part.is_cut_off {
                    part.missing = self.part_length;
                }
                is_refused |= part.is_cut_off || !part.proofs.iter().all(|(place, _)| is_enough(place));
                let is_sure = |attempt: &Attempt| attempt.place.as_ref().is_none_or(is_enough);
                let (found, unsure): (Vec<_>, Vec<_>) = std::mem::take(&mut part.found).into_iter().partition(is_sure);
                part.found = found;
                let open = part.open.take_if(|attempt| !is_sure(attempt));
                let refused: u32 = unsure.iter().chain(&open).map(|attempt| attempt.ending.time.div_ceil(100)).sum();
                part.missing = (part.missing + refused).min(self.part_length);
            }
            let missing = done.values().map(|part| part.missing).sum::<u32>().min(self.seconds.unwrap_or(u32::MAX));
            let parts = done.len() as u32;
            let attempts = joined(done.into_values());
            let is_right = |attempt: &Attempt| attempt.place.is_some_and(|place| whole_proof(&place, &proofs).is_right());
            let is_proven = !attempts.is_empty() && attempts.iter().all(is_right);
            Ok(Read { attempts, missing, is_refused, is_proven, parts })
        })
    }
}

const NOT_A_VIDEO: &str = "The file could not be read as a video";
const NO_CLOCK: &str = "The game clock was not found in the recording";

pub fn scan(
    ffmpeg: &Path,
    video: &Path,
    output: &Path,
    known: Option<Level>,
    draw: impl Fn(u32, u32) -> Option<Level>,
) -> Result<(), Box<dyn Error>> {
    let seconds = seconds_long(ffmpeg, video);
    let part_length = part_length(seconds);
    let (saved, known) = Saved::open(output, video, part_length, known)?;
    let scan = Scan { ffmpeg, video, seconds, part_length, saved: &saved };
    let length = seconds.unwrap_or(0);
    println!("{}", Scanned::length(length));
    let layouts = Layouts::new(&saved);
    let tell = |before: u32, share: u32| {
        move |read: u32| {
            println!("{}", Scanned::reached(if length > 0 { (before + read.min(length) * share) / WHOLE } else { read }))
        }
    };
    let seen = |ending: &Ending| println!("{}", Scanned::seen(ending));
    let Read { attempts, missing, is_refused, is_proven, parts } = if let Some(map) = known {
        scan.attempts(&layouts, Pass::Following, Some(&map), tell(0, WHOLE), seen)?
    } else {
        let found = scan.attempts(&layouts, Pass::Finding, None, tell(0, FIRST_LOOK), seen)?;
        let mut finishes: Vec<&Ending> =
            found.attempts.iter().map(|attempt| &attempt.ending).filter(|ending| ending.is_finish()).collect();
        finishes.sort_by_key(|ending| ending.time);
        let drawn = |ending: &&Ending| draw(second_of(ending.frame), ending.time);
        println!("{}", Scanned::BUILDING_MAP);
        match saved.built_map().or_else(|| finishes.iter().take(MAPS_TRIED).find_map(drawn)) {
            Some(map) => {
                saved.keep_built_map(&map)?;
                map.save(&output.join(LEVEL))?;
                println!("{}", Scanned::PROCESSING);
                scan.attempts(&layouts, Pass::Following, Some(&map), tell(length * FIRST_LOOK, WHOLE - FIRST_LOOK), |_| ())?
            }
            None => found,
        }
    };
    if is_proven {
        println!("{}", Scanned::PROVEN);
    }
    if attempts.is_empty() && is_refused {
        println!("{}", Scanned::REFUSED);
        return Err(CUT_OFF.into());
    }
    if attempts.is_empty() && layouts.is_empty() {
        return Err(if seconds.is_none() { NOT_A_VIDEO } else { NO_CLOCK }.into());
    }
    if seconds.is_none() {
        println!("{}", Scanned::length(scan.seconds_read(parts)?));
    }
    if missing > 0 {
        println!("{}", Scanned::unread(missing));
    }
    for (number, Attempt { ending, reached, run, .. }) in (1..).zip(attempts) {
        let is_saved =
            run.filter(|run| is_followed(run, ending.time)).is_some_and(|run| save_ended(output, number, &run).is_ok());
        println!("{}", Scanned::found(second_of(ending.frame), is_saved.then_some(number), &Message::ended(ending, reached)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Attempt, Part, Still, joined, most_agreed};
    use crate::attempts::{Ending, Outcome};
    use crate::timer::Place;

    #[test]
    fn the_clock_position_most_looks_agree_on_is_used() {
        let at = |top: f32, tall: f32| Place { left: 274.74, top, wide: 2.668, tall };
        let places = [at(4.56, 2.11), at(2.44, 2.32), at(3.99, 2.224), at(2.44, 2.32), at(2.6, 2.322)];
        let (votes, place) = most_agreed(&places).expect("one of them");
        assert_eq!((votes, place.tall), (3, 2.32));
        assert!(most_agreed(&[]).is_none());
    }

    fn attempt(frame: u64, time: u32) -> Attempt {
        Attempt {
            ending: Ending { outcome: Outcome::Failed, frame, time, part_one: None },
            reached: None,
            run: None,
            place: None,
        }
    }

    fn times(parts: Vec<Part>) -> Vec<(u64, u32)> {
        joined(parts).iter().map(|attempt| (attempt.ending.frame, attempt.ending.time)).collect()
    }

    #[test]
    fn only_a_long_frozen_picture_is_suspicious() {
        let mut still = Still::default();
        assert_eq!(still.ended_by(&[1], 0), None);
        assert_eq!(still.ended_by(&[1], 599), None);
        assert_eq!(still.ended_by(&[2], 599), None);
        assert_eq!(still.ended_by(&[2], 1300), None);
        assert_eq!(still.frozen(1300), Some((599, 1300)));
        assert_eq!(still.ended_by(&[3], 1301), Some((599, 1301)));
    }

    #[test]
    fn a_run_across_two_parts_counts_once() {
        let first = Part { found: vec![attempt(500, 700), attempt(15_000, 1900)], first_start: Some(10), ..Part::default() };
        let second =
            Part { found: vec![attempt(15_001, 1900), attempt(16_000, 800)], first_start: Some(14_401), ..Part::default() };
        assert_eq!(times(vec![first, second]), [(500, 700), (15_000, 1900), (16_000, 800)]);
    }

    #[test]
    fn a_run_left_open_ends_when_the_next_one_starts() {
        let open = |frame| Part { first_start: Some(10), open: Some(attempt(frame, 900)), ..Part::default() };
        let later = || Part { found: vec![attempt(90_000, 300)], first_start: Some(80_000), ..Part::default() };
        assert_eq!(times(vec![open(17_000), Part::default(), later()]), [(80_000, 900), (90_000, 300)]);
        assert_eq!(times(vec![open(85_000), later()]), [(90_000, 300)]);
        assert_eq!(times(vec![open(17_000)]), []);
    }
}
