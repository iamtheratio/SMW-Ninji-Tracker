use crate::attempts::{Ending, Outcome};
use crate::bests::{self, GameBests};
use crate::files::numbers;
use crate::progress::Spot;
use crate::tally::{Counts, Tally};
use crate::timeline::{SlowSpots, read_spots, write_spots};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Pause,
    Resume,
    StartOver,
    Add(Outcome, Option<u32>),
    Remove(Outcome, Option<u32>),
    Compare(Option<i64>),
    Shortest(u32),
    Regenerate(bool),
}

impl Command {
    pub fn line(self) -> String {
        let attempt = |action: &str, outcome: Outcome, time: Option<u32>| {
            let finished = u8::from(outcome == Outcome::Finished);
            format!("{action},{finished},{}", time.map_or_else(String::new, |time| time.to_string()))
        };
        match self {
            Self::Pause => "pause".to_owned(),
            Self::Resume => "resume".to_owned(),
            Self::StartOver => "start-over".to_owned(),
            Self::Add(outcome, time) => attempt("add", outcome, time),
            Self::Remove(outcome, time) => attempt("remove", outcome, time),
            Self::Shortest(time) => format!("shortest,{time}"),
            Self::Regenerate(wanted) => format!("regenerate,{}", u8::from(wanted)),
            Self::Compare(run) => format!("compare,{}", run.map_or_else(String::new, |run| run.to_string())),
        }
    }

