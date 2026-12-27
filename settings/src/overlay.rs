use std::f32::consts::FRAC_PI_2;
use std::io::{self, Write};
use std::ops::RangeInclusive;
use std::path::Path;
use std::process::Stdio;

use eframe::egui::{self, Align, Color32, Layout, Rect, Sense, Ui, Vec2, pos2, vec2};
use ninji_tracker::bests::{Bests, SUM_OF_BEST};
use ninji_tracker::config::read_time;
use ninji_tracker::look::{
    BESTS, CORNERS, Case, HEIGHTS, ICON_SIZES, Look, NUMBERS, SCREENS, STYLES, TEXT_SIZES, WIDTHS, font_is_allowed,
};
use ninji_tracker::overlay::PAGE_NAME;
use ninji_tracker::recording::background;
use ninji_tracker::timer::clock;

use crate::Window;
use crate::map::{self, Run};
use crate::theme::{self, OVERLAY_FONTS, duration, location, note, room_for, row, row_button, section};
use crate::words::{failure, fill, say};

const STAGE: Color32 = theme::SIDEBAR;
const STAGE_MARGIN: f32 = 20.0;
pub const GOLD: Color32 = Color32::from_rgb(255, 210, 74);
const ARC_STEPS: u8 = 24;
const ROW: f32 = 38.0;
const DIVIDER: f32 = 2.0;

fn grid(ui: &mut Ui, name: &str, contents: impl FnOnce(&mut Ui)) {
    egui::Grid::new(name).num_columns(2).min_col_width(110.0).spacing([18.0, 10.0]).show(ui, contents);
}

fn number(ui: &mut Ui, label: &str, value: &mut u32, range: RangeInclusive<u32>) {
    let name = ui.label(label);
    ui.allocate_ui_with_layout(vec2(270.0, ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.add(egui::Slider::new(value, range.clone()).show_value(false)).labelled_by(name.id);
        ui.add(egui::DragValue::new(value).range(range)).labelled_by(name.id);
    });
    ui.end_row();
}

fn styles(ui: &mut Ui, label: &str, chosen: &mut [bool; 3]) {
    ui.label(label);
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            for (name, on) in STYLES.into_iter().zip(chosen) {
                ui.checkbox(on, say(name));
            }
        });
    });
    ui.end_row();
}

fn color(ui: &mut Ui, label: &str, value: &mut [u8; 3]) {
    let name = ui.label(label);
    ui.color_edit_button_srgb(value).labelled_by(name.id);
    ui.end_row();
}

fn copy(text: &str) -> io::Result<()> {
    let mut clip = background(Path::new("C:/Windows/System32/clip.exe")).stdin(Stdio::piped()).spawn()?;
    let encoded: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    if let Some(mut input) = clip.stdin.take() {
        input.write_all(&encoded)?;
    }
    if clip.wait()?.success() { Ok(()) } else { Err(io::Error::other("Windows refused the copy")) }
}

fn solid([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

fn stage(ui: &mut Ui, look: &Look, tallest: f32) -> (Rect, egui::Painter) {
    let width = ui.available_width();
    let scale = ((width - 2.0 * STAGE_MARGIN) / look.width as f32).min(1.0);
    let height = (look.height as f32 * scale + 2.0 * STAGE_MARGIN).min(tallest);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, STAGE);
    (rect, painter)
}

type Cell<'a> = (&'a str, String, Color32);

