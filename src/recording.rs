use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use crate::area::Area;
use crate::emulator::{self, window_options};
use crate::timeline::FRAMES_PER_SECOND;
use crate::timer::{FRAME_BYTES, HEIGHT, Place, WIDTH};

pub struct Frame {
    pub color: Vec<u8>,
    pub gray: Vec<u8>,
}

impl Default for Frame {
    fn default() -> Self {
        Self { color: vec![0; FRAME_BYTES * 3], gray: vec![0; FRAME_BYTES] }
    }
}

const BELOW_NORMAL_PRIORITY: u32 = 0x4000;
const IDLE_PRIORITY: u32 = 0x40;

fn hidden(program: &Path, priority: u32) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(priority | NO_WINDOW);
    }
    command
}

pub fn background(program: &Path) -> Command {
    hidden(program, BELOW_NORMAL_PRIORITY)
}

pub fn unhurried(program: &Path) -> Command {
    hidden(program, IDLE_PRIORITY)
}

pub(crate) fn quiet(ffmpeg: &Path) -> Command {
    let mut command = background(ffmpeg);
    command.arg("-hide_banner");
    command
}

fn camera_names(report: &str) -> Vec<String> {
    let named = report.lines().filter_map(|line| line.trim_end().strip_suffix("\" (video)"));
    let names = named.filter_map(|line| line.split_once('"')).map(|(_, name)| name.to_owned());
    names.filter(|name| camera_options(name).is_ok()).collect()
}

