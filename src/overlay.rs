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
pub const ENDED: &str = "ended";
const PAGES: &str = "overlay";
const RUNS: &str = "runs";
const LEVELS: &str = "levels";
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

pub fn pages(data: &Path) -> PathBuf {
    data.with_file_name(PAGES)
}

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
    replace(&pages(folder).join("look.js"), &(look.script() + &words_script(language)))
}

pub fn write_icons(folder: &Path, chosen: &[Icon; 2]) -> io::Result<()> {
    replace(&pages(folder).join("icons.js"), &icons::script(folder, chosen))
}

pub fn write_bests(folder: &Path, bests: Bests, golden: [bool; 4]) -> io::Result<()> {
    let times = bests.map(|best| best.map_or_else(|| "null".to_owned(), |time| time.to_string()));
    replace(&pages(folder).join("bests.js"), &format!("bests([{}],{golden:?});\n", times.join(",")))
}

pub fn write_worst(folder: &Path, worst: Option<SlowSpot>) -> io::Result<()> {
    let spot = worst.map_or_else(|| "null".to_owned(), |spot| spot.script());
    replace(&pages(folder).join("worst.js"), &format!("worst({spot});\n"))
}

pub fn write_pictures(folder: &Path, level: &Level) -> io::Result<()> {
    PICTURES
        .iter()
        .zip(&level.sections)
        .try_for_each(|(picture, section)| replace_bytes(&pages(folder).join(picture), &section.picture()))
}

pub fn write_level(folder: &Path, level: &Level) -> io::Result<()> {
    fs::create_dir_all(pages(folder))?;
    write_pictures(folder, level)?;
    level.save(&folder.join(LEVEL))?;
    write_comparison(folder, level)
}

pub fn write_comparison(folder: &Path, level: &Level) -> io::Result<()> {
    replace(&pages(folder).join(LEVEL_SCRIPT), &level_script(level))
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
    drop(fs::remove_file(folder.join(LEVEL)));
    for name in PICTURES.into_iter().chain([LEVEL_SCRIPT]) {
        drop(fs::remove_file(pages(folder).join(name)));
    }
}

pub fn level_file(folder: &Path, level: i64) -> PathBuf {
    folder.join(LEVELS).join(format!("{level}.bin"))
}

fn session_file(folder: &Path, level: i64) -> PathBuf {
    folder.join(LEVELS).join(format!("{level}-{SESSION}"))
}

pub fn put_away(folder: &Path, level: i64) -> io::Result<()> {
    fs::create_dir_all(folder.join(LEVELS))?;
    for (name, kept) in [(LEVEL, level_file(folder, level)), (SESSION, session_file(folder, level))] {
        if folder.join(name).is_file() {
            fs::rename(folder.join(name), kept)?;
        }
    }
    remove_level(folder);
    Ok(())
}

pub fn bring_back(folder: &Path, level: i64) -> io::Result<()> {
    let session = session_file(folder, level);
    if session.is_file() {
        fs::rename(session, folder.join(SESSION))?;
    }
    let kept = level_file(folder, level);
    let Some(map) = Level::load(&kept) else { return Ok(()) };
    write_level(folder, &map)?;
    fs::remove_file(kept)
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
        let pages = pages(folder);
        fs::create_dir_all(folder)?;
        fs::create_dir_all(&pages)?;
        replace(&pages.join(PAGE_NAME), PAGE)?;
        Ok(Self { numbers: pages.join("counts.js"), progress: pages.join("progress.js"), shown: None })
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