fn write(painter: &egui::Painter, area: Rect, look: &Look, scale: f32, from_top: bool, groups: &[Vec<Cell>; 2]) {
    let (label, value) = (look.label_size as f32 * scale, look.number_size as f32 * scale);
    let layout = |text: String, format| painter.layout_job(egui::text::LayoutJob::single_section(text, format));
    let lay_out = |(name, text, tint): &Cell| {
        let heading = theme::written(label, look.label_style, solid(look.label_color));
        let number = theme::written(value, look.number_style, *tint);
        [layout(look.label_case.apply(name), heading), layout(text.clone(), number)]
    };
    let [bests, counts] = groups;
    let rows: Vec<Vec<_>> = if look.one_line {
        vec![counts.iter().chain(bests).map(lay_out).collect()]
    } else {
        let lines = groups.iter().flat_map(|cells| cells.chunks(look.columns()));
        lines.map(|cells| cells.iter().map(lay_out).collect()).collect()
    };
    let divided = look.one_line && !counts.is_empty() && !bests.is_empty();
    let divider = if divided { DIVIDER * scale } else { 0.0 };
    let mut widths = vec![0.0_f32; look.columns()];
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = cell.iter().map(|galley| galley.size().x).fold(*width, f32::max);
        }
    }
    let inside = area.shrink2(vec2(look.margin() * scale, 0.0));
    let spare = (inside.width() - widths.iter().sum::<f32>() - divider).max(0.0);
    let gaps = widths.len() - 1 + usize::from(divided);
    let (first, between) = if gaps > 0 { (0.0, spare / gaps as f32) } else { (spare / 2.0, 0.0) };
    let step = label + value + look.row_gap() * scale;
    let height = rows.len() as f32 * step - look.row_gap() * scale;
    let mut top = if from_top { area.top() + look.text_top() * scale } else { area.center().y - height / 2.0 };
    for row in rows {
        let mut left = inside.left() + first;
        for (index, (cell, width)) in row.into_iter().zip(&widths).enumerate() {
            if divided && index == counts.len() {
                let line = Rect::from_min_size(pos2(left, top), vec2(divider, label + value));
                painter.rect_filled(line, 0.0, solid(look.label_color).gamma_multiply(0.4));
                left += divider + between;
            }
            for (galley, middle) in cell.into_iter().zip([top + label / 2.0, top + label + value / 2.0]) {
                painter.galley(pos2(left + width / 2.0, middle) - galley.size() / 2.0, galley, Color32::WHITE);
            }
            left += width + between;
        }
        top += step;
    }
}

fn draw(
    painter: &egui::Painter,
    area: Rect,
    look: &Look,
    values: &[String; 4],
    (bests, golden): (Bests, [bool; 4]),
    run: Option<&Run>,
) {
    let (width, height) = (look.width as f32, look.height as f32);
    let scale = (area.width() / width).min(area.height() / height).min(1.0);
    let panel = Rect::from_center_size(area.center(), vec2(width, height) * scale);
    let [red, green, blue] = look.background_color;
    let opacity = (look.background_opacity.min(100) * 255 / 100) as u8;
    painter.rect_filled(panel, 0.0, Color32::from_rgba_unmultiplied(red, green, blue, opacity));
    let line = Rect::from_min_max(pos2(panel.left(), panel.bottom() - 4.0 * scale), panel.max);
    painter.rect_filled(line, 0.0, solid(look.accent_color));

    let content = Rect::from_min_max(panel.min, line.right_top());
    let mut text = content;
    if look.run_fits() {
        text.set_height(look.text_height() * scale);
        let below = Rect::from_min_max(text.left_bottom(), content.max);
        match run {
            Some(run) => map::draw(painter, below, look, scale, run),
            None => map::draw_waiting(painter, below, look, scale),
        }
    }
    let plain = solid(look.number_color);
    let times = (0..BESTS.len()).filter(|&index| look.bests[index]).map(|index| {
        let time = bests[index].map_or_else(|| "--".to_owned(), clock);
        (say(BESTS[index]), time, if golden[index] { GOLD } else { plain })
    });
    let counts = NUMBERS.iter().zip(values).zip(look.shown).filter(|&(_, shown)| shown);
    let counts = counts.map(|((&(_, name), value), _)| (say(name), value.clone(), plain));
    write(&painter.with_clip_rect(panel), text, look, scale, look.run_fits(), &[times.collect(), counts.collect()]);
    round_corners(painter, panel, look.corner_radius as f32 * scale);
}

fn round_corners(painter: &egui::Painter, panel: Rect, radius: f32) {
    let radius = radius.min(panel.width() / 2.0).min(panel.height() / 2.0);
    if radius <= 0.0 {
        return;
    }
    let outside = panel.expand(1.0);
    let corners = [
        (panel.right_bottom(), outside.right_bottom()),
        (panel.left_bottom(), outside.left_bottom()),
        (panel.left_top(), outside.left_top()),
        (panel.right_top(), outside.right_top()),
    ];
    for (turn, (corner, beyond)) in (0_u8..).zip(corners) {
        let middle = corner + (panel.center() - corner) / (panel.size() / 2.0) * radius;
        let arc: Vec<egui::Pos2> = (0..=ARC_STEPS)
            .map(|step| f32::from(turn) + f32::from(step) / f32::from(ARC_STEPS))
            .map(|quarters| middle + radius * Vec2::angled(quarters * FRAC_PI_2))
            .collect();
        let mut mask = egui::Mesh::default();
        mask.colored_vertex(beyond, STAGE);
        for &point in &arc {
            mask.colored_vertex(point, STAGE);
        }
        for step in 1..=u32::from(ARC_STEPS) {
            mask.add_triangle(0, step, step + 1);
        }
        painter.add(mask);
        painter.line(arc, egui::Stroke::new(1.0, STAGE));
    }
}