pub fn cameras(ffmpeg: &Path) -> io::Result<Vec<String>> {
    let listing = ["-nostdin", "-list_devices", "true", "-f", "dshow", "-i", "dummy"];
    let output = quiet(ffmpeg).args(listing).stdin(Stdio::null()).output()?;
    Ok(camera_names(&String::from_utf8_lossy(&output.stderr)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Live(String),
    Video(PathBuf),
}

pub(crate) fn file_address(path: &Path) -> OsString {
    let mut address = OsString::from("file:");
    address.push(path);
    address
}

fn seek_to(frame: u32) -> String {
    format!("{:.6}", (f64::from(frame) - EARLY).max(0.0) / f64::from(FRAMES_PER_SECOND))
}

pub(crate) fn video_options(path: &Path, decoder: &str) -> io::Result<Vec<OsString>> {
    let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
    let format = match kind.to_str() {
        Some("mkv") => "matroska",
        Some("mp4") => "mov",
        _ => return Err(io::Error::other("Pick an MKV or MP4 recording")),
    };
    let options = ["-nostdin", "-hwaccel", decoder, "-protocol_whitelist", "file", "-f", format, "-i"];
    Ok(options.into_iter().map(OsString::from).chain([file_address(path)]).collect())
}

pub(crate) fn live_options(name: &str) -> io::Result<Vec<OsString>> {
    emulator::program(name).map_or_else(|| camera_options(name), |program| Ok(window_options(program)))
}

fn camera_options(name: &str) -> io::Result<Vec<OsString>> {
    if name.is_empty() || name.contains([':', '"']) || name.chars().any(char::is_control) {
        return Err(io::Error::other("That camera name is not allowed"));
    }
    let device = format!("video={name}");
    let options = ["-nostdin", "-fflags", "nobuffer", "-rtbufsize", "64M", "-f", "dshow", "-i", &device];
    Ok(options.into_iter().map(OsString::from).collect())
}

const FRAMES_AHEAD: usize = 2;
pub(crate) const ANY_DECODER: &str = "auto";
const EARLY: f64 = 0.25;
const QUICK_TO_START: &str = "none";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Frame,
    Nothing,
    End,
}

pub struct Follower {
    child: Child,
    filled: Receiver<Vec<u8>>,
    spare: Sender<Vec<u8>>,
}

fn read_frames(mut video: ChildStdout, spare: &Receiver<Vec<u8>>, filled: &Sender<Vec<u8>>) {
    while let Ok(mut color) = spare.recv() {
        if video.read_exact(&mut color).is_err() || filled.send(color).is_err() {
            return;
        }
    }
}

impl Follower {
    pub fn start(ffmpeg: &Path, source: &Source, area: Option<Area>) -> io::Result<Self> {
        let input_options = match source {
            Source::Live(name) => live_options(name)?,
            Source::Video(path) => video_options(path, ANY_DECODER)?,
        };
        Self::read(background(ffmpeg), input_options, &area.map(|area| area.crop()).unwrap_or_default())
    }

    pub fn start_steady(ffmpeg: &Path, video: &Path, part: Option<(u32, u32)>) -> io::Result<Self> {
        let mut options = Vec::new();
        if let Some((from, seconds)) = part {
            options.extend(["-ss".to_owned(), from.to_string(), "-t".to_owned(), seconds.to_string()].map(OsString::from));
        }
        options.extend(video_options(video, if part.is_some() { QUICK_TO_START } else { ANY_DECODER })?);
        Self::read(background(ffmpeg), options, &format!("fps={FRAMES_PER_SECOND},"))
    }

    fn start_part(ffmpeg: &Path, video: &Path, flags: &[&str], first: &str) -> io::Result<Self> {
        let options = flags.iter().map(OsString::from).chain(video_options(video, QUICK_TO_START)?).collect();
        Self::read(unhurried(ffmpeg), options, first)
    }

    pub fn start_at(ffmpeg: &Path, video: &Path, from: u32) -> io::Result<Self> {
        let flags = ["-filter_threads", "1", "-ss", &from.to_string(), "-threads", "2"];
        Self::start_part(ffmpeg, video, &flags, &format!("fps={FRAMES_PER_SECOND}:start_time=0,"))
    }

    pub fn start_keyframes(ffmpeg: &Path, video: &Path, from: u32, seconds: u32) -> io::Result<Self> {
        let flags = ["-ss", &from.to_string(), "-skip_frame", "nokey"];
        Self::start_part(ffmpeg, video, &flags, &format!("trim=end={seconds},"))
    }

    pub fn start_between(ffmpeg: &Path, video: &Path, from: u32, seconds: u32) -> io::Result<Self> {
        let first = format!("trim=end={seconds},fps={FRAMES_PER_SECOND}:start_time=0,");
        Self::start_part(ffmpeg, video, &["-ss", &from.to_string()], &first)
    }

    fn read(mut command: Command, input_options: Vec<OsString>, first: &str) -> io::Result<Self> {
        let fit = format!("scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease:flags=area");
        let scale = format!("{first}{fit},pad={WIDTH}:{HEIGHT}:-1:-1,setsar=1");
        let mut child = command
            .args(["-hide_banner", "-v", "error"])
            .args(input_options)
            .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &scale, "-fps_mode", "passthrough"])
            .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let video = child.stdout.take().ok_or_else(|| io::Error::other("FFmpeg did not open its pipe"))?;
        let ((spare, empty), (full, filled)) = (mpsc::channel(), mpsc::channel());
        for _ in 0..FRAMES_AHEAD {
            let _ = spare.send(vec![0; FRAME_BYTES * 3]);
        }
        thread::spawn(move || read_frames(video, &empty, &full));
        Ok(Self { child, filled, spare })
    }

    pub fn next_frame(&mut self, frame: &mut Frame) -> bool {
        self.filled.recv().is_ok_and(|color| self.accept(color, frame))
    }

    pub fn wait_for_frame(&mut self, frame: &mut Frame, longest: Duration) -> Arrival {
        match self.filled.recv_timeout(longest) {
            Ok(color) => {
                self.accept(color, frame);
                Arrival::Frame
            }
            Err(RecvTimeoutError::Timeout) => Arrival::Nothing,
            Err(RecvTimeoutError::Disconnected) => Arrival::End,
        }
    }

    fn accept(&self, color: Vec<u8>, frame: &mut Frame) -> bool {
        let _ = self.spare.send(std::mem::replace(&mut frame.color, color));
        for (gray, &[red, green, blue]) in frame.gray.iter_mut().zip(frame.color.as_chunks::<3>().0) {
            *gray = ((u32::from(red) * 77 + u32::from(green) * 150 + u32::from(blue) * 29) >> 8) as u8;
        }
        true
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

pub const FOOTAGE: [usize; 2] = [960, 720];
const FOOTAGE_AHEAD: usize = 6;
const SHARPER: usize = 2;
const SMALLEST_CROP: f32 = 32.0;
const GAME: [f32; 2] = [256.0, 224.0];

fn game_crop(place: Place) -> String {
    let side = |start: f32, length: f32, most: usize| {
        let most = (most * SHARPER) as f32;
        let from = (start * SHARPER as f32).clamp(0.0, most - SMALLEST_CROP);
        let to = ((start + length) * SHARPER as f32).clamp(from + SMALLEST_CROP, most);
        (from.round() as u32, (to - from).round() as u32)
    };
    let (left, wide) = side(place.left, place.wide * GAME[0], WIDTH);
    let (top, tall) = side(place.top, place.tall * GAME[1], HEIGHT);
    format!("crop={wide}:{tall}:{left}:{top}")
}

pub struct Footage {
    child: Child,
    frames: Receiver<(u32, Vec<u8>)>,
}

impl Footage {
    pub fn start(ffmpeg: &Path, video: &Path, place: Place, from: u32, step: u32) -> io::Result<Self> {
        let (wide, tall) = (WIDTH * SHARPER, HEIGHT * SHARPER);
        let fit = format!("scale={wide}:{tall}:force_original_aspect_ratio=decrease,pad={wide}:{tall}:-1:-1");
        let [shown_wide, shown_tall] = FOOTAGE;
        let crop = game_crop(place);
        let filter = format!("fps={FRAMES_PER_SECOND}/{step},{fit},{crop},scale={shown_wide}:{shown_tall},setsar=1");
        let mut child = quiet(ffmpeg)
            .args(["-v", "error", "-ss", &seek_to(from)])
            .args(video_options(video, ANY_DECODER)?)
            .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter])
            .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut video = child.stdout.take().ok_or_else(|| io::Error::other("FFmpeg did not open its pipe"))?;
        let (sender, frames) = mpsc::sync_channel(FOOTAGE_AHEAD);
        thread::spawn(move || {
            for frame in (from..).step_by(step.max(1) as usize) {
                let mut color = vec![0; shown_wide * shown_tall * 3];
                if video.read_exact(&mut color).is_err() || sender.send((frame, color)).is_err() {
                    return;
                }
            }
        });
        Ok(Self { child, frames })
    }

    pub fn next(&self) -> Result<(u32, Vec<u8>), TryRecvError> {
        self.frames.try_recv()
    }
}

