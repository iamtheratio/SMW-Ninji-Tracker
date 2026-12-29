use std::ops::RangeInclusive;

use crate::level::{FIXED, SEEN, Section, Step};
use crate::timer::{HEIGHT, Place, WIDTH};

const VIEW_WIDTH: usize = 256;
const VIEW_HEIGHT: usize = 224;
const VIEW: usize = VIEW_WIDTH * VIEW_HEIGHT;
const TOP: usize = 36;
const BOTTOM: usize = 192;
const KEPT_BOTTOM: usize = 214;
const SPARSE: usize = 3;
const ROUGH: usize = 9;
const CHECKED: usize = 10;
const SIDE: usize = 12;
const WORST: i32 = 60;
const UNSEEN: i16 = -1;
const ICE_OR_SNOW: u8 = 50;
const FIRST_CAMERA: (i32, i32) = (100, 100);
const FASTEST: i32 = 16;
const FRAME_TIME: u32 = 2;
const LONGEST_GAP: i32 = 12;
const REACH: (i32, i32) = (16, 8);
const CANVAS_WIDTH: usize = 8_000;
const CANVAS_HEIGHT: usize = 424;
const PIECE: usize = 48;
const AHEAD_OF_MARIO: usize = 152;
const BEHIND_MARIO: usize = 60;
const LIFT: i32 = 5;
const WORTHY: f32 = 6.0;
const SKIPPED_FRAME: f32 = 12.0;
const STILL: u32 = 12;
const JUMP: f32 = 40.0;
const ONE_STEP: f32 = 24.0;
const HAT_REACH: usize = 6;
const GLANCE: usize = 21;
const LIKELY: usize = 600;
const SURE: f32 = 16.0;
const LEAST_SOLID: i32 = 8;

pub struct View {
    colors: Vec<[u8; 3]>,
    terrain: Vec<i16>,
}

fn terrain([red, green, blue]: [u8; 3]) -> u8 {
    let (red, green, blue) = (i32::from(red), i32::from(green), i32::from(blue));
    if red - blue <= 50 && green - blue <= 45 {
        let is_ice_or_snow = (blue > 210 && blue - red > 40) || red.min(green).min(blue) > 215;
        return if is_ice_or_snow { ICE_OR_SNOW } else { 0 };
    }
    let value = (red - blue).clamp(0, 200) * 3 / 5 + 60 + (green - red).clamp(0, 120);
    value.clamp(1, 255) as u8
}

fn mark(&[red, green, blue]: &[u8; 3]) -> u8 {
    let hat = red > 160 && green < 85 && i32::from(blue) > i32::from(green) + 8 && blue < 115;
    let outline = red > 80 && red < 150 && green < 35 && blue < 40;
    let skin = red > 225 && green > 165 && green < 225 && blue > 150 && blue < 215;
    (u8::from(hat) * FIXED[0]) | (u8::from(outline) * FIXED[1]) | (u8::from(skin) * FIXED[2])
}

fn scenery(section: &Section) -> Vec<u8> {
    let (width, height) = (section.width, section.height);
    let mut marks = vec![0; width * height];
    for (index, (color, &flags)) in section.colors.iter().zip(&section.flags).enumerate() {
        let found = (mark(color) | flags) & !SEEN;
        if found == 0 {
            continue;
        }
        let (row, column) = (index / width, index % width);
        for y in row.saturating_sub(1)..(row + 2).min(height) {
            for x in column.saturating_sub(1)..(column + 2).min(width) {
                marks[y * width + x] |= found;
            }
        }
    }
    marks
}

impl View {
    pub fn new(frame: &[u8], place: Place) -> Self {
        let along = |start: f32, step: f32, count: usize, most: usize| -> Vec<usize> {
            let spots = (0..count).flat_map(|cell| [0.3, 0.7].map(|part| start + (cell as f32 + part) * step));
            spots.map(|spot| spot.clamp(0.0, most as f32 - 1.0) as usize).collect()
        };
        let columns = along(place.left, place.wide, VIEW_WIDTH, WIDTH);
        let rows = along(place.top, place.tall, VIEW_HEIGHT, HEIGHT);
        let pixels = frame.as_chunks::<3>().0;
        let mut colors = Vec::with_capacity(VIEW);
        for &[upper, lower] in rows.as_chunks::<2>().0 {
            let (upper, lower) = (&pixels[upper * WIDTH..][..WIDTH], &pixels[lower * WIDTH..][..WIDTH]);
            colors.extend(columns.as_chunks::<2>().0.iter().map(|&[left, right]| {
                let [a, b, c, d] = [upper[left], upper[right], lower[left], lower[right]];
                let middle =
                    |part: usize| ((u16::from(a[part]) + u16::from(b[part]) + u16::from(c[part]) + u16::from(d[part])) / 4) as u8;
                [middle(0), middle(1), middle(2)]
            }));
        }
        let terrain = colors.iter().map(|&color| i16::from(terrain(color))).collect();
        Self { colors, terrain }
    }

