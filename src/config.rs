use std::io;
use std::path::{Path, PathBuf};

use crate::area::Area;
use crate::attempts::Outcome;
use crate::bests::{self, Bests, GameBests, Origin};
use crate::files::{numbers, read_or_set_aside, replace};
use crate::language::Language;
use crate::look::Look;

const LARGEST_FILE: u64 = 64 * 1024;
const BEST_NAMES: [&str; 4] = ["part-one-pb", "part-two-pb", "sum-of-best-pb", "full-run-pb"];
const LEVEL_NAMES: [&str; 8] =
    ["compare", "personal-best", "game-bests", "pb-from", "pb-since", "typed-at", "old-game-bests", "watch-from"];
const WATCHED_NAMES: [&str; 2] = ["watch-1", "watch-2"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Against {
    #[default]
    Recording,
    LatestBest,
    Attempt(i64),
}

impl Against {
    fn write(self) -> String {
        match self {
            Self::Recording => "recording".to_owned(),
            Self::LatestBest => "latest-pb".to_owned(),
            Self::Attempt(id) => id.to_string(),
        }
    }

    fn read(text: &str) -> Self {
        match text {
            "latest-pb" => Self::LatestBest,
            _ => text.parse().map_or(Self::Recording, Self::Attempt),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    pub is_recording: bool,
    pub listed: Option<Outcome>,
    pub attempt: Option<i64>,
    pub file: Option<PathBuf>,
}

impl Watched {
    fn write(&self) -> String {
        let kind = if self.is_recording { "recording" } else { "attempt" };
        let listed = match self.listed {
            None => "all",
            Some(Outcome::Finished) => "finishes",
            Some(Outcome::Failed) => "deaths",
        };
        let attempt = self.attempt.map(|attempt| attempt.to_string()).unwrap_or_default();
        let file = self.file.as_deref().and_then(Path::to_str).unwrap_or_default();
        format!("{kind},{listed},{attempt},{file}")
    }

    fn read(text: &str) -> Option<Self> {
        let mut parts = text.splitn(4, ',');
        let is_recording = parts.next()? == "recording";
        let listed = match parts.next()? {
            "finishes" => Some(Outcome::Finished),
            "deaths" => Some(Outcome::Failed),
            _ => None,
        };
        let attempt = parts.next()?.parse().ok();
        let file = parts.next().filter(|file| !file.is_empty()).map(PathBuf::from);
        Some(Self { is_recording, listed, attempt, file })
    }
}

pub const LONGEST_IGNORED: u32 = 3000;
pub const PLAYBACK_SPEEDS: [u32; 5] = [25, 50, 75, 100, 200];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub language: Option<Language>,
    pub camera: String,
    pub area: Option<Area>,
    pub ffmpeg: Option<PathBuf>,
    pub personal_best: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
    pub against: Against,
    pub bests: Bests,
    pub game_bests: Option<GameBests>,
    pub bests_from: Option<Origin>,
    pub bests_since: i64,
    pub level: Option<i64>,
    pub typed_at: [i64; 4],
    pub old_game_bests: Option<GameBests>,
    pub look: Look,
    pub shortest_attempt: u32,
    pub playback_speed: u32,
    pub watched: Option<[Watched; 2]>,
    pub watch_from: (usize, i32),
    pub set_up: bool,
    pub regenerate_map: bool,
}

pub fn read_time(text: &str) -> Option<u32> {
    let (seconds, part) = text.trim().split_once('.').unwrap_or((text.trim(), "0"));
    let plain =
        |digits: &str, longest| (1..=longest).contains(&digits.len()) && digits.bytes().all(|digit| digit.is_ascii_digit());
    if !plain(seconds, 3) || !plain(part, 2) {
        return None;
    }
    let hundredths: u32 = format!("{part:0<2}").parse().ok()?;
    Some(seconds.parse::<u32>().ok()? * 100 + hundredths).filter(|&time| time > 0)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: None,
            camera: String::new(),
            area: None,
            ffmpeg: None,
            personal_best: None,
            recordings: None,
            against: Against::default(),
            bests: [None; 4],
            game_bests: None,
            bests_from: None,
            bests_since: 0,
            level: None,
            typed_at: [0; 4],
            old_game_bests: None,
            look: Look::default(),
            shortest_attempt: 200,
            playback_speed: 100,
            watched: None,
            watch_from: (0, 0),
            set_up: false,
            regenerate_map: false,
        }
    }
}

impl Config {
    pub fn load(file: &Path) -> io::Result<Self> {
        read_or_set_aside(file, LARGEST_FILE).map(|text| Self::read(&text))
    }

