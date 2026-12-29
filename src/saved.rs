use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::attempts::{Ending, Outcome};
use crate::files::{numbers, replace};
use crate::level::Level;
use crate::progress::Spot;
use crate::proof::Proof;
use crate::scan::{Attempt, Part};
use crate::timer::Place;

const FOLDER: &str = "parts";
const ABOUT: &str = "about.txt";
const CLOCKS: &str = "clocks.txt";
const KNOWN_MAP: &str = "known.bin";
const BUILT_MAP: &str = "built.bin";
const COMPLETE: &str = "complete";
const FORMAT: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Finding,
    Following,
}

impl Pass {
    const fn name(self) -> &'static str {
        match self {
            Self::Finding => "find",
            Self::Following => "follow",
        }
    }
}

pub struct Saved {
    folder: PathBuf,
}

fn about(video: &Path, part_length: u32) -> io::Result<String> {
    let file = fs::metadata(video)?;
    let changed = file.modified()?.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
    let version = format!("{} {FORMAT}", env!("CARGO_PKG_VERSION"));
    Ok(format!("{version}\n{}\n{}\n{changed}\n{part_length}\n", video.display(), file.len()))
}

fn is_same_map(before: Option<&Level>, now: Option<&Level>) -> bool {
    match (before, now) {
        (None, None) => true,
        (Some(before), Some(now)) => before.is_same_level(now),
        _ => false,
    }
}

impl Saved {
    pub fn open(output: &Path, video: &Path, part_length: u32, known: Option<Level>) -> io::Result<(Self, Option<Level>)> {
        let saved = Self { folder: output.join(FOLDER) };
        let about = about(video, part_length)?;
        let before = Level::load(&saved.folder.join(KNOWN_MAP));
        let is_same = fs::read_to_string(saved.folder.join(ABOUT)).is_ok_and(|before| before == about);
        if is_same && is_same_map(before.as_ref(), known.as_ref()) {
            return Ok((saved, before));
        }
        if saved.folder.exists() {
            fs::remove_dir_all(&saved.folder)?;
        }
        fs::create_dir_all(&saved.folder)?;
        if let Some(known) = &known {
            known.save(&saved.folder.join(KNOWN_MAP))?;
        }
        replace(&saved.folder.join(ABOUT), &about)?;
        Ok((saved, known))
    }

    pub fn built_map(&self) -> Option<Level> {
        Level::load(&self.folder.join(BUILT_MAP))
    }

    pub fn keep_built_map(&self, map: &Level) -> io::Result<()> {
        map.save(&self.folder.join(BUILT_MAP))
    }

    pub fn clocks(&self) -> Vec<Place> {
        let text = fs::read_to_string(self.folder.join(CLOCKS)).unwrap_or_default();
        text.lines().filter_map(Place::parse).collect()
    }

    pub fn keep_clocks(&self, places: &[Place]) -> io::Result<()> {
        replace(&self.folder.join(CLOCKS), &places.iter().map(Place::write).collect::<String>())
    }

    fn part_file(&self, pass: Pass, part: u32) -> PathBuf {
        self.folder.join(format!("{}-{part}.txt", pass.name()))
    }

    fn run_file(&self, pass: Pass, part: u32, number: usize) -> PathBuf {
        self.folder.join(format!("{}-{part}-{number}.bin", pass.name()))
    }

    pub fn keep_part(&self, pass: Pass, part: u32, read: &Part) -> io::Result<()> {
        let mut text = format!("{}\n", read.first_start.unwrap_or(0));
        for (place, proof) in &read.proofs {
            text += &format!("proof;{};{}\n", place.write().trim_end(), proof.write());
        }
        if read.is_cut_off {
            text += "cut;;\n";
        }
        let kinds = read.found.iter().map(|attempt| ("found", attempt)).chain(read.open.iter().map(|attempt| ("open", attempt)));
        for (number, (kind, Attempt { ending, reached, run, place })) in kinds.enumerate() {
            if let Some(run) = run {
                run.save(&self.run_file(pass, part, number))?;
            }
            let numbers = [
                u64::from(ending.is_finish()),
                ending.frame,
                u64::from(ending.time),
                u64::from(ending.part_one.unwrap_or(0)),
                u64::from(run.is_some()),
                read.proofs.iter().position(|(known, _)| Some(*known) == *place).map_or(0, |index| index as u64 + 1),
            ];
            let spot = reached.map(|spot| spot.line()).unwrap_or_default();
            text += &format!("{kind};{};{spot}\n", numbers.map(|number| number.to_string()).join(","));
        }
        replace(&self.part_file(pass, part), &(text + COMPLETE))
    }