    fn marks(&self) -> Vec<u8> {
        self.colors.iter().map(mark).collect()
    }

    fn without_sprites(mut self, marks: &[u8]) -> Self {
        for Candidate { x, y, .. } in candidates(marks, (0, 0)) {
            for row in (y - 14).max(0)..(y + 33).min(VIEW_HEIGHT as i32) {
                let (left, right) = ((x - 18).max(0) as usize, (x + 19).min(VIEW_WIDTH as i32) as usize);
                self.terrain[row as usize * VIEW_WIDTH..][left..right].fill(UNSEEN);
            }
        }
        self
    }
}

struct Ground<'a> {
    width: usize,
    height: usize,
    terrain: &'a [i16],
}

impl Ground<'_> {
    fn misfit(&self, view: &View, left: i32, top: i32, sparse: usize) -> Option<f32> {
        let (mut error, mut known, mut looked) = (0, 0_u32, 0_u32);
        for row in (TOP..BOTTOM).step_by(sparse) {
            looked += (SIDE..VIEW_WIDTH - SIDE).step_by(sparse).len() as u32;
            let y = usize::try_from(top + row as i32).ok().filter(|&y| y < self.height);
            let Some(y) = y else { continue };
            let line = &self.terrain[y * self.width..(y + 1) * self.width];
            let first = (SIDE as i32).max(-left) as usize;
            let first = SIDE + (first - SIDE).next_multiple_of(sparse);
            let last = (self.width as i32 - left).clamp(0, (VIEW_WIDTH - SIDE) as i32) as usize;
            if first >= last {
                continue;
            }
            let here = &view.terrain[row * VIEW_WIDTH + first..row * VIEW_WIDTH + last];
            let there = &line[(left + first as i32) as usize..];
            for (&here, &there) in here.iter().zip(there).step_by(sparse) {
                let compared = i32::from(there != UNSEEN) & i32::from(here != UNSEEN);
                known += compared as u32;
                error += compared * i32::from((here - there).abs()).min(WORST);
            }
        }
        (known > 0 && known * 10 >= looked * 3).then_some(error as f32 / known.max(1) as f32)
    }

    fn search(&self, view: &View, near: (i32, i32), reach: (i32, i32)) -> Option<(f32, i32, i32)> {
        let rate = |(dx, dy): (i32, i32), sparse| {
            let (left, top) = (near.0 + dx, near.1 + dy);
            Some((self.misfit(view, left, top, sparse)? + 0.01 * (dx.abs() + dy.abs()) as f32, left, top))
        };
        let shifts = (-reach.1..=reach.1).flat_map(|dy| (-reach.0..=reach.0).map(move |dx| (dx, dy)));
        let mut rough: Vec<(f32, i32, i32)> = shifts.filter_map(|shift| rate(shift, ROUGH)).collect();
        rough.sort_by(|a, b| a.0.total_cmp(&b.0));
        let exact = rough.iter().take(CHECKED).filter_map(|&(_, left, top)| rate((left - near.0, top - near.1), SPARSE));
        exact.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn difference(&self, view: &View, (left, top): (i32, i32), points: &[(i32, i32)]) -> Option<f32> {
        let (mut error, mut solid) = (0, 0);
        for &(column, row) in points {
            let (x, y) = (left + column, top + row);
            if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
                continue;
            }
            let there = self.terrain[y as usize * self.width + x as usize];
            let here = view.terrain[row as usize * VIEW_WIDTH + column as usize];
            if here != UNSEEN && there != UNSEEN && (here != 0 || there != 0) {
                solid += 1;
                error += i32::from((here - there).abs()).min(WORST);
            }
        }
        (solid * 100 >= points.len() as i32 * LEAST_SOLID).then_some(error as f32 / solid as f32)
    }

    fn locate(&self, view: &View, (across, down): (RangeInclusive<i32>, RangeInclusive<i32>)) -> Option<(i32, i32)> {
        let points = |apart: usize| -> Vec<(i32, i32)> {
            let rows = (TOP..BOTTOM).step_by(apart);
            rows.flat_map(|row| (SIDE..VIEW_WIDTH - SIDE).step_by(apart).map(move |column| (column as i32, row as i32))).collect()
        };
        let best_of = |places: Vec<(i32, i32)>, apart: usize, kept: usize| {
            let points = points(apart);
            let mut rated: Vec<(f32, (i32, i32))> =
                places.into_iter().filter_map(|place| Some((self.difference(view, place, &points)?, place))).collect();
            if rated.len() > kept {
                rated.select_nth_unstable_by(kept, |a, b| a.0.total_cmp(&b.0));
                rated.truncate(kept);
            }
            rated.sort_by(|a, b| a.0.total_cmp(&b.0));
            rated
        };
        let only_places = |rated: Vec<(f32, (i32, i32))>| rated.into_iter().map(|(_, place)| place).collect();
        let everywhere = down.flat_map(|y| across.clone().map(move |x| (x, y))).collect();
        let likely = only_places(best_of(everywhere, GLANCE, LIKELY));
        let closer = only_places(best_of(likely, ROUGH, CHECKED));
        best_of(closer, SPARSE, 1).first().filter(|(difference, _)| *difference < SURE).map(|&(_, place)| place)
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    score: f32,
    x: i32,
    y: i32,
}