    pub fn read(text: &str) -> Self {
        let mut config = Self::default();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match name {
                "language" => config.language = Language::from_code(value),
                "camera" => config.camera = value.to_owned(),
                "game-area" => config.area = Area::parse(value),
                "game-bests" => config.game_bests = bests::parse(value),
                "pb-from" => config.bests_from = Origin::from_code(value),
                "pb-since" => config.bests_since = value.parse().unwrap_or_default(),
                "level" => config.level = value.parse().ok(),
                "typed-at" => config.typed_at = numbers(value).unwrap_or_default(),
                "old-game-bests" => config.old_game_bests = bests::parse(value),
                "compare" => config.against = Against::read(value),
                "shortest-attempt" => {
                    config.shortest_attempt = value.parse().unwrap_or(config.shortest_attempt).min(LONGEST_IGNORED);
                }
                "playback-speed" => {
                    let speed = value.parse().ok().filter(|speed| PLAYBACK_SPEEDS.contains(speed));
                    config.playback_speed = speed.unwrap_or(config.playback_speed);
                }
                "watch-from" => {
                    let place = value.split_once(',').and_then(|(section, screen)| section.parse().ok().zip(screen.parse().ok()));
                    config.watch_from = place.unwrap_or_default();
                }
                "set-up" => config.set_up = value == "yes",
                "regenerate-map" => config.regenerate_map = value == "yes",
                "ffmpeg" => config.ffmpeg = Some(PathBuf::from(value)),
                "recordings" => config.recordings = Some(PathBuf::from(value)),
                "personal-best" => config.personal_best = Some(PathBuf::from(value)),
                _ => {
                    if let Some(index) = WATCHED_NAMES.iter().position(|&side| side == name) {
                        config.watched.get_or_insert_default()[index] = Watched::read(value).unwrap_or_default();
                    } else if let Some(index) = BEST_NAMES.iter().position(|&best| best == name) {
                        config.bests[index] = value.parse().ok();
                    } else {
                        let _ = config.look.set(name, value);
                    }
                }
            }
        }
        config
    }

    pub fn write(&self) -> String {
        let mut text = format!(
            "camera={}\nshortest-attempt={}\nplayback-speed={}\nset-up={}\ncompare={}\n",
            self.camera,
            self.shortest_attempt,
            self.playback_speed,
            if self.set_up { "yes" } else { "no" },
            self.against.write()
        );
        for (name, path) in [("ffmpeg", &self.ffmpeg), ("personal-best", &self.personal_best), ("recordings", &self.recordings)] {
            if let Some(path) = path.as_deref().and_then(Path::to_str) {
                text += &format!("{name}={path}\n");
            }
        }
        if let Some(language) = self.language {
            text += &format!("language={}\n", language.code());
        }
        for (name, side) in WATCHED_NAMES.iter().zip(self.watched.iter().flatten()) {
            text += &format!("{name}={}\n", side.write());
        }
        if self.watch_from != (0, 0) {
            text += &format!("watch-from={},{}\n", self.watch_from.0, self.watch_from.1);
        }
        if self.regenerate_map {
            text += "regenerate-map=yes\n";
        }
        if let Some(area) = self.area {
            text += &format!("game-area={}\n", area.write());
        }
        if let Some(times) = self.game_bests {
            text += &format!("game-bests={}\n", bests::write(times));
        }
        if let Some(origin) = self.bests_from {
            text += &format!("pb-from={}\n", origin.code());
        }
        if self.bests_since != 0 {
            text += &format!("pb-since={}\n", self.bests_since);
        }
        if let Some(level) = self.level {
            text += &format!("level={level}\n");
        }
        if self.typed_at != [0; 4] {
            text += &format!("typed-at={}\n", self.typed_at.map(|attempt| attempt.to_string()).join(","));
        }
        if let Some(times) = self.old_game_bests {
            text += &format!("old-game-bests={}\n", bests::write(times));
        }
        for (name, best) in BEST_NAMES.iter().zip(self.bests) {
            if let Some(time) = best {
                text += &format!("{name}={time}\n");
            }
        }
        text + &self.look.lines()
    }

    pub fn level_lines(&self) -> String {
        lines_where(&self.write(), is_of_level)
    }

    pub fn take_level(&mut self, level: i64, lines: &str) {
        let shared = lines_where(&self.write(), |line| !is_of_level(line));
        *self = Self { level: Some(level), regenerate_map: false, ..Self::read(&(shared + &lines_where(lines, is_of_level))) };
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        replace(file, &self.write())
    }
}

fn lines_where(text: &str, wanted: impl Fn(&str) -> bool) -> String {
    text.lines().filter(|line| wanted(line)).map(|line| format!("{line}\n")).collect()
}

fn is_of_level(line: &str) -> bool {
    let name = line.split_once('=').map_or(line, |(name, _)| name);
    LEVEL_NAMES.contains(&name) || BEST_NAMES.contains(&name) || WATCHED_NAMES.contains(&name)
}

fn package_folders() -> Vec<PathBuf> {
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    let packages = home.join(["AppData", "Local", "Microsoft", "WinGet", "Packages"].iter().collect::<PathBuf>());
    let inside = |folder: PathBuf| folder.read_dir().into_iter().flatten().flatten().map(|entry| entry.path());
    let ffmpeg = inside(packages).filter(|path| path.to_string_lossy().contains("FFmpeg"));
    ffmpeg.flat_map(inside).map(|version| version.join("bin")).collect()
}

pub fn find_ffmpeg(chosen: Option<&Path>, beside: &Path) -> Option<PathBuf> {
    let is_ffmpeg = |path: &Path| {
        let named = path.file_stem().is_some_and(|name| name.eq_ignore_ascii_case("ffmpeg"));
        named && path.is_absolute() && path.is_file()
    };
    if let Some(path) = chosen.filter(|path| is_ffmpeg(path)) {
        return Some(path.to_path_buf());
    }
    let searched = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::iter::once(beside.to_path_buf()).chain(std::env::split_paths(&searched)).chain(package_folders());
    folders.map(|folder| folder.join("ffmpeg.exe")).find(|path| is_ffmpeg(path))
}