impl Window {
    pub fn preview(&mut self, ui: &mut Ui, tallest: f32) {
        let values = self.report.map(|report| report.counts).map_or_else(
            || ["0", "0", "0", "0:00"].map(str::to_owned),
            |counts| {
                let [attempts, failed, finished] =
                    [counts.attempts, counts.failed, counts.finished].map(|count| count.to_string());
                [attempts, failed, finished, duration(counts.played_seconds)]
            },
        );
        let (rect, painter) = stage(ui, &self.config.look, tallest);
        let run = self.level.as_ref().map(|known| Run {
            known,
            spot: self.spot,
            line: &self.line,
            worst: self.worst,
            slow: self.slow,
            icons: [self.icon(0), self.icon(1)],
        });
        draw(
            &painter,
            rect.shrink(STAGE_MARGIN),
            &self.config.look,
            &values,
            (self.bests(), self.records.golden()),
            run.as_ref(),
        );
        if !self.font_previewed {
            ui.label(say("The preview can't show this font. Your streaming app will use it if it's installed."));
        }
    }

    pub fn overlay(&mut self, ui: &mut Ui) {
        section(ui, say("Browser Source"));
        self.browser_source(ui);

        section(ui, say("Show"));
        let look = &mut self.config.look;
        let parts = |look: &Look| (look.shown, look.bests, look.map, look.chart);
        let before = parts(look);
        egui::Grid::new("show").spacing([28.0, 10.0]).show(ui, |ui| {
            for (label, shown) in BESTS.iter().zip(&mut look.bests) {
                ui.checkbox(shown, say(label));
            }
            ui.end_row();
            for ((_, label), shown) in NUMBERS.iter().zip(&mut look.shown) {
                ui.checkbox(shown, say(label));
            }
            ui.end_row();
            ui.checkbox(&mut look.map, say("Level Map"));
            ui.checkbox(&mut look.chart, say("Pace Chart"));
        });
        if parts(look) != before {
            look.height = look.best_height();
        }

        if self.config.game_bests.is_none() {
            self.personal_bests(ui);
        }

        ui.columns(2, |sides| {
            self.size(&mut sides[0]);
            self.level_map(&mut sides[1]);
        });
        section(ui, say("Text and Colors"));
        ui.columns(2, |sides| {
            self.text(&mut sides[0]);
            self.colors(&mut sides[1]);
        });
        if !font_is_allowed(&self.font) {
            ui.label(say("Use letters, numbers, spaces and hyphens in the font name."));
        } else if self.config.look.font != self.font {
            self.config.look.font.clone_from(&self.font);
            self.font_previewed = theme::load_fonts(ui.ctx(), &self.font);
        }
        ui.add_space(10.0);
        if ui.button(say("Use Default Look")).clicked() {
            let look = Look { icons: self.config.look.icons.clone(), ..Look::default() };
            self.config.look = look.fitted();
            self.font.clone_from(&self.config.look.font);
            self.font_previewed = theme::load_fonts(ui.ctx(), &self.font);
        }
        ui.add_space(20.0);
    }

    fn size(&mut self, ui: &mut Ui) {
        section(ui, say("Size"));
        ui.horizontal(|ui| {
            for (label, width, label_size, number_size, one_line) in [
                (say("Wide Strip"), 1080, 26, 60, false),
                (say("Bottom Bar"), 1920, 20, 40, true),
                (say("Side Panel"), 300, 15, 34, false),
            ] {
                if ui.button(label).clicked() {
                    let look = Look { width, label_size, number_size, one_line, screens: 0, ..self.config.look.clone() };
                    self.config.look = look.fitted();
                }
            }
        });
        let look = &mut self.config.look;
        grid(ui, "size", |ui| {
            number(ui, say("Width"), &mut look.width, WIDTHS);
            number(ui, say("Height"), &mut look.height, HEIGHTS);
            number(ui, say("Corner Radius"), &mut look.corner_radius, CORNERS);
        });
    }