impl Drop for Footage {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::{camera_names, camera_options, game_crop, seek_to};
    use crate::timer::Place;

    #[test]
    fn the_game_crop_stays_inside_the_video() {
        assert_eq!(game_crop(Place { left: 120.0, top: 0.0, wide: 2.8125, tall: 2.4 }), "crop=1440:1075:240:0");
        assert_eq!(game_crop(Place { left: -10.0, top: -6.0, wide: 4.0, tall: 2.5 }), "crop=1920:1080:0:0");
    }

    #[test]
    fn a_video_opens_just_before_the_wanted_frame() {
        assert_eq!(seek_to(0), "0.000000");
        for frame in 1..200_u32 {
            let seconds: f64 = seek_to(frame).parse().unwrap();
            assert!(seconds < f64::from(frame) / 60.0 - 0.001 && seconds > f64::from(frame - 1) / 60.0 + 0.001);
        }
    }

    #[test]
    fn lists_only_cameras() {
        let report = "[in] \"Cam Link 4K\" (video)\n[in] \"Microphone\" (audio)\r\n[in] \"OBS Virtual Camera\" (video)\r\n";
        assert_eq!(camera_names(report), ["Cam Link 4K", "OBS Virtual Camera"]);
    }

    #[test]
    fn refuses_odd_camera_names() {
        assert!(camera_options("OBS Virtual Camera").is_ok());
        for name in ["", "a:audio=Microphone", "a\"b", "a\nb"] {
            assert!(camera_options(name).is_err());
        }
    }
}