    pub fn part(&self, pass: Pass, part: u32) -> Option<Part> {
        let text = fs::read_to_string(self.part_file(pass, part)).ok()?;
        let mut lines = text.strip_suffix(COMPLETE)?.lines();
        let first_start = Some(lines.next()?.parse().ok()?).filter(|&start| start > 0);
        let mut read = Part { first_start, ..Part::default() };
        let mut number = 0;
        for line in lines {
            let mut fields = line.splitn(3, ';');
            let (kind, values, spot) = (fields.next()?, fields.next()?, fields.next()?);
            if kind == "proof" {
                read.proofs.push((Place::parse(values)?, Proof::parse(spot)?));
                continue;
            }
            if kind == "cut" {
                read.is_cut_off = true;
                continue;
            }
            let [finished, frame, time, part_one, has_run, place] = numbers::<u64, 6>(values)?;
            let ending = Ending {
                outcome: if finished == 1 { Outcome::Finished } else { Outcome::Failed },
                frame,
                time: u32::try_from(time).ok()?,
                part_one: Some(u32::try_from(part_one).ok()?).filter(|&time| time > 0),
            };
            let reached = if spot.is_empty() { None } else { Some(Spot::read(spot)?) };
            let run = if has_run == 1 { Some(Level::load(&self.run_file(pass, part, number))?) } else { None };
            number += 1;
            let place =
                usize::try_from(place).ok()?.checked_sub(1).and_then(|index| read.proofs.get(index)).map(|(place, _)| *place);
            let attempt = Attempt { ending, reached, run, place };
            match kind {
                "found" => read.found.push(attempt),
                "open" => read.open = Some(attempt),
                _ => return None,
            }
        }
        Some(read)
    }
}

#[cfg(test)]
mod tests {
    use super::{Pass, Saved};
    use crate::attempts::{Ending, Outcome};
    use crate::level::{Level, Section, Step};
    use crate::progress::Spot;
    use crate::proof::Proof;
    use crate::scan::{Attempt, Part};
    use crate::timer::Place;
    use std::fs;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ninji-saved-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("video.mkv"), "video").unwrap();
        folder
    }

    fn part() -> Part {
        let place = Place { left: 280.0, top: 2.5, wide: 2.66, tall: 2.32 };
        let path = vec![Step { time: 8, camera: (1, -30), mario: Some((23, 99)) }];
        let run = Level { total: 900, sections: vec![Section { path, ..Section::default() }] };
        let found = Attempt {
            ending: Ending { outcome: Outcome::Finished, frame: 5000, time: 2960, part_one: Some(1362) },
            reached: Some(Spot { section: 1, x: 300, y: 40, time: 2958, gap: Some(-12) }),
            run: Some(run),
            place: Some(place),
        };
        let open = Attempt {
            ending: Ending { outcome: Outcome::Failed, frame: 9000, time: 700, part_one: None },
            reached: None,
            run: None,
            place: None,
        };
        let proofs = vec![(place, Proof { digits: [1, 2, 3, 4, 5], steps: 20, wrong: 1 })];
        Part { found: vec![found], first_start: Some(12), open: Some(open), proofs, is_cut_off: true, missing: 0 }
    }

    #[test]
    fn a_saved_part_comes_back_the_same() {
        let folder = scratch("same");
        let video = folder.join("video.mkv");
        let (saved, _) = Saved::open(&folder, &video, 60, None).unwrap();
        saved.keep_part(Pass::Following, 3, &part()).unwrap();
        let (saved, _) = Saved::open(&folder, &video, 60, None).unwrap();
        let (kept, wanted) = (saved.part(Pass::Following, 3).unwrap(), part());
        assert_eq!(kept.first_start, wanted.first_start);
        assert!(kept.proofs == wanted.proofs && kept.is_cut_off);
        assert_eq!(kept.found[0].ending, wanted.found[0].ending);
        assert_eq!(kept.found[0].place, wanted.found[0].place);
        assert_eq!(kept.found[0].reached, wanted.found[0].reached);
        assert_eq!(kept.found[0].run.as_ref().map(Level::key), wanted.found[0].run.as_ref().map(Level::key));
        assert_eq!(kept.open.unwrap().ending, wanted.open.unwrap().ending);
        assert!(saved.part(Pass::Finding, 3).is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_part_cut_short_on_disk_is_read_again() {
        let folder = scratch("short");
        let (saved, _) = Saved::open(&folder, &folder.join("video.mkv"), 60, None).unwrap();
        saved.keep_part(Pass::Finding, 0, &part()).unwrap();
        let file = saved.part_file(Pass::Finding, 0);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, &text[..text.len() - 20]).unwrap();
        assert!(saved.part(Pass::Finding, 0).is_none());
        saved.keep_part(Pass::Finding, 0, &part()).unwrap();
        fs::write(saved.run_file(Pass::Finding, 0, 0), "").unwrap();
        assert!(saved.part(Pass::Finding, 0).is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn another_or_changed_recording_starts_over() {
        let folder = scratch("other");
        let video = folder.join("video.mkv");
        let keep = || Saved::open(&folder, &video, 60, None).unwrap().0.keep_part(Pass::Finding, 0, &part()).unwrap();
        let is_kept = |length| Saved::open(&folder, &video, length, None).unwrap().0.part(Pass::Finding, 0).is_some();
        keep();
        assert!(is_kept(60));
        assert!(!is_kept(90));
        keep();
        fs::write(&video, "a longer video").unwrap();
        assert!(!is_kept(60));
        fs::remove_dir_all(folder).unwrap();
    }
}
