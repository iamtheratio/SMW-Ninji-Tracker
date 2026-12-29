use std::thread;

use crate::files::numbers;

pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 540;
pub const FRAME_BYTES: usize = WIDTH * HEIGHT;

const DIGITS: &[u8; 640] = include_bytes!("../assets/digits.bin");
const CELLS: [usize; 6] = [0, 1, 3, 4, 6, 7];
const TIMER_X: f32 = 192.0;
const CLEAR: f32 = 0.13;
const LIT: u8 = 145;
const SLACK: f32 = 6.0;
const CROPPED_BELOW: f32 = 40.0;
const REFINED: usize = 12;
const ROWS_BELOW_TOTAL: usize = 2;
const ENOUGH_CELLS: usize = 4;
const LAST_CELL: usize = 7;
const HALF_A_DIGIT: usize = 4;
const UNSEEN: f32 = 0.06;
const DISTINCT: f32 = 0.02;
const OUTLINED: [[bool; 64]; 10] = outlined();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Top = 0,
    Total = 8,
    PartOne = 16,
    PartTwo = 24,
}

pub(crate) const SHORTEST_PART: u32 = 100;
const SIZES: [usize; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
const SIZES_AT_ONCE: usize = 5;

pub fn clock(time: u32) -> String {
    format!("{}.{:02}", time / 100, time % 100)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub wide: f32,
    pub tall: f32,
}

impl Place {
    pub fn write(&self) -> String {
        format!("{},{},{},{}\n", self.left, self.top, self.wide, self.tall)
    }

    fn sees(&self, column: usize) -> bool {
        self.left + (TIMER_X + column as f32 + 0.5) * self.wide - 0.5 <= WIDTH as f32 - 1.0
    }

    fn seen_of_last(&self) -> usize {
        (LAST_CELL * 8..(LAST_CELL + 1) * 8).filter(|&column| self.sees(column)).count()
    }

    pub fn is_cut(&self) -> bool {
        self.seen_of_last() < 8
    }

    pub fn is_cut_off(&self) -> bool {
        self.seen_of_last() < HALF_A_DIGIT
    }

    pub fn parse(text: &str) -> Option<Self> {
        let [left, top, wide, tall] = numbers(text.trim())?;
        let sizes = 0.5..=8.0;
        let near = |value: f32| value.abs() <= WIDTH as f32;
        (near(left) && near(top) && sizes.contains(&wide) && sizes.contains(&tall)).then_some(Self { left, top, wide, tall })
    }
}

const fn outlined() -> [[bool; 64]; 10] {
    let mut inside = [[false; 64]; 10];
    let mut index = 0;
    while index < DIGITS.len() {
        if DIGITS[index] > 127 {
            let (digit, row, column) = (index / 64, index % 64 / 8, index % 8);
            let mut near = 0;
            while near < 9 {
                let (down, across) = (row + near / 3, column + near % 3);
                if down >= 1 && down <= 8 && across >= 1 && across <= 8 {
                    inside[digit][(down - 1) * 8 + across - 1] = true;
                }
                near += 1;
            }
        }
        index += 1;
    }
    inside
}

pub fn digit_level(digit: usize, row: usize, column: usize) -> f32 {
    f32::from(DIGITS[digit * 64 + row * 8 + column]) / 255.0
}

fn level(frame: &[u8], x: f32, y: f32) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (x - left, y - top);
    let at = |dx: f32, dy: f32| {
        let (column, row) = (left + dx, top + dy);
        let inside = column >= 0.0 && row >= 0.0 && column < WIDTH as f32 && row < HEIGHT as f32;
        if inside { f32::from(frame[row as usize * WIDTH + column as usize]) } else { 0.0 }
    };
    let upper = at(0.0, 0.0) * (1.0 - across) + at(1.0, 0.0) * across;
    let lower = at(0.0, 1.0) * (1.0 - across) + at(1.0, 1.0) * across;
    ((upper * (1.0 - down) + lower * down - 110.0) / 70.0).clamp(0.0, 1.0)
}

fn cell_errors(frame: &[u8], place: Place, row: Row, cell: usize) -> [f32; 10] {
    let (mut errors, mut compared) = ([0.0; 10], [0.0; 10]);
    for down in 0..8 {
        for across in (0..8).filter(|across| place.sees(cell * 8 + across)) {
            let x = place.left + (TIMER_X + (cell * 8 + across) as f32 + 0.5) * place.wide - 0.5;
            let y = place.top + ((row as usize + down) as f32 + 0.5) * place.tall - 0.5;
            let seen = level(frame, x, y);
            for (digit, error) in errors.iter_mut().enumerate() {
                if OUTLINED[digit][down * 8 + across] {
                    *error += (seen - digit_level(digit, down, across)).abs();
                    compared[digit] += 1.0;
                }
            }
        }
    }
    for (error, count) in errors.iter_mut().zip(compared) {
        *error = if count > 0.0 { *error / count } else { 1.0 };
    }
    errors
}

