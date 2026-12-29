use eframe::egui::text::LayoutJob;
use eframe::egui::{Align, Align2, Color32, Painter, Pos2, Rect, Stroke, TextureHandle, pos2, vec2};
use ninji_tracker::level::{Level, SCREEN, Section};
use ninji_tracker::look::{LEVEL_HEIGHT, Look};
use ninji_tracker::progress::Spot;
use ninji_tracker::timeline::{Pace, SlowSpot, SlowSpots, settle};
use ninji_tracker::timer::clock;

use crate::compare::KnownLevel;
use crate::theme::{INK, QUIET, SIDEBAR, SURFACE, WHOLE, preview};
use crate::words::{fill, say};

const AHEAD: Color32 = Color32::from_rgb(74, 222, 128);
pub const BEHIND: Color32 = Color32::from_rgb(255, 92, 108);
const NO_MAP: &str = "Map will be generated after first completed run.";
const NO_LEVEL_SCREENS: usize = 20;

pub struct Run<'a> {
    pub known: &'a KnownLevel,
    pub spot: Option<Spot>,
    pub line: &'a [(usize, i32, i32)],
    pub worst: Option<SlowSpot>,
    pub slow: SlowSpots,
    pub icons: [Option<&'a TextureHandle>; 2],
}

pub fn mark(painter: &Painter, icon: Option<&TextureHandle>, at: Pos2, size: f32, ring: Option<Color32>) {
    if let Some(icon) = icon {
        if let Some(ring) = ring {
            painter.circle_stroke(at, size * 0.66, Stroke::new(3.0, ring));
        }
        painter.image(icon.id(), Rect::from_center_size(at, vec2(size, size)), WHOLE, Color32::WHITE);
    } else {
        painter.circle(at, size * 0.3, ring.unwrap_or(INK), Stroke::new(2.0, SURFACE));
    }
}

pub fn color(gap: Option<i32>) -> Color32 {
    if gap.unwrap_or(0) > 0 { BEHIND } else { AHEAD }
}

pub fn start(level: &Level, index: usize) -> f32 {
    level.sections[..index].iter().map(|section| section.width).sum::<usize>() as f32
}

pub fn rival(level: &Level, time: u32) -> Option<(usize, (i32, i32))> {
    let begun = |section: &Section| section.path.first().is_some_and(|step| step.time <= time);
    let index = level.sections.iter().rposition(begun).unwrap_or(0);
    let section = level.sections.get(index)?;
    Some((index, section.mario_at(time)?))
}

pub fn settled(line: &[(usize, i32, i32)], sections: usize, is_over: bool) -> Vec<(usize, Pace)> {
    let latest = line.last().map_or(0, |&(section, ..)| section);
    let of = |section: usize| {
        let gaps: Vec<_> = line.iter().filter(|spot| spot.0 == section).map(|&(_, x, gap)| (x, gap)).collect();
        settle(&gaps, is_over || section < latest, None).into_iter().map(move |pace| (section, pace))
    };
    (0..sections).flat_map(of).collect()
}

impl Run<'_> {
    fn bands(&self) -> Vec<(SlowSpot, Color32, String)> {
        let known = |spot: &SlowSpot| spot.section < self.known.level.sections.len();
        let text = |spot: &SlowSpot| format!("+{} {}", clock(spot.loss.unsigned_abs()), say(spot.why.text()));
        let current = self.slow.into_iter().flatten().filter(known);
        let last = self.worst.filter(known).filter(|worst| !current.clone().any(|spot| spot.is_near(worst)));
        let last = last.map(|spot| (spot, QUIET, format!("{} {}", say("Last Finish"), text(&spot))));
        last.into_iter().chain(current.map(|spot| (spot, BEHIND, text(&spot)))).collect()
    }

    fn paces(&self) -> Vec<(usize, Pace)> {
        settled(self.line, self.known.level.sections.len(), self.spot.is_none())
    }

    fn tone(&self, gap: Option<i32>) -> Color32 {
        if self.paces().last().is_some_and(|(_, pace)| !pace.is_settled) { QUIET } else { color(gap) }
    }

    fn left(&self, scale: f32, width: f32) -> f32 {
        let level = &self.known.level;
        let live = self.spot.filter(|spot| spot.section < level.sections.len()).map(|spot| (spot.section, spot.x));
        let (section, x) = live.or_else(|| rival(level, 0).map(|(section, (x, _))| (section, x))).unwrap_or((0, 0));
        let center = (start(level, section) + x as f32) * scale;
        (center - width * 0.4).clamp(0.0, (start(level, level.sections.len()) * scale - width).max(0.0))
    }
}

