use std::fs;
use std::io;
use std::path::Path;

use crate::files::replace_bytes;

const MARK: &[u8; 8] = b"NINJILV3";
const LARGEST_SIDE: usize = 16_384;
const LARGEST_PIXELS: usize = 8_000_000;
const LARGEST_PATH: usize = 100_000;
pub const SCREEN: i32 = 256;
const PASSING: u32 = 12;

pub const SEEN: u8 = 1;
const MOST_FILLED: usize = 8;
pub const FIXED: [u8; 3] = [2, 4, 8];

pub fn is_leap(before: (u32, i32), after: (u32, i32)) -> bool {
    after.1 - before.1 > 16 + 4 * after.0.abs_diff(before.0) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub time: u32,
    pub camera: (i32, i32),
    pub mario: Option<(i32, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub width: usize,
    pub height: usize,
    pub colors: Vec<[u8; 3]>,
    pub ground: Vec<u8>,
    pub flags: Vec<u8>,
    pub path: Vec<Step>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    pub total: u32,
    pub sections: Vec<Section>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn size(&mut self, most: usize) -> Option<usize> {
        usize::try_from(self.number()?).ok().filter(|&size| size <= most)
    }
}

impl Section {
    pub fn screens(&self) -> impl Iterator<Item = i32> {
        let width = self.width as i32;
        (0..).take_while(move |screen| screen * SCREEN + SCREEN / 4 < width)
    }

    fn write(&self, out: &mut Vec<u8>) {
        for size in [self.width, self.height, self.path.len()] {
            out.extend((size as i32).to_le_bytes());
        }
        out.extend(self.colors.as_flattened());
        out.extend(&self.ground);
        out.extend(&self.flags);
        for step in &self.path {
            let (x, y) = step.mario.unwrap_or((i32::MIN, 0));
            for value in [step.time as i32, step.camera.0, step.camera.1, x, y] {
                out.extend(value.to_le_bytes());
            }
        }
    }

    fn read(reader: &mut Reader) -> Option<Self> {
        let (width, height) = (reader.size(LARGEST_SIDE)?, reader.size(LARGEST_SIDE)?);
        let steps = reader.size(LARGEST_PATH)?;
        let pixels = width.checked_mul(height).filter(|&pixels| pixels <= LARGEST_PIXELS)?;
        let colors = reader.take(pixels * 3)?.as_chunks::<3>().0.to_vec();
        let ground = reader.take(pixels)?.to_vec();
        let flags = reader.take(pixels)?.to_vec();
        let mut path = Vec::with_capacity(steps);
        for _ in 0..steps {
            let time = u32::try_from(reader.number()?).ok()?;
            let camera = (reader.number()?, reader.number()?);
            let mario = (reader.number()?, reader.number()?);
            path.push(Step { time, camera, mario: (mario.0 != i32::MIN).then_some(mario) });
        }
        Some(Self { width, height, colors, ground, flags, path })
    }

    pub fn filled_colors(&self) -> Vec<[u8; 3]> {
        let mut colors = self.colors.clone();
        let is_seen = |x: usize, y: usize| self.flags.get(y * self.width + x).is_some_and(|flags| flags & SEEN != 0);
        for x in 0..self.width {
            let edges = [(0..self.height).find(|&y| is_seen(x, y)), (0..self.height).rfind(|&y| is_seen(x, y))];
            let [Some(top), Some(bottom)] = edges else { continue };
            for (edge, gap) in [(top, 0..top), (bottom, bottom + 1..self.height)] {
                if gap.len() <= MOST_FILLED {
                    gap.for_each(|y| colors[y * self.width + x] = self.colors[edge * self.width + x]);
                }
            }
        }
        colors
    }

    pub fn picture(&self) -> Vec<u8> {
        let row_bytes = (self.width * 3).next_multiple_of(4);
        let size = row_bytes * self.height;
        let mut out = Vec::with_capacity(54 + size);
        out.extend(b"BM");
        for value in [54 + size as u32, 0, 54, 40, self.width as u32, self.height as u32] {
            out.extend(value.to_le_bytes());
        }
        out.extend([1, 0, 24, 0]);
        for value in [0, size as u32, 0, 0, 0, 0] {
            out.extend(value.to_le_bytes());
        }
        for row in self.filled_colors().chunks(self.width.max(1)).rev() {
            let start = out.len();
            out.extend(row.iter().flat_map(|&[red, green, blue]| [blue, green, red]));
            out.resize(start + row_bytes, 0);
        }
        out
    }

    pub fn time_at(&self, x: i32) -> Option<u32> {
        let mut furthest: Option<(i32, u32)> = None;
        for step in &self.path {
            let Some((here, _)) = step.mario else {
                continue;
            };
            if here >= x {
                return Some(match furthest {
                    Some((before, time)) if here > before => {
                        let share = (x - before) as f32 / (here - before) as f32;
                        time + ((step.time - time) as f32 * share).round() as u32
                    }
                    Some(_) => step.time,
                    None if here == x => step.time,
                    None => return None,
                });
            }
            if furthest.is_none_or(|(before, _)| here > before) {
                furthest = Some((here, step.time));
            }
        }
        None
    }

    pub fn passed_at(&self, x: i32) -> Option<u32> {
        let places = || self.path.iter().filter_map(|step| Some((step.time, step.mario?.0)));
        let (arrived, ahead) = places().find(|&(_, here)| here >= x)?;
        let (left, behind) = places().rfind(|&(_, here)| here <= x)?;
        if arrived.abs_diff(left) > PASSING || is_leap((left, behind), (arrived, ahead)) {
            return None;
        }
        if arrived <= left || ahead == behind {
            return Some(arrived);
        }
        let share = (x - behind) as f32 / (ahead - behind) as f32;
        Some(left + ((arrived - left) as f32 * share).round() as u32)
    }

    pub fn mario_at(&self, time: u32) -> Option<(i32, i32)> {
        let next = self.path.partition_point(|step| step.time <= time);
        let earlier = self.path[..next].iter().rev().find_map(|step| step.mario);
        earlier.or_else(|| self.path[next..].iter().find_map(|step| step.mario))
    }
}

const LOST_FOR: u32 = 150;
const NEAR: u32 = 48;

impl Level {
    pub fn last_place(&self) -> Option<(usize, (i32, i32))> {
        let seen = |section: &Section| section.path.iter().rev().find_map(|step| step.mario);
        self.sections.iter().enumerate().rev().find_map(|(index, section)| Some((index, seen(section)?)))
    }

    pub fn tallest(&self) -> f32 {
        self.sections.iter().map(|section| section.height).max().unwrap_or(1) as f32
    }

    pub fn run(&self) -> Self {
        let only_path = |section: &Section| Section { path: section.path.clone(), ..Section::default() };
        Self { total: self.total, sections: self.sections.iter().map(only_path).collect() }
    }

    pub fn follow_run(&mut self, run: &Self) {
        self.total = run.total;
        for (section, other) in self.sections.iter_mut().zip(&run.sections) {
            section.path.clone_from(&other.path);
        }
    }

    pub fn regenerated(&self, mut latest: Self) -> Option<Self> {
        self.is_same_level(&latest).then(|| {
            latest.follow_run(self);
            latest
        })
    }

    pub fn is_same_level(&self, run: &Self) -> bool {
        let ends = |section: &Section| {
            let mut places = section.path.iter().filter_map(|step| step.mario.map(|(x, _)| x));
            let first = places.next()?;
            Some((first, places.max().unwrap_or(first)))
        };
        let near = |(ours, theirs): (&Section, &Section)| {
            ends(ours).zip(ends(theirs)).is_some_and(|(a, b)| a.0.abs_diff(b.0) <= NEAR && a.1.abs_diff(b.1) <= NEAR)
        };
        self.sections.len() == run.sections.len() && self.sections.iter().zip(&run.sections).all(near)
    }

    pub fn holds(&self, run: &Self) -> bool {
        let fits = |(ours, theirs): (&Section, &Section)| {
            theirs.path.iter().filter_map(|step| step.mario).all(|(x, _)| x <= ours.width as i32)
        };
        let start = |level: &Self| level.sections.first()?.path.iter().find_map(|step| step.mario);
        let is_near = start(self).zip(start(run)).is_some_and(|(ours, theirs)| ours.0.abs_diff(theirs.0) <= NEAR);
        is_near && self.sections.len() == run.sections.len() && self.sections.iter().zip(&run.sections).all(fits)
    }

    pub fn is_whole_run(&self) -> bool {
        let times: Vec<u32> = self.sections.iter().flat_map(|section| &section.path).map(|step| step.time).collect();
        let begun = times.first().is_some_and(|&first| first <= LOST_FOR);
        let ended = times.last().is_some_and(|&last| self.total.abs_diff(last) <= LOST_FOR);
        let steady = times.windows(2).all(|pair| pair[0] <= pair[1] && pair[1] - pair[0] <= LOST_FOR);
        self.sections.len() == 2 && self.sections.iter().all(|section| !section.path.is_empty()) && begun && ended && steady
    }

    pub fn key(&self) -> u64 {
        let steps = self.sections.iter().flat_map(|section| &section.path);
        let mixed = steps.fold(0_u64, |sum, step| {
            let (x, y) = step.mario.unwrap_or_default();
            [u64::from(step.time), u64::from(x.unsigned_abs()), u64::from(y.unsigned_abs())]
                .into_iter()
                .fold(sum, |sum, value| (sum * 31 + value) % 1_000_003)
        });
        u64::from(self.total) * 1_000_003 + mixed
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut out = MARK.to_vec();
        out.extend((self.total as i32).to_le_bytes());
        out.extend((self.sections.len() as i32).to_le_bytes());
        for section in &self.sections {
            section.write(&mut out);
        }
        replace_bytes(file, &out)
    }

    pub fn load(file: &Path) -> Option<Self> {
        let bytes = fs::read(file).ok()?;
        let mut reader = Reader(&bytes);
        if reader.take(MARK.len())? != MARK {
            return None;
        }
        let total = u32::try_from(reader.number()?).ok()?;
        let count = reader.size(2)?;
        let sections = (0..count).map(|_| Section::read(&mut reader)).collect::<Option<_>>()?;
        reader.0.is_empty().then_some(Self { total, sections })
    }
}