fn closest(errors: &[f32; 10]) -> (u32, f32) {
    let mut best = (0, errors[0]);
    for (digit, &error) in (0..).zip(errors) {
        if error < best.1 {
            best = (digit, error);
        }
    }
    best
}

fn is_distinct(errors: &[f32; 10], value: u32, error: f32) -> bool {
    (0..).zip(errors).all(|(digit, &other)| digit == value || other - error >= DISTINCT)
}

fn read_with_error(frame: &[u8], place: Place, row: Row) -> Option<(f32, u32)> {
    if place.is_cut_off() {
        return None;
    }
    let (mut digits, mut total_error) = ([0; 6], 0.0);
    for (digit, cell) in digits.iter_mut().zip(CELLS) {
        let errors = cell_errors(frame, place, row, cell);
        let (value, error) = closest(&errors);
        let is_sure = cell != LAST_CELL || !place.is_cut() || is_distinct(&errors, value, error);
        if error > CLEAR || !is_sure {
            return None;
        }
        *digit = value;
        total_error += error;
    }
    let [ten_minutes, minutes, ten_seconds, seconds, tenths, hundredths] = digits;
    let whole = ten_seconds * 10 + seconds;
    let time = (ten_minutes * 10 + minutes) * 6000 + whole * 100 + tenths * 10 + hundredths;
    (whole < 60).then_some((total_error, time))
}

pub fn read(frame: &[u8], place: Place, row: Row) -> Option<u32> {
    read_with_error(frame, place, row).map(|(_, time)| time)
}

pub fn split(frame: &[u8], place: Place, total: u32) -> Option<u32> {
    read_nearby(frame, place, Row::PartOne).filter(|split| (SHORTEST_PART..=total).contains(split))
}

pub fn corner(frame: &[u8], place: Place) -> Option<Place> {
    let left = place.left - TIMER_X * place.wide;
    (-20_i8..=20)
        .map(|quarter| Place { left: left + f32::from(quarter) * 0.25 * place.wide, ..place })
        .filter_map(|corner| closest_nearby(frame, corner, Row::Total).map(|(error, _)| (error, corner)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, corner)| corner)
}

pub fn corner_times(frame: &[u8], corner: Place) -> Option<[u32; 4]> {
    let time = |row| read_nearby(frame, corner, row);
    Some([time(Row::PartOne)?, time(Row::PartTwo)?, time(Row::Total)?, time(Row::Top)?])
}

fn nearby(place: Place) -> impl Iterator<Item = Place> {
    (-10_i8..=10).map(move |quarter| Place { top: place.top + f32::from(quarter) * 0.25 * place.tall, ..place })
}

fn closest_nearby(frame: &[u8], place: Place, row: Row) -> Option<(f32, u32)> {
    nearby(place).filter_map(|place| read_with_error(frame, place, row)).min_by(|a, b| a.0.total_cmp(&b.0))
}

pub fn read_nearby(frame: &[u8], place: Place, row: Row) -> Option<u32> {
    closest_nearby(frame, place, row).map(|(_, time)| time)
}

pub fn shows(frame: &[u8], place: Place, row: Row, time: u32) -> bool {
    let (minutes, whole, part) = (time / 6000, time / 100 % 60, time % 100);
    let expected = [minutes / 10, minutes % 10, whole / 10, whole % 10, part / 10, part % 10];
    nearby(place).any(|place| {
        let cells = CELLS.map(|cell| closest(&cell_errors(frame, place, row, cell)));
        let clear = || cells.iter().zip(expected).filter(|((_, error), _)| *error <= CLEAR);
        clear().count() >= ENOUGH_CELLS && clear().all(|(&(digit, _), wanted)| digit == wanted)
    })
}

pub fn on_total(frame: &[u8], mut place: Place) -> Place {
    for _ in 0..ROWS_BELOW_TOTAL {
        if read_nearby(frame, place, Row::Top).is_none() {
            break;
        }
        place = refine(frame, Place { top: place.top - 8.0 * place.tall, ..place });
    }
    place
}

fn reads_all_but_last(frame: &[u8], place: Place) -> bool {
    let is_clear = |&cell: &usize| closest(&cell_errors(frame, place, Row::Total, cell)).1 <= CLEAR;
    CELLS.iter().filter(|&&cell| cell != LAST_CELL).all(is_clear)
}

