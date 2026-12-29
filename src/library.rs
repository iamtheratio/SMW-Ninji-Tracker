use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::recording::{ANY_DECODER, quiet, video_options};

const DEEPEST: usize = 4;
const MOST_FILES: usize = 20_000;
const MOST_NAMED: usize = 4;
const MOST_MEASURED: usize = 12;
const LONGEST_RECORDING: i64 = 24 * 60 * 60;
const SLACK: i64 = 5;
const CLOCKS_APART: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub unix: i64,
    pub minutes_behind_utc: i32,
}

pub struct Video {
    path: PathBuf,
    named: Option<i64>,
    saved: i64,
}

pub fn days(year: i64, month: i64, day: i64) -> i64 {
    let shifted = if month > 2 { year } else { year - 1 };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    shifted * 365 + shifted / 4 - shifted / 100 + shifted / 400 + day_of_year - 719_468
}

fn time_in_name(name: &str) -> Option<i64> {
    let digits: Vec<i64> = name.chars().filter_map(|letter| letter.to_digit(10)).map(i64::from).collect();
    let number = |part: &[i64]| part.iter().fold(0, |sum, digit| sum * 10 + digit);
    digits.windows(14).find_map(|stamp| {
        let year = number(&stamp[..4]);
        let [month, day, hour, minute, second] = [4, 6, 8, 10, 12].map(|start| number(&stamp[start..start + 2]));
        let is_date = (2000..2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day);
        let is_time = hour < 24 && minute < 60 && second < 60;
        (is_date && is_time).then(|| days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
    })
}

fn unix(time: io::Result<SystemTime>) -> Option<i64> {
    i64::try_from(time.ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

pub fn named_time(video: &Path) -> Option<i64> {
    time_in_name(&video.file_stem()?.to_string_lossy())
}

fn collect(folder: &Path, depth: usize, videos: &mut Vec<Video>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth < DEEPEST {
            collect(&path, depth + 1, videos);
        }
        let is_video = path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("mkv") || kind.eq_ignore_ascii_case("mp4"));
        if !kind.is_file() || !is_video || videos.len() >= MOST_FILES {
            continue;
        }
        if let Some(saved) = entry.metadata().ok().and_then(|details| unix(details.modified())) {
            let named = named_time(&path);
            videos.push(Video { path, named, saved });
        }
    }
}

fn read_length(report: &str) -> Option<i64> {
    let (_, rest) = report.split_once("Duration: ")?;
    let mut parts = rest.split(',').next()?.split('.').next()?.split(':').map(|part| part.parse::<i64>().ok());
    Some(parts.next()?? * 3600 + parts.next()?? * 60 + parts.next()??)
}

fn length(ffmpeg: &Path, video: &Path) -> Option<i64> {
    let output = quiet(ffmpeg).args(video_options(video, ANY_DECODER).ok()?).stdin(Stdio::null()).output().ok()?;
    read_length(&String::from_utf8_lossy(&output.stderr))
}

pub fn seconds_long(ffmpeg: &Path, video: &Path) -> Option<u32> {
    length(ffmpeg, video).and_then(|seconds| u32::try_from(seconds).ok())
}

pub fn saved_at(video: &Path) -> Option<i64> {
    unix(fs::metadata(video).ok()?.modified())
}

pub fn videos_in(folder: &Path) -> io::Result<Vec<Video>> {
    fs::read_dir(folder)?;
    let mut videos = Vec::new();
    collect(folder, 0, &mut videos);
    Ok(videos)
}

pub fn recordings_of(ffmpeg: &Path, videos: Vec<Video>, moment: Moment) -> impl Iterator<Item = (PathBuf, u32)> {
    let local = moment.unix - i64::from(moment.minutes_behind_utc) * 60;
    let since = |start: i64| u32::try_from(local - start).ok().filter(|&since| i64::from(since) < LONGEST_RECORDING);
    let mut named: Vec<(PathBuf, u32)> =
        videos.iter().filter_map(|video| Some((video.path.clone(), since(video.named?)?))).collect();
    named.sort_by_key(|&(_, since)| since);
    let mut later: Vec<Video> = videos.into_iter().filter(|video| video.saved + SLACK >= moment.unix).collect();
    later.sort_by_key(|video| video.saved);
    let measured = later.into_iter().take(MOST_MEASURED).filter_map(move |video| {
        let start = video.saved - length(ffmpeg, &video.path)?;
        Some((video.path, u32::try_from(moment.unix - start).ok()?))
    });
    let covers = |&(ref video, since): &(PathBuf, u32)| {
        length(ffmpeg, video).is_none_or(|length| i64::from(since) <= length + CLOCKS_APART)
    };
    let mut tried: Vec<(PathBuf, u32)> = Vec::new();
    named.into_iter().filter(covers).take(MOST_NAMED).chain(measured).filter(move |(video, since)| {
        let is_new = !tried.iter().any(|(before, at)| before == video && i64::from(at.abs_diff(*since)) <= SLACK);
        tried.push((video.clone(), *since));
        is_new
    })
}

#[cfg(test)]
mod tests {
    use super::{read_length, time_in_name};

    #[test]
    fn reads_the_start_from_a_recording_name() {
        let start = Some(1_798_286_400);
        for name in ["2026-12-26 12-00-00", "Replay_2026-12-26_12-00-00", "20261226120000", "4K 2026-12-26 12-00-00"] {
            assert_eq!(time_in_name(name), start, "{name}");
        }
        for name in ["", "my best run", "2026-13-40 12-00-00", "2026-12-26"] {
            assert_eq!(time_in_name(name), None, "{name}");
        }
    }

    #[test]
    fn reads_how_long_a_recording_is() {
        assert_eq!(read_length("  Duration: 01:02:32.03, start: 0.0"), Some(3752));
        assert_eq!(read_length("  Duration: N/A, start: 0.0"), None);
    }
}