    fn level_map(&mut self, ui: &mut Ui) {
        section(ui, say("Level Map"));
        let look = &mut self.config.look;
        grid(ui, "map", |ui| {
            let mut screens = look.screens();
            number(ui, say("Screens Shown"), &mut screens, SCREENS);
            if screens != look.screens() {
                look.screens = screens;
                look.height = look.best_height();
            }
            number(ui, say("Icon Size"), &mut look.icon_size, ICON_SIZES);
        });
    }

    fn text(&mut self, ui: &mut Ui) {
        let look = &mut self.config.look;
        grid(ui, "text", |ui| {
            let name = ui.label(say("Font"));
            ui.allocate_ui_with_layout(vec2(270.0, ROW), Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.font).desired_width(130.0)).labelled_by(name.id);
                egui::ComboBox::from_id_salt("fonts").selected_text(say("Pick a Font")).show_ui(ui, |ui| {
                    for (font, ..) in OVERLAY_FONTS {
                        ui.selectable_value(&mut self.font, font.to_owned(), font);
                    }
                });
            });
            ui.end_row();
            ui.label(say("Label Case"));
            let chosen = Case::ALL.into_iter().find(|&(case, _)| case == look.label_case).map_or("", |(_, name)| say(name));
            egui::ComboBox::from_id_salt("case").selected_text(chosen).show_ui(ui, |ui| {
                for (case, name) in Case::ALL {
                    ui.selectable_value(&mut look.label_case, case, say(name));
                }
            });
            ui.end_row();
            styles(ui, say("Label Style"), &mut look.label_style);
            styles(ui, say("Number Style"), &mut look.number_style);
            number(ui, say("Label Size"), &mut look.label_size, TEXT_SIZES);
            number(ui, say("Number Size"), &mut look.number_size, TEXT_SIZES);
        });
    }

    fn colors(&mut self, ui: &mut Ui) {
        let look = &mut self.config.look;
        grid(ui, "colors", |ui| {
            color(ui, say("Labels"), &mut look.label_color);
            color(ui, say("Numbers"), &mut look.number_color);
            color(ui, say("Bottom Line"), &mut look.accent_color);
            color(ui, say("Background"), &mut look.background_color);
            number(ui, say("Opacity (%)"), &mut look.background_opacity, 0..=100);
        });
    }

    fn personal_bests(&mut self, ui: &mut Ui) {
        section(ui, say("Personal Bests"));
        note(ui, say("These are read from the top left of your game. Type them here if your video hides that corner."));
        row(ui, |ui| {
            for (index, label) in BESTS.into_iter().enumerate().filter(|&(index, _)| index != SUM_OF_BEST) {
                let name = ui.label(say(label));
                let tracked = self.tracked_bests[index].map_or_else(|| "--".to_owned(), clock);
                let text = &mut self.typed_bests[index];
                let typed = ui.add(egui::TextEdit::singleline(text).hint_text(tracked).desired_width(64.0)).labelled_by(name.id);
                if typed.changed() {
                    self.config.bests[index] = read_time(text);
                }
                ui.add_space(12.0);
            }
        });
        if self.typed_bests.iter().any(|text| !text.trim().is_empty() && read_time(text).is_none()) {
            ui.label(say("Type each time in seconds, like 29.86."));
        }
    }

    pub fn browser_source(&mut self, ui: &mut Ui) {
        let place = self.folder.join(PAGE_NAME).display().to_string();
        let Look { width, height, .. } = self.config.look;
        note(
            ui,
            &fill("Add a Browser source, tick Local file and paste this in. Set it to {} wide and {} high.", &[&width, &height]),
        );
        ui.horizontal(|ui| {
            let copied = self.copied_at.is_some_and(|at| at.elapsed().as_secs() < 3);
            let name = if copied { say("Copied") } else { say("Copy") };
            location(ui, Some(&place), "", room_for(ui, &[name]));
            if row_button(ui, name) {
                match copy(&place) {
                    Ok(()) => self.copied_at = Some(std::time::Instant::now()),
                    Err(error) => self.problem = Some(failure("The location could not be copied: {}", &error)),
                }
            }
        });
    }
}