struct Sums(Vec<f32>);

impl Sums {
    const STRIDE: usize = VIEW_WIDTH + 1;

    fn new(values: &[f32]) -> Self {
        let mut table = vec![0.0; Self::STRIDE * (VIEW_HEIGHT + 1)];
        for row in 0..VIEW_HEIGHT {
            let mut line = 0.0;
            for column in 0..VIEW_WIDTH {
                line += values[row * VIEW_WIDTH + column];
                table[(row + 1) * Self::STRIDE + column + 1] = table[row * Self::STRIDE + column + 1] + line;
            }
        }
        Self(table)
    }

    fn around(&self, index: usize, (width, height): (usize, usize), (before, above): (usize, usize)) -> f32 {
        let span = |at: usize, back: usize, size: usize, most: usize| (at.saturating_sub(back), (at + size - back).min(most));
        let (top, bottom) = span(index / VIEW_WIDTH, above, height, VIEW_HEIGHT);
        let (left, right) = span(index % VIEW_WIDTH, before, width, VIEW_WIDTH);
        let at = |y: usize, x: usize| self.0[y * Self::STRIDE + x];
        at(bottom, right) - at(top, right) - at(bottom, left) + at(top, left)
    }
}

fn candidates(marks: &[u8], camera: (i32, i32)) -> Vec<Candidate> {
    let clear = |index: usize| {
        let (row, column) = (index / VIEW_WIDTH, index % VIEW_WIDTH);
        let hidden = row < 32 && !(66..=150).contains(&column);
        column >= 2 && row < KEPT_BOTTOM && !hidden
    };
    let mark = |index: usize| if clear(index) { marks[index] } else { 0 };
    let hat: Vec<f32> = (0..VIEW).map(|index| f32::from(u8::from(mark(index) & FIXED[0] != 0))).collect();
    let body: Vec<f32> = (0..VIEW)
        .map(|index| {
            let (outline, skin) = (mark(index) & FIXED[1] != 0, mark(index) & FIXED[2] != 0);
            f32::from(u8::from(outline)) * 0.6 + f32::from(u8::from(skin))
        })
        .collect();
    let (hats, bodies) = (Sums::new(&hat), Sums::new(&body));
    let mut is_near_hat = [false; VIEW_HEIGHT];
    for row in (0..VIEW_HEIGHT).filter(|row| hat[row * VIEW_WIDTH..][..VIEW_WIDTH].contains(&1.0)) {
        is_near_hat[row.saturating_sub(HAT_REACH)..(row + HAT_REACH + 1).min(VIEW_HEIGHT)].fill(true);
    }
    let rows = (0..VIEW_HEIGHT).filter(|&row| is_near_hat[row]);
    let mut scores: Vec<(usize, f32)> = rows
        .flat_map(|row| row * VIEW_WIDTH..(row + 1) * VIEW_WIDTH)
        .filter_map(|index| {
            let hat = hats.around(index, (15, 11), (7, 5));
            let score = if hat > 3.0 { hat.min(22.0) + bodies.around(index, (17, 21), (8, 5)).min(12.0) } else { 0.0 };
            (score >= WORTHY).then_some((index, score))
        })
        .collect();
    let mut found = Vec::new();
    while found.len() < 7 {
        let Some(&(best, score)) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            break;
        };
        let (row, column) = (best / VIEW_WIDTH, best % VIEW_WIDTH);
        let (mut across, mut down, mut count) = (0, 0, 0);
        for y in row.saturating_sub(7)..(row + 8).min(VIEW_HEIGHT) {
            for x in column.saturating_sub(9)..(column + 10).min(VIEW_WIDTH) {
                if hat[y * VIEW_WIDTH + x] > 0.0 {
                    (across, down, count) = (across + x, down + y, count + 1);
                }
            }
        }
        if let (Some(x), Some(y)) = (across.checked_div(count), down.checked_div(count)) {
            found.push(Candidate { score, x: x as i32 + camera.0, y: y as i32 + camera.1 });
        }
        scores.retain(|&(index, _)| (index / VIEW_WIDTH).abs_diff(row) > 12 || (index % VIEW_WIDTH).abs_diff(column) > 12);
    }
    found
}

