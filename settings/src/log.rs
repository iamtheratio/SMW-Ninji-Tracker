use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ninji_tracker::files::replace_bytes;

use crate::Window;
use crate::import::Import;
use crate::store::local_time;

const FOLDER: &str = "logs";
const NAME: &str = "log.txt";
const LARGEST: u64 = 1024 * 1024;
const SETTLED: Duration = Duration::from_secs(10);
const PEOPLE: &str = r"\users\";
const SEPARATORS: [char; 2] = ['\\', '/'];
const NAME_ENDS: [char; 4] = ['\\', '/', '"', '\n'];

#[derive(Clone)]
pub struct Log {
    file: PathBuf,
}

#[derive(Default)]
pub struct Noted {
    problems: [Option<String>; 3],
    level: Option<String>,
    status: Option<&'static str>,
    pending: Option<(&'static str, Instant)>,
}

fn without_user_names(text: &str) -> String {
    let plain = text.to_ascii_lowercase().replace('/', r"\");
    let (mut shown, mut from) = (String::new(), 0);
    while let Some(at) = plain[from..].find(PEOPLE) {
        let folder = from + at + PEOPLE.len();
        let name = text.len() - text[folder..].trim_start_matches(SEPARATORS).len();
        shown.push_str(&text[from..name]);
        shown.push_str("...");
        from = text[name..].find(NAME_ENDS).map_or(text.len(), |length| name + length);
    }
    shown + &text[from..]
}

fn forget_oldest(file: &Path) -> io::Result<()> {
    if fs::metadata(file).map_or(0, |details| details.len()) <= LARGEST {
        return Ok(());
    }
    let bytes = fs::read(file)?;
    let newer = &bytes[bytes.len() / 2..];
    let start = newer.iter().position(|&byte| byte == b'\n').map_or(0, |end| end + 1);
    replace_bytes(file, &newer[start..])
}

impl Log {
    pub fn new(folder: &Path) -> Self {
        Self { file: folder.with_file_name(FOLDER).join(NAME) }
    }

    pub fn take_over(&self, earlier: &Path) {
        if !self.file.exists() && earlier.join(NAME).is_file() {
            self.make_folder();
            drop(fs::rename(earlier.join(NAME), &self.file));
        }
    }

    fn make_folder(&self) {
        drop(self.file.parent().map(fs::create_dir_all));
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn write(&self, text: &str) {
        let text = without_user_names(text.trim_end()).replace('\n', "\n    ");
        let entry = format!("{}  {text}\n", local_time().unwrap_or_default());
        self.make_folder();
        drop(forget_oldest(&self.file));
        let opened = OpenOptions::new().create(true).append(true).open(&self.file);
        drop(opened.and_then(|mut file| file.write_all(entry.as_bytes())));
    }

    pub fn take_in(&self, name: &str, details: &Path, otherwise: &str) {
        let text = fs::read_to_string(details).unwrap_or_else(|_| otherwise.to_owned());
        self.write(&format!("{name}\n{text}"));
        drop(fs::remove_file(details));
    }
}

impl Window {
    fn tracking(&self) -> &'static str {
        match self.report.map(|report| report.status) {
            _ if self.ffmpeg.is_none() => "FFmpeg Is Missing",
            Some(status) => status.text(),
            None => "Not Running",
        }
    }

    pub fn note_changes(&mut self) {
        self.import.iter_mut().for_each(Import::receive);
        let level = self.current_level().map(|level| format!("Level: Season {:02}, Level {:02}", level.season, level.number));
        if self.noted.level != level {
            level.iter().for_each(|level| self.log.write(level));
            self.noted.level = level;
        }
        let [first, second] = self.watch.problems();
        let problems = [self.problem.clone(), first, second];
        for (problem, before) in problems.iter().zip(&self.noted.problems) {
            if let Some(problem) = problem.as_ref().filter(|_| problem != before) {
                self.log.write(&format!("Problem: {problem}"));
            }
        }
        self.noted.problems = problems;
        let status = self.tracking();
        let since = self.noted.pending.filter(|&(pending, _)| pending == status).map_or_else(Instant::now, |(_, since)| since);
        self.noted.pending = Some((status, since));
        if self.noted.status != Some(status) && since.elapsed() >= SETTLED {
            self.noted.status = Some(status);
            self.log.write(&format!("Live tracking: {status}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_folder(name: &str) -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn user_names_are_left_out() {
        for (text, shown) in [
            (r"Folder: C:\Users\Some One\Videos\a.mkv", r"Folder: C:\Users\...\Videos\a.mkv"),
            ("c:/users/someone/a and D:/Users/other/b", "c:/users/.../a and D:/Users/.../b"),
            (r#""C:\\Users\\someone\\a" é"#, r#""C:\\Users\\...\\a" é"#),
            ("C:\\Users\\someone\nnext", "C:\\Users\\...\nnext"),
            (r"F:\Videos\a.mkv", r"F:\Videos\a.mkv"),
        ] {
            assert_eq!(without_user_names(text), shown);
        }
    }

    #[test]
    fn entries_are_dated_and_details_are_taken_in() {
        let folder = empty_folder("log-test");
        let log = Log::new(&folder.join("data"));
        log.write("first");
        let details = folder.join("details.txt");
        fs::write(&details, "one\ntwo\n").unwrap();
        log.take_in("Watch", &details, "nothing");
        log.take_in("Watch", &details, "nothing");
        let text = fs::read_to_string(log.file()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].len() == 26 && lines[0].starts_with("20") && lines[0].ends_with("  first"), "{text}");
        assert_eq!((lines[2], lines[3], lines[5], lines.len()), ("    one", "    two", "    nothing", 6));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_oldest_entries_go_when_the_log_is_full() {
        let folder = empty_folder("full-log-test");
        let log = Log::new(&folder.join("data"));
        log.make_folder();
        let lines: String = (0..70_000).map(|number| format!("entry number {number}\n")).collect();
        fs::write(log.file(), &lines).unwrap();
        assert!(lines.len() as u64 > LARGEST);
        log.write("newest");
        let text = fs::read_to_string(log.file()).unwrap();
        assert!(text.len() < lines.len() * 6 / 10 && text.starts_with("entry number ") && text.ends_with("  newest\n"));
        assert!(text.contains("entry number 69999\n") && !text.contains("entry number 5\n"));
        fs::remove_dir_all(folder).unwrap();
    }
}