fn draw_map(painter: &Painter, area: Rect, run: &Run, scale: f32, size: f32) {
    let level = &run.known.level;
    let painter = painter.with_clip_rect(area);
    let live = run.spot.filter(|spot| spot.section < level.sections.len());
    let Some(here) = live.map(|spot| (spot.section, (spot.x, spot.y))).or_else(|| rival(level, 0)) else {
        return;
    };
    let left = run.left(scale, area.width());
    let place =
        |(index, (x, y)): (usize, (i32, i32))| area.min + vec2((start(level, index) + x as f32) * scale - left, y as f32 * scale);
    let label = (area.height() * 0.14).clamp(10.0, 16.0);
    for (index, (section, picture)) in level.sections.iter().zip(&run.known.pictures).enumerate() {
        let drawn = vec2(section.width as f32, section.height as f32) * scale;
        painter.image(picture.id(), Rect::from_min_size(place((index, (0, 0))), drawn), WHOLE, Color32::WHITE);
        for screen in section.screens() {
            let x = place((index, (screen * SCREEN, 0))).x;
            if screen > 0 {
                painter.vline(x, area.y_range(), Stroke::new(1.0, Color32::from_white_alpha(110)));
            } else if index > 0 {
                painter.vline(x, area.y_range(), Stroke::new(3.0, INK));
            }
            painter.text(pos2(x + 7.0, area.top() + 4.0), Align2::LEFT_TOP, screen + 1, preview(label), SURFACE);
            painter.text(pos2(x + 6.0, area.top() + 3.0), Align2::LEFT_TOP, screen + 1, preview(label), INK);
        }
    }
    let mut written: Vec<Rect> = Vec::new();
    for (SlowSpot { section, from, to, .. }, tint, text) in run.bands() {
        let [from, to] = [from, to].map(|x| place((section, (x, 0))).x);
        painter.rect_filled(Rect::from_x_y_ranges(from..=to, area.y_range()), 0.0, tint.gamma_multiply(0.35));
        for edge in [from, to] {
            painter.vline(edge, area.y_range(), Stroke::new(2.0, tint));
        }
        let size = painter.layout_no_wrap(text.clone(), preview(label), INK).size();
        let mut spot = Align2::CENTER_BOTTOM.anchor_size(pos2((from + to) / 2.0, area.bottom() - 3.0), size);
        while written.iter().any(|other| other.expand2(vec2(4.0, -1.0)).intersects(spot)) {
            spot = spot.translate(vec2(0.0, -size.y));
        }
        written.push(spot);
        painter.text(spot.min + vec2(1.0, 1.0), Align2::LEFT_TOP, &text, preview(label), SURFACE);
        painter.text(spot.min, Align2::LEFT_TOP, text, preview(label), INK);
    }
    if let Some(best) = rival(level, live.map_or(0, |spot| spot.time)) {
        mark(&painter, run.icons[1], place(best), size, None);
    }
    mark(&painter, run.icons[0], place(here), size, Some(run.tone(live.and_then(|spot| spot.gap))));
}