type Chained = (f32, Option<(usize, usize)>);

fn apart(a: (i32, i32), b: (i32, i32)) -> f32 {
    ((a.0 - b.0) as f32).hypot((a.1 - b.1) as f32)
}

fn travel_cost(to: Candidate, from: Candidate, time: u32) -> Option<f32> {
    let elapsed = (time as f32 / 2.0).max(1.0);
    let away = apart((to.x, to.y), (from.x, from.y));
    (away <= 6.5 * elapsed + 4.0).then_some(0.4 * away / elapsed)
}

struct Moment {
    time: u32,
    camera: (i32, i32),
    marks: Vec<u8>,
}

impl Moment {
    fn canvas_index(&self, index: usize) -> usize {
        let (left, top) = (self.camera.0 as usize, self.camera.1 as usize);
        (top + index / VIEW_WIDTH) * CANVAS_WIDTH + left + index % VIEW_WIDTH
    }
}

struct Picture {
    colors: Vec<[u8; 3]>,
    distance: Vec<u16>,
    taken: Vec<u16>,
}

impl Picture {
    fn new(pixels: usize) -> Self {
        Self { colors: vec![[0; 3]; pixels], distance: vec![u16::MAX; pixels], taken: vec![0; pixels] }
    }

    fn offer(&mut self, place: usize, color: [u8; 3], away: u16, moment: u16) {
        if away < self.distance[place] {
            (self.colors[place], self.distance[place], self.taken[place]) = (color, away, moment);
        }
    }
}

fn covers(mario: Option<(i32, i32)>, x: usize, y: usize) -> bool {
    mario.is_some_and(|(hat_x, hat_y)| {
        (hat_x - 18..=hat_x + 18).contains(&(x as i32)) && (hat_y - 14..=hat_y + 32).contains(&(y as i32))
    })
}

fn false_start(path: &[Option<(i32, i32)>]) -> Option<(usize, i32)> {
    let mut known = path.iter().enumerate().filter_map(|(step, &mario)| Some((step, mario?)));
    let (_, first) = known.next()?;
    let mut before = first;
    let (step, away) = known.find_map(|(step, mario)| {
        let away = apart(mario, before);
        before = mario;
        (mario.0.abs_diff(first.0) > STILL).then_some((step, away))
    })?;
    (away > JUMP).then_some((step, first.0))
}

fn piece_distance(left: usize, column: usize) -> u16 {
    let start = (left + column) / PIECE * PIECE;
    let whole = start >= left && start + PIECE <= left + VIEW_WIDTH;
    let away = if whole { (start - left).abs_diff(AHEAD_OF_MARIO) } else { VIEW_WIDTH + column.abs_diff(AHEAD_OF_MARIO) };
    away as u16
}

pub struct Builder {
    ahead: Picture,
    behind: Picture,
    terrain: Vec<i16>,
    camera: (i32, i32),
    speed: i32,
    moments: Vec<Moment>,
}

impl Default for Builder {
    fn default() -> Self {
        let pixels = CANVAS_WIDTH * CANVAS_HEIGHT;
        Self {
            ahead: Picture::new(pixels),
            behind: Picture::new(pixels),
            terrain: vec![UNSEEN; pixels],
            camera: FIRST_CAMERA,
            speed: 0,
            moments: Vec::new(),
        }
    }
}

