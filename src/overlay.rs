use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::bests::Bests;
use crate::files::{replace, replace_bytes};
use crate::icons::{self, Icon};
use crate::language::Language;
use crate::level::Level;
use crate::look::{BESTS, Look, NUMBERS};
use crate::progress::Progress;
use crate::tally::Counts;
use crate::timeline::SlowSpot;

pub const LEVEL: &str = "level.bin";
pub const PAGE_NAME: &str = "overlay.html";
pub const SESSION: &str = "session.txt";
const ENDED: &str = "ended";
const RUNS: &str = "runs";
const LEVEL_SCRIPT: &str = "level.js";
const PICTURES: [&str; 2] = ["level-1.bmp", "level-2.bmp"];
pub const LABELS: [&str; 6] = [
    "Map will be generated after first completed run.",
    "Section {}, Screen {}",
    "Last Finish",
    "Stopped",
    "Turned Back",
    "Slower",
];
const PAGE: &str = include_str!("../assets/overlay.html");

pub struct Overlay {
    numbers: PathBuf,
    progress: PathBuf,
    shown: Option<Counts>,
}

pub fn script(counts: &Counts) -> String {
    let Counts { attempts, failed, finished, played_seconds, .. } = counts;
    format!("show({{\"attempts\":{attempts},\"failed\":{failed},\"finished\":{finished},\"played\":{played_seconds}}});\n")
}

fn words_script(language: Language) -> String {
    let labels = NUMBERS.into_iter().map(|(_, name)| name).chain(BESTS).chain(LABELS);
    let said: Vec<String> = labels.map(|english| format!("\"{english}\":\"{}\"", language.say(english))).collect();
    format!("words(\"{}\",{{{}}});\n", language.code(), said.join(","))
}

pub fn write_look(folder: &Path, look: &Look, language: Language) -> io::Result<()> {
    replace(&folder.join("look.js"), &(look.script() + &words_script(language)))
}

pub fn write_icons(folder: &Path, chosen: &[Icon; 2]) -> io::Result<()> {
    replace(&folder.join("icons.js"), &icons::script(folder, chosen))
}

pub fn write_bests(folder: &Path, bests: Bests, golden: [bool; 4]) -> io::Result<()> {
    let times = bests.map(|best| best.map_or_else(|| "null".to_owned(), |time| time.to_string()));
    replace(&folder.join("bests.js"), &format!("bests([{}],{golden:?});\n", times.join(",")))
}

pub fn write_worst(folder: &Path, worst: Option<SlowSpot>) -> io::Result<()> {
    let spot = worst.map_or_else(|| "null".to_owned(), |spot| spot.script());
    replace(&folder.join("worst.js"), &format!("worst({spot});\n"))
}

pub fn write_level(folder: &Path, level: &Level) -> io::Result<()> {
    for (picture, section) in PICTURES.iter().zip(&level.sections) {
        replace_bytes(&folder.join(picture), &section.picture())?;
    }
    level.save(&folder.join(LEVEL))?;
    write_comparison(folder, level)
}

pub fn write_comparison(folder: &Path, level: &Level) -> io::Result<()> {
    replace(&folder.join(LEVEL_SCRIPT), &level_script(level))
}

pub fn run_file(folder: &Path, attempt: i64) -> PathBuf {
    folder.join(RUNS).join(format!("{attempt}.bin"))
}

pub fn ended_file(folder: &Path, number: u32) -> PathBuf {
    folder.join(ENDED).join(format!("{number}.bin"))
}

pub fn save_ended(folder: &Path, number: u32, run: &Level) -> io::Result<()> {
    fs::create_dir_all(folder.join(ENDED))?;
    run.save(&ended_file(folder, number))
}

pub fn keep_ended(from: &Path, folder: &Path, number: u32, attempt: i64) -> io::Result<()> {
    fs::create_dir_all(folder.join(RUNS))?;
    fs::rename(ended_file(from, number), run_file(folder, attempt))
}

pub fn saved_runs(folder: &Path) -> Vec<i64> {
    let files = fs::read_dir(folder.join(RUNS)).into_iter().flatten().flatten();
    files.filter_map(|file| file.path().file_stem()?.to_str()?.parse().ok()).collect()
}

pub fn save_run(folder: &Path, attempt: i64, run: &Level) -> io::Result<()> {
    fs::create_dir_all(folder.join(RUNS))?;
    run.save(&run_file(folder, attempt))
}

pub fn remove_level(folder: &Path) {
    for name in PICTURES.into_iter().chain([LEVEL, LEVEL_SCRIPT]) {
        drop(fs::remove_file(folder.join(name)));
    }
}

fn level_script(level: &Level) -> String {
    let sections: Vec<String> = level
        .sections
        .iter()
        .map(|section| {
            let steps = section.path.iter().filter_map(|step| step.mario.map(|(x, y)| format!("[{},{x},{y}]", step.time)));
            let path = steps.collect::<Vec<_>>().join(",");
            format!("{{\"width\":{},\"height\":{},\"path\":[{path}]}}", section.width, section.height)
        })
        .collect();
    format!("level({{\"key\":{},\"sections\":[{}]}});\n", level.key(), sections.join(","))
}

impl Overlay {
    pub fn create(folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        replace(&folder.join(PAGE_NAME), PAGE)?;
        Ok(Self { numbers: folder.join("counts.js"), progress: folder.join("progress.js"), shown: None })
    }

    pub fn show_progress(&self, progress: &Progress) {
        drop(replace(&self.progress, &progress.script()));
    }

    pub fn update(&mut self, counts: Counts) {
        if self.shown != Some(counts) && replace(&self.numbers, &script(&counts)).is_ok() {
            self.shown = Some(counts);
        }
    }
}
