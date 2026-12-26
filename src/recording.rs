use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use crate::area::Area;
use crate::emulator::{self, window_options};
use crate::timer::{FRAME_BYTES, HEIGHT, WIDTH};

pub struct Frame {
    pub color: Vec<u8>,
    pub gray: Vec<u8>,
}

impl Default for Frame {
    fn default() -> Self {
        Self { color: vec![0; FRAME_BYTES * 3], gray: vec![0; FRAME_BYTES] }
    }
}

pub fn background(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const BELOW_NORMAL_PRIORITY: u32 = 0x4000;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(BELOW_NORMAL_PRIORITY | NO_WINDOW);
    }
    command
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

fn video_options(path: &Path) -> io::Result<Vec<OsString>> {
    let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
    let format = match kind.to_str() {
        Some("mkv") => "matroska",
        Some("mp4") => "mov",
        _ => return Err(io::Error::other("Pick an MKV or MP4 recording")),
    };
    let options = ["-nostdin", "-hwaccel", "auto", "-protocol_whitelist", "file", "-f", format, "-i"];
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
            Source::Video(path) => video_options(path)?,
        };
        let crop = area.map(|area| area.crop()).unwrap_or_default();
        let fit = format!("scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease:flags=area");
        let scale = format!("{crop}{fit},pad={WIDTH}:{HEIGHT}:-1:-1,setsar=1");
        let mut child = quiet(ffmpeg)
            .args(["-v", "error"])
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

#[cfg(test)]
mod tests {
    use super::{camera_names, camera_options};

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