    pub fn read(line: &str) -> Option<Self> {
        let parts: Vec<&str> = line.split(',').collect();
        match parts.as_slice() {
            ["pause"] => Some(Self::Pause),
            ["resume"] => Some(Self::Resume),
            ["start-over"] => Some(Self::StartOver),
            ["regenerate", "1"] => Some(Self::Regenerate(true)),
            ["regenerate", "0"] => Some(Self::Regenerate(false)),
            ["compare", ""] => Some(Self::Compare(None)),
            ["compare", run] => run.parse().ok().map(|run| Self::Compare(Some(run))),
            ["shortest", time] => time.parse().ok().map(Self::Shortest),
            [action, finished, time] => {
                let outcome = match *finished {
                    "0" => Outcome::Failed,
                    "1" => Outcome::Finished,
                    _ => return None,
                };
                let time = if time.is_empty() { None } else { Some(time.parse().ok()?) };
                match *action {
                    "add" => Some(Self::Add(outcome, time)),
                    "remove" => Some(Self::Remove(outcome, time)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub fn apply(self, tally: &mut Tally) {
        match self {
            Self::Pause => tally.set_paused(true),
            Self::Resume => tally.set_paused(false),
            Self::StartOver => tally.start_over(),
            Self::Add(outcome, time) => tally.add(outcome, time),
            Self::Remove(outcome, time) => tally.remove(outcome, time),
            Self::Shortest(time) => tally.set_shortest(time),
            Self::Compare(_) | Self::Regenerate(_) => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    WaitingForCamera,
    LookingForTimer,
    Counting,
    ClockCutOff,
}

impl Status {
    const ALL: [Self; 4] = [Self::WaitingForCamera, Self::LookingForTimer, Self::Counting, Self::ClockCutOff];

    pub const fn text(self) -> &'static str {
        match self {
            Self::WaitingForCamera => "No Game Video Yet",
            Self::LookingForTimer => "Start a Run to Begin",
            Self::Counting => "Counting",
            Self::ClockCutOff => "Clock Is Cut Off",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub status: Status,
    pub paused: bool,
    pub counts: Counts,
}

impl Report {
    pub fn line(&self) -> String {
        let Counts { failed, finished, best, played_seconds, .. } = self.counts;
        let status = Status::ALL.iter().position(|&status| status == self.status).unwrap_or(0);
        format!("report,{status},{},{failed},{finished},{},{played_seconds}", u8::from(self.paused), best.unwrap_or(0))
    }

    pub fn read(line: &str) -> Option<Self> {
        let [status, paused, failed, finished, best, played_seconds] = numbers::<u64, 6>(line.strip_prefix("report,")?)?;
        let (failed, finished) = (u32::try_from(failed).ok()?, u32::try_from(finished).ok()?);
        let best = Some(u32::try_from(best).ok()?).filter(|&best| best > 0);
        let counts = Counts { attempts: failed.saturating_add(finished), failed, finished, best, played_seconds };
        Some(Self { status: *Status::ALL.get(usize::try_from(status).ok()?)?, paused: paused == 1, counts })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reached {
    pub section: u32,
    pub screen: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub outcome: Outcome,
    pub time: Option<u32>,
    pub part_one: Option<u32>,
    pub reached: Option<Reached>,
}

impl Ended {
    pub fn finish(&self) -> Option<u32> {
        self.time.filter(|_| self.outcome == Outcome::Finished)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub second: u32,
    pub path: Option<u32>,
    pub ended: Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scanned {
    Length(u32),
    Reached(u32),
    Seen(Outcome, u32),
    BuildingMap,
    Processing,
    Refused,
    Proven,
    Unread(u32),
    Found(Found),
}

impl Scanned {
    pub fn length(seconds: u32) -> String {
        format!("length,{seconds}")
    }

    pub fn reached(second: u32) -> String {
        format!("reached,{second}")
    }

    pub fn unread(seconds: u32) -> String {
        format!("unread,{seconds}")
    }

    pub const BUILDING_MAP: &str = "doing,map";
    pub const PROCESSING: &str = "doing,paths";
    pub const REFUSED: &str = "doing,refused";
    pub const PROVEN: &str = "doing,proven";

    pub fn seen(ending: &Ending) -> String {
        format!("seen,{},{}", u8::from(ending.is_finish()), ending.time)
    }

    pub fn found(second: u32, path: Option<u32>, ended: &str) -> String {
        format!("found,{second},{},{ended}", path.unwrap_or(0))
    }

    pub fn read(line: &str) -> Option<Self> {
        let (kind, rest) = line.split_once(',')?;
        match kind {
            "length" => rest.parse().ok().map(Self::Length),
            "unread" => rest.parse().ok().map(Self::Unread),
            "reached" => rest.parse().ok().map(Self::Reached),
            "doing" => match line {
                Self::BUILDING_MAP => Some(Self::BuildingMap),
                Self::PROCESSING => Some(Self::Processing),
                Self::REFUSED => Some(Self::Refused),
                Self::PROVEN => Some(Self::Proven),
                _ => None,
            },
            "seen" => {
                let [finished, time] = numbers::<u32, 2>(rest)?;
                Some(Self::Seen(if finished == 1 { Outcome::Finished } else { Outcome::Failed }, time))
            }
            "found" => {
                let mut parts = rest.splitn(3, ',');
                let (second, path) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
                let Some(Message::Ended(ended)) = Message::read(parts.next()?) else { return None };
                Some(Self::Found(Found { second, path: Some(path).filter(|&path| path > 0), ended }))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    Report(Report),
    Ended(Ended),
    Spot(Spot),
    Bests(GameBests),
    Split(u32),
    Slow(SlowSpots),
    Kept(u32),
    Map,
    Gone,
    Regenerated(bool),
}

impl Message {
    pub fn ended(ending: Ending, spot: Option<Spot>) -> String {
        let (section, screen) = spot.map_or((0, 0), |spot| (spot.section + 1, spot.screen()));
        let finished = u8::from(ending.outcome == Outcome::Finished);
        format!("ended,{finished},{},{section},{screen},{}", ending.time, ending.part_one.unwrap_or(0))
    }

    pub fn bests(bests: GameBests) -> String {
        format!("bests,{}", bests::write(bests))
    }

    pub fn split(part_one: u32) -> String {
        format!("split,{part_one}")
    }

    pub fn slow(spots: &SlowSpots) -> String {
        format!("slow,{}", write_spots(spots))
    }

    pub fn kept(number: u32) -> String {
        format!("kept,{number}")
    }

    pub fn regenerated(is_same_level: bool) -> String {
        format!("regenerated,{}", u8::from(is_same_level))
    }

    pub const MAP: &str = "map";
    pub const GONE: &str = "gone";

    pub fn read(line: &str) -> Option<Self> {
        if line == Self::MAP {
            return Some(Self::Map);
        }
        if line == Self::GONE {
            return Some(Self::Gone);
        }
        if let Some(is_same_level) = line.strip_prefix("regenerated,") {
            return Some(Self::Regenerated(is_same_level == "1"));
        }
        if let Some(part_one) = line.strip_prefix("split,") {
            return part_one.parse().ok().map(Self::Split);
        }
        if let Some(number) = line.strip_prefix("kept,") {
            return number.parse().ok().map(Self::Kept);
        }
        if let Some(spots) = line.strip_prefix("slow,") {
            return read_spots(spots).map(Self::Slow);
        }
        if let Some(times) = line.strip_prefix("bests,") {
            return bests::parse(times).map(Self::Bests);
        }
        let Some(ended) = line.strip_prefix("ended,") else {
            return Report::read(line).map(Self::Report).or_else(|| Spot::read(line).map(Self::Spot));
        };
        let [finished, time, section, screen, part_one] = numbers(ended)?;
        let outcome = match finished {
            0 => Outcome::Failed,
            1 => Outcome::Finished,
            _ => return None,
        };
        let part_one = Some(part_one).filter(|&part| part > 0 && part <= time);
        let reached = (section > 0).then_some(Reached { section, screen });
        Some(Self::Ended(Ended { outcome, time: Some(time), part_one, reached }))
    }
}
