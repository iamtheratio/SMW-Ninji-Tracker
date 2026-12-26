use std::io::{self, Read};
use std::path::Path;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use crate::emulator;
use crate::files::numbers;
use crate::recording::{live_options, quiet};
use crate::timer::{HEIGHT, WIDTH};

pub const WHOLE: u32 = 1000;
pub const SMALLEST: u32 = 100;

const MARGIN: u32 = 25;
const LONGEST_WAIT: Duration = Duration::from_secs(8);
const LARGEST_SNAPSHOT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub fn write(&self) -> String {
        format!("{},{},{},{}", self.left, self.top, self.width, self.height)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let [left, top, width, height] = numbers(text.trim())?;
        let fits = |start: u32, size: u32| (SMALLEST..=WHOLE).contains(&size) && start <= WHOLE - size;
        (fits(left, width) && fits(top, height)).then_some(Self { left, top, width, height })
    }

    pub fn crop(&self) -> String {
        let widened = |start: u32, size: u32| {
            let first = start.saturating_sub(MARGIN);
            (first, (start + size + MARGIN).min(WHOLE) - first)
        };
        let ((left, width), (top, height)) = (widened(self.left, self.width), widened(self.top, self.height));
        format!("crop=iw*{width}/{WHOLE}:ih*{height}/{WHOLE}:iw*{left}/{WHOLE}:ih*{top}/{WHOLE},")
    }
}

pub struct Snapshot {
    pub width: usize,
    pub height: usize,
    pub color: Vec<u8>,
}

impl Snapshot {
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut parts = bytes.splitn(4, |&byte| byte == b'\n');
        let (kind, size, depth, color) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let (width, height) = std::str::from_utf8(size).ok()?.split_once(' ')?;
        let (width, height): (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
        let sized = (1..=WIDTH).contains(&width) && (1..=HEIGHT).contains(&height);
        let whole = kind == b"P6" && depth == b"255" && sized && color.len() == width * height * 3;
        whole.then(|| Self { width, height, color: color.to_vec() })
    }

    pub fn take(ffmpeg: &Path, camera: &str) -> io::Result<Self> {
        let skipped = if emulator::program(camera).is_some() { 0 } else { 30 };
        let picture = format!("select=gte(n\\,{skipped}),scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease,setsar=1");
        let mut child = quiet(ffmpeg)
            .args(["-v", "error"])
            .args(live_options(camera)?)
            .args(["-map", "0:v:0", "-an", "-vf", &picture, "-frames:v", "1"])
            .args(["-c:v", "ppm", "-f", "image2pipe", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let reader = child.stdout.take().map(|output| {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                output.take(LARGEST_SNAPSHOT).read_to_end(&mut bytes).map(|_| bytes)
            })
        });
        let started = Instant::now();
        while child.try_wait()?.is_none() && started.elapsed() < LONGEST_WAIT {
            thread::sleep(Duration::from_millis(30));
        }
        drop(child.kill());
        child.wait()?;
        let bytes = reader.and_then(|reader| reader.join().ok()).transpose()?.unwrap_or_default();
        Self::read(&bytes).ok_or_else(|| io::Error::other("no picture arrived"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, Snapshot};

    #[test]
    fn a_game_area_must_fit_inside_the_picture() {
        let area = Area { left: 250, top: 10, width: 500, height: 900 };
        assert_eq!(Area::parse(&area.write()), Some(area));
        assert_eq!(area.crop(), "crop=iw*550/1000:ih*935/1000:iw*225/1000:ih*0/1000,");
        for nonsense in ["", "1,2,3", "0,0,50,900", "600,0,500,900", "0,0,1000,1001", "4294967295,0,500,500", "-1,0,500,500"] {
            assert_eq!(Area::parse(nonsense), None, "{nonsense}");
        }
    }

    #[test]
    fn a_snapshot_must_be_complete() {
        let picture = |size: &str, bytes: usize| [format!("P6\n{size}\n255\n").into_bytes(), vec![10; bytes]].concat();
        let found = Snapshot::read(&picture("4 2", 24)).unwrap();
        assert_eq!((found.width, found.height, found.color.len()), (4, 2, 24));
        for broken in [picture("4 2", 23), picture("9999 2", 24), picture("0 0", 0), Vec::new()] {
            assert!(Snapshot::read(&broken).is_none());
        }
    }
}