fn draw_chart(painter: &Painter, area: Rect, look: &Look, run: &Run, zoom: f32) {
    let painter = painter.with_clip_rect(area);
    let sections = &run.known.level.sections;
    let whole = area.width() / start(&run.known.level, sections.len()).max(1.0);
    let scale = if look.map { zoom } else { whole };
    let (level, line, left) = (&run.known.level, run.paces(), run.left(scale, area.width()));
    let across = |index: usize, x: i32| area.left() + (start(level, index) + x as f32) * scale - left;
    let most = line.iter().map(|(_, pace)| pace.gap.abs()).max().unwrap_or(0).max(50) as f32;
    let down = |gap: i32| area.center().y + gap as f32 / most * (area.height() / 2.0 - 6.0);
    let faint = QUIET.gamma_multiply(0.25);
    for (index, section) in level.sections.iter().enumerate() {
        for screen in 1..=(section.width as i32 / SCREEN) {
            painter.vline(across(index, screen * SCREEN), area.y_range(), Stroke::new(1.0, faint));
        }
        if index > 0 {
            painter.vline(across(index, 0), area.y_range(), Stroke::new(3.0, faint));
        }
    }
    for (SlowSpot { section, from, to, .. }, tint, _) in run.bands() {
        let from = across(section, from);
        let band = Rect::from_x_y_ranges(from..=across(section, to).max(from + 4.0), area.y_range());
        painter.rect_filled(band, 0.0, tint.gamma_multiply(0.35));
    }
    let middle = [pos2(area.left(), area.center().y), pos2(area.right(), area.center().y)];
    painter.extend(eframe::egui::Shape::dashed_line(&middle, Stroke::new(1.5, QUIET), 5.0, 4.0));
    for pair in line.windows(2) {
        let [from, to] = [pair[0], pair[1]].map(|(index, pace)| pos2(across(index, pace.x), down(pace.gap)));
        let tint = if pair[1].1.is_settled { color(Some(pair[1].1.gap)) } else { QUIET };
        painter.line_segment([from, to], Stroke::new(2.5, tint));
    }
}

fn draw_caption(painter: &Painter, area: Rect, size: f32, spot: Spot, tone: Color32) {
    let font = preview(size);
    let place = fill("Section {}, Screen {}", &[&(spot.section + 1), &spot.screen()]);
    painter.text(area.left_center(), Align2::LEFT_CENTER, place, font.clone(), INK);
    if let Some(gap) = spot.gap {
        let sign = match gap.signum() {
            1 => "+",
            -1 => "-",
            _ => "",
        };
        let text = format!("{sign}{}", clock(gap.unsigned_abs()));
        painter.text(area.right_center(), Align2::RIGHT_CENTER, text, font, tone);
    }
}

fn split(area: Rect, look: &Look, scale: f32, tallest: f32) -> (f32, [Rect; 3]) {
    let zoom = look.map_scale(tallest) * scale;
    let (map, below) = area.split_top_bottom_at_y(area.top() + tallest * zoom);
    let (caption, rest) = below.split_top_bottom_at_y(below.top() + look.caption_height() * scale);
    (zoom, [map, caption, if look.caption_is_on_chart() { below } else { rest }])
}

pub fn draw_waiting(painter: &Painter, area: Rect, look: &Look, scale: f32) {
    let (zoom, [map, _, chart]) = split(area, look, scale, LEVEL_HEIGHT);
    if look.chart {
        let section = Section { width: NO_LEVEL_SCREENS * SCREEN as usize, ..Section::default() };
        let level = Level { total: 0, sections: vec![section] };
        let known = KnownLevel { recorded: level.run(), level, pictures: Vec::new(), lines: Vec::new() };
        let run = Run { known: &known, spot: None, line: &[], worst: None, slow: SlowSpots::default(), icons: [None; 2] };
        draw_chart(painter, chart, look, &run, zoom);
    }
    if !look.map {
        return;
    }
    painter.rect_filled(map, 0.0, SIDEBAR);
    let room = map.width() - 2.0 * look.margin() * scale;
    let mut job = LayoutJob::simple(say(NO_MAP).to_owned(), preview(look.label_size as f32 * scale), INK, room);
    job.halign = Align::Center;
    let lines = painter.layout_job(job);
    painter.galley(pos2(map.center().x, map.center().y - lines.size().y / 2.0), lines, INK);
}

pub fn draw(painter: &Painter, area: Rect, look: &Look, scale: f32, run: &Run) {
    let tallest = run.known.level.tallest();
    let (zoom, [map, caption, chart]) = split(area, look, scale, tallest);
    if look.map {
        draw_map(painter, map, run, zoom, look.icon_size as f32 * scale);
    }
    if look.chart {
        draw_chart(painter, chart, look, run, zoom);
    }
    if let Some(spot) = run.spot {
        draw_caption(
            painter,
            caption.shrink2(vec2(look.margin() * scale, 0.0)),
            look.label_size as f32 * scale,
            spot,
            run.tone(spot.gap),
        );
    }
}