fn misfit(frame: &[u8], place: Place) -> f32 {
    CELLS
        .iter()
        .enumerate()
        .map(|(order, &cell)| {
            if cell == LAST_CELL && place.is_cut_off() {
                return UNSEEN;
            }
            let errors = cell_errors(frame, place, Row::Total, cell);
            if order < 2 { errors[0] } else { closest(&errors).1 }
        })
        .sum()
}

fn nudged(place: Place, direction: usize, step: f32) -> Place {
    let mut moved = place;
    let size = if direction % 2 == 0 { step } else { -step };
    match direction / 2 {
        0 => moved.left += size,
        1 => moved.top += size,
        2 => {
            moved.wide += size * 0.03;
            moved.left -= size * 0.03 * (TIMER_X + 32.0);
        }
        _ => {
            moved.tall += size * 0.03;
            moved.top -= size * 0.03 * 12.0;
        }
    }
    moved
}

fn refine(frame: &[u8], start: Place) -> Place {
    let (mut place, mut best) = (start, misfit(frame, start));
    for step in [1.0, 0.4, 0.15] {
        let mut improved = true;
        while improved {
            improved = false;
            for direction in 0..8 {
                let trial = nudged(place, direction, step);
                let error = misfit(frame, trial);
                if error < best - 1e-4 {
                    (place, best, improved) = (trial, error, true);
                }
            }
        }
    }
    place
}

fn zeros_points() -> Vec<Point> {
    let mut points: Vec<_> = (0..128)
        .map(|index| {
            let (row, column) = (index / 16, index % 16);
            (row, column, digit_level(0, row, column % 8) > 0.5)
        })
        .collect();
    points.sort_by_key(|&(row, column, _)| (row * 16 + column) * 37 % 128);
    points
}

type Point = (usize, usize, bool);

fn candidates(frame: &[u8], wide: f32, tall: f32, points: &[Point], found: &mut Vec<(f32, Place)>) {
    let offsets: Vec<(usize, bool)> = points
        .iter()
        .map(|&(row, column, lit)| {
            let x = ((column as f32 + 0.5) * wide) as usize;
            let y = ((row as f32 + 0.5) * tall) as usize;
            (y * WIDTH + x, lit)
        })
        .collect();
    let first_x = (TIMER_X * wide - SLACK).max(0.0) as usize;
    let last_x = (WIDTH as f32 - (LAST_CELL * 8) as f32 * wide) as usize;
    let first_y = (8.0 * tall - SLACK).max(0.0) as usize;
    let last_y = (HEIGHT as f32 + CROPPED_BELOW - 216.0 * tall).clamp(0.0, HEIGHT as f32 - 8.0 * tall - 1.0) as usize;
    for y in first_y..=last_y {
        for x in first_x..=last_x {
            let base = y * WIDTH + x;
            let mut wrong = 0;
            for &(offset, lit) in &offsets {
                if (frame[base + offset] >= LIT) != lit {
                    wrong += 1;
                    if wrong > 20 {
                        break;
                    }
                }
            }
            if wrong <= 20 {
                let place = Place { left: x as f32 - TIMER_X * wide, top: y as f32 - 8.0 * tall, wide, tall };
                found.push((misfit(frame, place), place));
            }
        }
    }
}

fn candidates_of(frame: &[u8], sizes: &[usize], points: &[Point]) -> Vec<(f32, Place)> {
    let mut found = Vec::new();
    for &size in sizes {
        let tall = 1.2 + size as f32 * 0.07;
        for ratio in 0..9 {
            let wide = tall * (0.9 + ratio as f32 * 0.05);
            if (TIMER_X + (LAST_CELL * 8) as f32) * wide <= WIDTH as f32 + SLACK {
                candidates(frame, wide, tall, points, &mut found);
            }
        }
    }
    found
}

pub fn find(frame: &[u8]) -> Option<Place> {
    let points = &zeros_points();
    let mut found: Vec<(f32, Place)> = thread::scope(|scope| {
        let search = |sizes| scope.spawn(move || candidates_of(frame, sizes, points));
        let searches: Vec<_> = SIZES.chunks(SIZES_AT_ONCE).map(search).collect();
        searches.into_iter().flat_map(|search| search.join().unwrap_or_default()).collect()
    });
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cut_off = None;
    for place in found.into_iter().take(REFINED).map(|(_, place)| refine(frame, place)) {
        if read(frame, place, Row::Total).is_some() {
            return Some(on_total(frame, place));
        }
        if cut_off.is_none() && place.is_cut_off() && reads_all_but_last(frame, place) {
            cut_off = Some(place);
        }
    }
    cut_off
}