impl Builder {
    pub fn add(&mut self, time: u32, view: View) {
        let marks = view.marks();
        let view = &view.without_sprites(&marks);
        if let Some(before) = self.moments.last() {
            let gap = (time.saturating_sub(before.time) / FRAME_TIME).clamp(1, LONGEST_GAP as u32) as i32;
            let ground = Ground { width: CANVAS_WIDTH, height: CANVAS_HEIGHT, terrain: &self.terrain };
            let near = (self.camera.0 + self.speed * gap, self.camera.1);
            let reach = (REACH.0 + 4 * (gap - 1), REACH.1 + 3 * (gap - 1));
            if let Some((_, x, y)) = ground.search(view, near, reach) {
                self.speed = ((x - self.camera.0) / gap).clamp(-FASTEST, FASTEST);
                self.camera = (x.clamp(0, (CANVAS_WIDTH - VIEW_WIDTH) as i32), y.clamp(0, (CANVAS_HEIGHT - VIEW_HEIGHT) as i32));
            }
        }
        let (left, top) = (self.camera.0 as usize, self.camera.1 as usize);
        let moment = u16::try_from(self.moments.len()).unwrap_or(u16::MAX);
        for row in 34..KEPT_BOTTOM {
            for column in 0..VIEW_WIDTH {
                let (here, there) = (row * VIEW_WIDTH + column, (top + row) * CANVAS_WIDTH + left + column);
                if self.terrain[there] == UNSEEN {
                    self.terrain[there] = view.terrain[here];
                }
                self.ahead.offer(there, view.colors[here], piece_distance(left, column), moment);
                self.behind.offer(there, view.colors[here], column.abs_diff(BEHIND_MARIO) as u16, moment);
            }
        }
        self.moments.push(Moment { time, camera: self.camera, marks });
    }

    fn fixed(&self) -> Vec<u8> {
        let pixels = CANVAS_WIDTH * CANVAS_HEIGHT;
        let (mut counts, mut totals) = (vec![[0_u16; 3]; pixels], vec![0_u16; pixels]);
        for moment in &self.moments {
            for (index, &mark) in moment.marks.iter().enumerate() {
                let place = moment.canvas_index(index);
                totals[place] += 1;
                for (count, flag) in counts[place].iter_mut().zip(FIXED) {
                    *count += u16::from(mark & flag != 0);
                }
            }
        }
        let often = |(counts, &total): (&[u16; 3], &u16)| {
            let flags = counts.iter().zip(FIXED).filter(|&(&count, _)| f32::from(count) > 0.45 * f32::from(total.max(1)));
            flags.fold(0, |all, (_, flag)| all | flag)
        };
        counts.iter().zip(&totals).map(often).collect()
    }

    fn marios(&self, fixed: &[u8]) -> Vec<Option<(i32, i32)>> {
        let mut choices: Vec<Vec<Candidate>> = self
            .moments
            .iter()
            .map(|moment| {
                let keep = |(index, &mark): (usize, &u8)| mark & !fixed[moment.canvas_index(index)];
                candidates(&moment.marks.iter().enumerate().map(keep).collect::<Vec<_>>(), moment.camera)
            })
            .collect();
        let mut path = self.chain(&choices);
        while let Some((until, column)) = false_start(&path) {
            for options in &mut choices[..until] {
                options.retain(|option| option.x.abs_diff(column) > STILL);
            }
            path = self.chain(&choices);
        }
        path
    }

