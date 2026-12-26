use eframe::egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, TextureHandle, pos2, vec2};
use ninji_tracker::level::{Level, SCREEN, Section};
use ninji_tracker::look::Look;
use ninji_tracker::progress::Spot;
use ninji_tracker::timer::clock;

use crate::compare::KnownLevel;
use crate::theme::{INK, QUIET, SURFACE, WHOLE, preview};

const AHEAD: Color32 = Color32::from_rgb(74, 222, 128);
const BEHIND: Color32 = Color32::from_rgb(255, 92, 108);

pub struct Run<'a> {
    pub known: &'a KnownLevel,
    pub spot: Option<Spot>,
    pub line: &'a [(usize, i32, i32)],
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

fn start(level: &Level, index: usize) -> f32 {
    level.sections[..index].iter().map(|section| section.width).sum::<usize>() as f32
}

pub fn rival(level: &Level, time: u32) -> Option<(usize, (i32, i32))> {
    let begun = |section: &Section| section.path.first().is_some_and(|step| step.time <= time);
    let index = level.sections.iter().rposition(begun).unwrap_or(0);
    let section = level.sections.get(index)?;
    Some((index, section.mario_at(time)?))
}

fn draw_map(painter: &Painter, area: Rect, run: &Run, scale: f32, size: f32) {
    let level = &run.known.level;
    let painter = painter.with_clip_rect(area);
    let live = run.spot.filter(|spot| spot.section < level.sections.len());
    let Some(here) = live.map(|spot| (spot.section, (spot.x, spot.y))).or_else(|| rival(level, 0)) else {
        return;
    };
    let total = start(level, level.sections.len()) * scale;
    let center = (start(level, here.0) + here.1.0 as f32) * scale;
    let left = (center - area.width() * 0.4).clamp(0.0, (total - area.width()).max(0.0));
    let place =
        |(index, (x, y)): (usize, (i32, i32))| area.min + vec2((start(level, index) + x as f32) * scale - left, y as f32 * scale);
    let label = (area.height() * 0.14).clamp(10.0, 16.0);
    for (index, (section, picture)) in level.sections.iter().zip(&run.known.pictures).enumerate() {
        let drawn = vec2(section.width as f32, section.height as f32) * scale;
        painter.image(picture.id(), Rect::from_min_size(place((index, (0, 0))), drawn), WHOLE, Color32::WHITE);
        for screen in (0..).take_while(|screen| screen * SCREEN + SCREEN / 4 < section.width as i32) {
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
    if let Some(best) = rival(level, live.map_or(0, |spot| spot.time)) {
        mark(&painter, run.icons[1], place(best), size, None);
    }
    mark(&painter, run.icons[0], place(here), size, Some(color(live.and_then(|spot| spot.gap))));
}

fn draw_chart(painter: &Painter, area: Rect, level: &Level, line: &[(usize, i32, i32)]) {
    let painter = painter.with_clip_rect(area);
    let total = start(level, level.sections.len()).max(1.0);
    let across = |index: usize, x: i32| area.left() + (start(level, index) + x as f32) / total * area.width();
    let most = line.iter().map(|&(.., gap)| gap.abs()).max().unwrap_or(0).max(50) as f32;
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
    let middle = [pos2(area.left(), area.center().y), pos2(area.right(), area.center().y)];
    painter.extend(eframe::egui::Shape::dashed_line(&middle, Stroke::new(1.5, QUIET), 5.0, 4.0));
    let sections = level.sections.len();
    for pair in line.windows(2).filter(|pair| pair.iter().all(|&(index, ..)| index < sections)) {
        let [from, to] = [pair[0], pair[1]].map(|(index, x, gap)| pos2(across(index, x), down(gap)));
        painter.line_segment([from, to], Stroke::new(2.5, color(Some(pair[1].2))));
    }
}

fn draw_caption(painter: &Painter, area: Rect, size: f32, spot: Spot) {
    let font = preview(size);
    let place = format!("Section {}, Screen {}", spot.section + 1, spot.screen());
    painter.text(area.left_center(), Align2::LEFT_CENTER, place, font.clone(), INK);
    if let Some(gap) = spot.gap {
        let sign = match gap.signum() {
            1 => "+",
            -1 => "-",
            _ => "",
        };
        let text = format!("{sign}{}", clock(gap.unsigned_abs()));
        painter.text(area.right_center(), Align2::RIGHT_CENTER, text, font, color(Some(gap)));
    }
}

pub fn draw(painter: &Painter, area: Rect, look: &Look, scale: f32, run: &Run) {
    let tallest = run.known.level.sections.iter().map(|section| section.height).max().unwrap_or(1) as f32;
    let zoom = look.map_scale(tallest) * scale;
    let (map, below) = area.split_top_bottom_at_y(area.top() + tallest * zoom);
    let (caption, chart) = below.split_top_bottom_at_y(below.top() + look.caption_height() * scale);
    if look.map {
        draw_map(painter, map, run, zoom, look.icon_size as f32 * scale);
    }
    if let Some(spot) = run.spot {
        draw_caption(painter, caption.shrink2(vec2(look.margin() * scale, 0.0)), look.label_size as f32 * scale, spot);
    }
    if look.chart {
        draw_chart(painter, chart, &run.known.level, run.line);
    }
}
