use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ninji_tracker::overlay::pages;

use crate::log::Log;

const DATA: &str = "data";
const ATTEMPTS: &str = "attempts.db";
const MOVED: [&str; 18] = [
    "settings.txt",
    "settings.old",
    "session.txt",
    "session.old",
    "level.bin",
    "timer-place.txt",
    "compare-log.txt",
    "levels",
    "runs",
    "ended",
    "icons",
    "watch",
    "import",
    "attempts-before-levels.db",
    "attempts.db-shm",
    "attempts.db-wal",
    "attempts.db-journal",
    ATTEMPTS,
];

pub fn data(home: &Path) -> PathBuf {
    home.join(DATA)
}

fn move_all(from: &Path, to: &Path, moved: &mut Vec<&str>) -> io::Result<()> {
    for name in MOVED {
        if from.join(name).exists() && !to.join(name).exists() {
            fs::rename(from.join(name), to.join(name))?;
            moved.push(name);
        }
    }
    Ok(())
}

pub fn settle(home: &Path) -> PathBuf {
    let folder = data(home);
    let overlay = pages(&folder);
    let log = Log::new(&folder);
    let mut moved = Vec::new();
    let made = fs::create_dir_all(&overlay).and_then(|()| fs::create_dir_all(&folder));
    let settled =
        made.and_then(|()| if folder.join(ATTEMPTS).exists() { Ok(()) } else { move_all(&overlay, &folder, &mut moved) });
    log.take_over(&overlay);
    if let Err(error) = settled {
        for name in moved.into_iter().rev() {
            drop(fs::rename(folder.join(name), overlay.join(name)));
        }
        log.write(&format!("Files stay in the overlay folder: {error}"));
        return overlay;
    }
    if !moved.is_empty() {
        log.write(&format!("Moved to the data folder: {}", moved.join(", ")));
    }
    folder
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    const KEPT: [&str; 4] = ["settings.txt", "session.txt", "runs/7.bin", ATTEMPTS];

    fn older_home(name: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        drop(fs::remove_dir_all(&home));
        fs::create_dir_all(home.join("overlay/runs")).unwrap();
        for name in KEPT.into_iter().chain(["overlay.html", "look.js", "log.txt"]) {
            fs::write(home.join("overlay").join(name), name).unwrap();
        }
        home
    }

    fn read(home: &Path, folder: &str, name: &str) -> Option<String> {
        fs::read_to_string(home.join(folder).join(name)).ok()
    }

    fn all_are_only_in(home: &Path, folder: &str, other: &str) -> bool {
        KEPT.iter().all(|name| read(home, folder, name).as_deref() == Some(name) && read(home, other, name).is_none())
    }

    #[test]
    fn older_files_move_once_and_the_overlay_stays() {
        let home = older_home("move-test");
        assert_eq!(settle(&home), home.join("data"));
        assert!(all_are_only_in(&home, "data", "overlay"));
        assert!(read(&home, "overlay", "overlay.html").is_some() && read(&home, "overlay", "look.js").is_some());
        assert!(read(&home, "logs", "log.txt").unwrap().starts_with("log.txt"));
        assert!(read(&home, "overlay", "log.txt").is_none());
        for name in [ATTEMPTS, "session.txt"] {
            fs::write(home.join("overlay").join(name), "other").unwrap();
        }
        assert_eq!(settle(&home), home.join("data"));
        for name in [ATTEMPTS, "session.txt"] {
            assert_eq!(read(&home, "data", name).as_deref(), Some(name));
            assert_eq!(read(&home, "overlay", name).as_deref(), Some("other"));
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_move_that_was_cut_short_is_finished() {
        let home = older_home("cut-move-test");
        fs::create_dir_all(home.join("data")).unwrap();
        fs::rename(home.join("overlay/runs"), home.join("data/runs")).unwrap();
        assert_eq!(settle(&home), home.join("data"));
        assert!(all_are_only_in(&home, "data", "overlay"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn everything_goes_back_when_a_file_is_in_use() {
        let home = older_home("held-move-test");
        let held = File::options().read(true).share_mode(1).open(home.join("overlay").join(ATTEMPTS)).unwrap();
        assert_eq!(settle(&home), home.join("overlay"));
        assert!(all_are_only_in(&home, "overlay", "data"));
        drop(held);
        assert_eq!(settle(&home), home.join("data"));
        assert!(all_are_only_in(&home, "data", "overlay"));
        fs::remove_dir_all(home).unwrap();
    }
}
