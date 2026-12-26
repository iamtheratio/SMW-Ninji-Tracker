use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;

use crate::recording::{background, quiet};

const MARK: &str = "app:";
const NOT_A_DIALOG: &str = "^(?!#32770$).+";
const KNOWN: [(&str, &str); 7] = [
    ("mesen", "Mesen"),
    ("snes9x", "Snes9x"),
    ("retroarch", "RetroArch"),
    ("bsnes", "bsnes"),
    ("emuhawk", "BizHawk"),
    ("higan", "higan"),
    ("ares", "ares"),
];

fn title(program: &str) -> Option<&'static str> {
    let program = program.to_lowercase();
    KNOWN.iter().find(|(start, _)| program.starts_with(start)).map(|&(_, title)| title)
}

fn is_plain(program: &str) -> bool {
    program.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_. ".contains(letter))
}

pub fn program(source: &str) -> Option<&str> {
    source.strip_prefix(MARK).filter(|program| title(program).is_some() && is_plain(program))
}

pub fn label(source: &str) -> &str {
    program(source).and_then(title).unwrap_or(source)
}

pub fn played_on(source: &str) -> &str {
    match program(source).and_then(title) {
        Some(emulator) => emulator,
        None if source.to_lowercase().contains("virtual") => "Virtual Camera",
        None => "Capture Card",
    }
}

pub(crate) fn window_options(program: &str) -> Vec<OsString> {
    let name = program.replace('.', "[.]");
    let window = format!("gfxcapture=window_exe='(?i)^{name}[.]exe$':window_class='{NOT_A_DIALOG}'");
    let window = format!("{window}:capture_cursor=0:max_framerate=60:resize_mode=scale_aspect");
    let picture = format!("{window},hwdownload,format=bgra");
    ["-nostdin", "-fflags", "nobuffer", "-f", "lavfi", "-i", &picture].map(OsString::from).to_vec()
}

fn open_emulators(tasks: &str) -> Vec<String> {
    let programs = tasks.lines().filter_map(|line| line.strip_prefix('"')?.split_once('"')?.0.strip_suffix(".exe"));
    let mut found: Vec<String> = programs.map(|program| format!("{MARK}{program}")).collect();
    found.retain(|source| program(source).is_some());
    found.sort();
    found.dedup();
    found
}

pub fn emulators() -> io::Result<Vec<String>> {
    let tasks =
        background(Path::new("C:/Windows/System32/tasklist.exe")).args(["/fo", "csv", "/nh"]).stdin(Stdio::null()).output()?;
    Ok(open_emulators(&String::from_utf8_lossy(&tasks.stdout)))
}

pub fn can_capture(ffmpeg: &Path) -> bool {
    let help = quiet(ffmpeg).args(["-h", "filter=gfxcapture"]).stdin(Stdio::null()).output();
    help.is_ok_and(|help| String::from_utf8_lossy(&help.stdout).contains("window_exe"))
}

#[cfg(test)]
mod tests {
    use super::{label, open_emulators, played_on, program};

    #[test]
    fn lists_each_open_emulator_once() {
        let tasks = "\"Discord.exe\",\"1\",\"Console\"\r\n\"Mesen.exe\",\"2\",\"Console\"\r\n\"Mesen.exe\",\"3\",\"Console\"\r\n\"snes9x-x64.exe\",\"4\"\r\n";
        let found = open_emulators(tasks);
        assert_eq!(found, ["app:Mesen", "app:snes9x-x64"]);
        assert_eq!(found.iter().map(|source| label(source)).collect::<Vec<_>>(), ["Mesen", "Snes9x"]);
        assert_eq!(label("OBS Virtual Camera"), "OBS Virtual Camera");
    }

    #[test]
    fn an_attempt_knows_what_it_was_played_on() {
        let sources = ["Game Capture 4K60 Pro MK.2", "OBS Virtual Camera", "app:snes9x-x64"];
        assert_eq!(sources.map(played_on), ["Capture Card", "Virtual Camera", "Snes9x"]);
    }

    #[test]
    fn refuses_anything_but_an_emulator_name() {
        for source in ["Mesen", "app:notepad", "app:mesen'", "app:mesen,movie=x", "app:mesen:x", "app:"] {
            assert_eq!(program(source), None, "{source}");
        }
    }
}