    fn chain(&self, choices: &[Vec<Candidate>]) -> Vec<Option<(i32, i32)>> {
        let mut best: Vec<Vec<Chained>> = Vec::with_capacity(choices.len());
        for (step, options) in choices.iter().enumerate() {
            let line = options
                .iter()
                .map(|&option| {
                    let mut top = (option.score - SKIPPED_FRAME * step as f32, None);
                    for before in step.saturating_sub(25)..step {
                        let time = self.moments[step].time - self.moments[before].time;
                        for (other, &previous) in choices[before].iter().enumerate() {
                            let Some(cost) = travel_cost(option, previous, time) else {
                                continue;
                            };
                            let skipped = SKIPPED_FRAME * (step - before - 1) as f32;
                            let value = best[before][other].0 + option.score - skipped - cost;
                            if value > top.0 {
                                top = (value, Some((before, other)));
                            }
                        }
                    }
                    top
                })
                .collect();
            best.push(line);
        }
        let ends =
            best.iter().enumerate().flat_map(|(step, line)| line.iter().enumerate().map(move |(slot, end)| (step, slot, end.0)));
        let last = choices.len() as f32;
        let worth = |step: usize, score: f32| score - SKIPPED_FRAME * (last - step as f32);
        let mut node = ends.max_by(|a, b| worth(a.0, a.2).total_cmp(&worth(b.0, b.2))).map(|(step, slot, _)| (step, slot));
        let mut path = vec![None; choices.len()];
        while let Some((step, slot)) = node {
            path[step] = Some((choices[step][slot].x, choices[step][slot].y));
            node = best[step][slot].1;
        }
        path
    }

    pub fn finish(&self) -> Option<Section> {
        let index = |x: usize, y: usize| y * CANVAS_WIDTH + x;
        let seen = |x: usize, y: usize| self.terrain[index(x, y)] != UNSEEN;
        let rows: Vec<usize> = (0..CANVAS_HEIGHT).filter(|&y| (0..CANVAS_WIDTH).any(|x| seen(x, y))).collect();
        let columns: Vec<usize> = (0..CANVAS_WIDTH).filter(|&x| (0..CANVAS_HEIGHT).any(|y| seen(x, y))).collect();
        let (left, right) = (*columns.first()?, columns.last()? + 1);
        let (top, bottom) = (*rows.first()?, rows.last()? + 1);
        let fixed = self.fixed();
        let marios = self.marios(&fixed);
        let (mut colors, mut ground, mut flags) = (Vec::new(), Vec::new(), Vec::new());
        let color = |x: usize, y: usize| {
            let place = index(x, y);
            let mario = marios.get(usize::from(self.ahead.taken[place])).copied().flatten();
            if covers(mario, x, y) { self.behind.colors[place] } else { self.ahead.colors[place] }
        };
        for y in top..bottom {
            for x in left..right {
                let place = index(x, y);
                colors.push(color(x, y));
                ground.push(terrain(self.behind.colors[place]));
                flags.push(fixed[place] | (u8::from(self.terrain[place] != UNSEEN) * SEEN));
            }
        }
        let moved = |(x, y): (i32, i32)| (x - left as i32, y - top as i32);
        let path = self.moments.iter().zip(marios);
        let path = path.map(|(moment, mario)| Step { time: moment.time, camera: moved(moment.camera), mario: mario.map(moved) });
        Some(Section { width: right - left, height: bottom - top, colors, ground, flags, path: path.collect() })
    }
}

pub struct Guide {
    section: Section,
    scenery: Vec<u8>,
    terrain: Vec<i16>,
    camera: Option<(i32, i32)>,
    speed: i32,
    mario: Option<(Candidate, u32)>,
    is_seen: bool,
    doubted: Option<[(i32, i32); 2]>,
    lost: u32,
    suspected: Option<(i32, i32)>,
}

const GOOD: f32 = 14.0;
const WANDER: i32 = 24;
const AROUND: i32 = 16;
const BETWEEN_SEARCHES: u32 = 8;
const LONG_LOST: u32 = 64;

impl Guide {
    pub fn new(section: Section) -> Self {
        let known = |(&ground, &flags): (&u8, &u8)| if flags & SEEN == 0 { UNSEEN } else { i16::from(ground) };
        let terrain = section.ground.iter().zip(&section.flags).map(known).collect();
        let scenery = scenery(&section);
        Self {
            section,
            scenery,
            terrain,
            camera: None,
            speed: 0,
            mario: None,
            is_seen: false,
            doubted: None,
            lost: 0,
            suspected: None,
        }
    }

    pub fn camera(&self) -> Option<(i32, i32)> {
        self.camera
    }

    pub fn begin(&mut self) {
        self.camera = self.section.path.first().map(|step| step.camera);
        self.speed = 0;
        let start =
            self.section.path.iter().find_map(|step| step.mario.map(|(x, y)| (Candidate { score: 0.0, x, y }, step.time)));
        self.mario = start;
        self.is_seen = false;
        self.doubted = None;
        self.lost = 0;
        self.suspected = None;
    }

    fn cameras(&self) -> Option<(RangeInclusive<i32>, RangeInclusive<i32>)> {
        let range = |values: &dyn Fn(&Step) -> i32| {
            let ends = self.section.path.iter().map(values);
            Some(ends.clone().min()? - AROUND..=ends.max()? + AROUND)
        };
        Some((range(&|step| step.camera.0)?, range(&|step| step.camera.1)?))
    }

    fn look_everywhere(&mut self, view: &View) {
        let ground = Ground { width: self.section.width, height: self.section.height, terrain: &self.terrain };
        self.lost += 1;
        if let Some(suspected) = self.suspected.take() {
            if let Some((_, x, y)) = ground.search(view, suspected, REACH).filter(|found| found.0 < GOOD) {
                self.begin();
                self.camera = Some((x, y));
                self.mario = None;
            }
        } else if self.lost.is_multiple_of(if self.lost > LONG_LOST { LONG_LOST } else { BETWEEN_SEARCHES }) {
            self.suspected = self.cameras().and_then(|cameras| ground.locate(view, cameras));
        }
    }

    pub fn follow(&mut self, view: View, time: u32) -> Option<(i32, i32)> {
        let mut marks = view.marks();
        let view = &view.without_sprites(&marks);
        let ground = Ground { width: self.section.width, height: self.section.height, terrain: &self.terrain };
        let expected = self.camera.map(|(x, y)| (x + self.speed, y));
        let near = expected.and_then(|near| ground.search(view, near, (8, 5)));
        let found = near.filter(|found| found.0 < GOOD).or_else(|| {
            let step = self.section.path.get(self.section.path.partition_point(|step| step.time < time))?;
            ground.search(view, step.camera, (WANDER, LIFT)).filter(|found| found.0 < GOOD)
        });
        let Some((_, x, y)) = found else {
            self.look_everywhere(view);
            return None;
        };
        self.lost = 0;
        self.suspected = None;
        if let Some((before, _)) = self.camera {
            self.speed = (x - before).clamp(-FASTEST, FASTEST);
        }
        self.camera = Some((x, y));
        for (index, mark) in marks.iter_mut().enumerate() {
            let (column, row) = (x + (index % VIEW_WIDTH) as i32, y + (index / VIEW_WIDTH) as i32);
            let inside = column >= 0 && row >= 0 && column < self.section.width as i32 && row < self.section.height as i32;
            if inside {
                *mark &= !self.scenery[row as usize * self.section.width + column as usize];
            }
        }
        let worth = |option: &Candidate| match self.mario {
            Some((previous, seen_at)) => {
                travel_cost(*option, previous, time.saturating_sub(seen_at)).map_or(f32::MIN, |cost| option.score - cost)
            }
            None => option.score,
        };
        let options = candidates(&marks, (x, y));
        let is_near =
            |option: &Candidate| self.mario.is_none_or(|(before, _)| apart((option.x, option.y), (before.x, before.y)) <= JUMP);
        let likely = |options: &mut dyn Iterator<Item = Candidate>| {
            options.max_by(|a, b| worth(a).total_cmp(&worth(b))).filter(|option| worth(option) > 10.0)
        };
        let near = likely(&mut options.iter().copied().filter(is_near));
        let chosen = near.or_else(|| {
            let far = likely(&mut options.iter().copied())?;
            let here = (far.x, far.y);
            let first = match self.doubted {
                Some([first, latest]) if apart(here, latest) <= ONE_STEP => first,
                _ => here,
            };
            self.doubted = Some([first, here]);
            (apart(here, first) > STILL as f32).then_some(far)
        });
        if let Some(chosen) = chosen {
            self.mario = Some((chosen, time));
            self.is_seen = true;
            self.doubted = None;
        }
        self.mario.filter(|_| self.is_seen).map(|(mario, _)| (mario.x, mario.y))
    }
}

#[cfg(test)]
mod tests {
    use super::false_start;

    #[test]
    fn only_a_sudden_jump_marks_a_false_start() {
        let jumped = [None, Some((106, 104)), Some((106, 109)), None, Some((24, 81)), Some((28, 81))];
        assert_eq!(false_start(&jumped), Some((4, 106)));
        let two_blocks = [Some((104, 61)), Some((106, 79)), None, Some((22, 102))];
        assert_eq!(false_start(&two_blocks), Some((3, 104)));
        assert_eq!(false_start(&jumped[4..]), None);
        assert_eq!(false_start(&[Some((50, 100)), Some((50, 100)), Some((64, 100)), Some((120, 100))]), None);
    }
}
