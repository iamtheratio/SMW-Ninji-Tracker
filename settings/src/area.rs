use std::io;
use std::sync::mpsc::Receiver;

use eframe::egui::{self, Color32, ColorImage, CursorIcon, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2, pos2, vec2};
use ninji_tracker::area::{Area, SMALLEST, Snapshot, WHOLE};

use crate::theme::{self, ACCENT, SURFACE, main_button, note};
use crate::{Window, in_background};

const REACH: f32 = 18.0;
const HANDLE: f32 = 6.0;
const DIMMED: Color32 = Color32::from_black_alpha(150);

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Corner(Pos2),
    Inside(Vec2),
}

pub struct Picker {
    waiting: Option<Receiver<io::Result<Snapshot>>>,
    picture: Option<TextureHandle>,
    chosen: Rect,
    grab: Option<Grab>,
}

impl Picker {
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }
}

fn to_rect(area: Area) -> Rect {
    let part = |value: u32| value as f32 / WHOLE as f32;
    Rect::from_min_size(pos2(part(area.left), part(area.top)), vec2(part(area.width), part(area.height)))
}

fn to_area(rect: Rect) -> Area {
    let whole = |value: f32| (value * WHOLE as f32).round().clamp(0.0, WHOLE as f32) as u32;
    let span = |start: f32, end: f32| {
        let size = (whole(end) - whole(start).min(whole(end))).max(SMALLEST);
        (whole(start).min(WHOLE - size), size)
    };
    let ((left, width), (top, height)) = (span(rect.left(), rect.right()), span(rect.top(), rect.bottom()));
    Area { left, top, width, height }
}

fn grabbed(chosen: Rect, pointer: Pos2, size: Vec2) -> Grab {
    let corners = [
        (chosen.left_top(), chosen.right_bottom()),
        (chosen.right_top(), chosen.left_bottom()),
        (chosen.left_bottom(), chosen.right_top()),
        (chosen.right_bottom(), chosen.left_top()),
    ];
    let away = |corner: Pos2| ((corner - pointer) * size).length();
    let near = corners.into_iter().filter(|&(corner, _)| away(corner) <= REACH);
    match near.min_by(|a, b| away(a.0).total_cmp(&away(b.0))) {
        Some((_, opposite)) => Grab::Corner(opposite),
        None if chosen.contains(pointer) => Grab::Inside(pointer - chosen.min),
        None => Grab::Corner(pointer),
    }
}

fn dragged(chosen: Rect, grab: Grab, pointer: Pos2) -> Rect {
    match grab {
        Grab::Corner(opposite) => Rect::from_two_pos(opposite, pointer.clamp(Pos2::ZERO, pos2(1.0, 1.0))),
        Grab::Inside(offset) => {
            let most = pos2(1.0, 1.0) - chosen.size();
            Rect::from_min_size((pointer - offset).clamp(Pos2::ZERO, most), chosen.size())
        }
    }
}

fn choose(ui: &mut Ui, picker: &mut Picker, picture: &TextureHandle) {
    let size = picture.resolution_vec2();
    let scale = (ui.available_width() / size.x).min(1.0);
    let (rect, response) = ui.allocate_exact_size(size * scale, Sense::drag());
    let inside = |at: Pos2| ((at - rect.min) / rect.size()).to_pos2();
    if response.drag_started()
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        picker.grab = Some(grabbed(picker.chosen, inside(pressed), rect.size()));
    }
    if let (Some(grab), Some(pointer)) = (picker.grab, response.interact_pointer_pos()) {
        picker.chosen = dragged(picker.chosen, grab, inside(pointer));
    }
    if response.drag_stopped() {
        picker.grab = None;
        picker.chosen = to_rect(to_area(picker.chosen));
    }
    let outside = |part: Pos2| rect.min + part.to_vec2() * rect.size();
    let shown = Rect::from_min_max(outside(picker.chosen.min), outside(picker.chosen.max));
    let painter = ui.painter_at(rect.expand(HANDLE));
    painter.image(picture.id(), rect, theme::WHOLE, Color32::WHITE);
    for dim in [
        Rect::from_min_max(rect.min, pos2(rect.right(), shown.top())),
        Rect::from_min_max(pos2(rect.left(), shown.bottom()), rect.max),
        Rect::from_min_max(pos2(rect.left(), shown.top()), shown.left_bottom()),
        Rect::from_min_max(shown.right_top(), pos2(rect.right(), shown.bottom())),
    ] {
        painter.rect_filled(dim, 0.0, DIMMED);
    }
    painter.rect_stroke(shown, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Middle);
    for corner in [shown.left_top(), shown.right_top(), shown.left_bottom(), shown.right_bottom()] {
        painter.circle(corner, HANDLE, ACCENT, Stroke::new(2.0, SURFACE));
    }
    if let Some(pointer) = response.hover_pos().map(inside) {
        let cursor = match grabbed(picker.chosen, pointer, rect.size()) {
            Grab::Inside(_) => CursorIcon::Move,
            Grab::Corner(_) => CursorIcon::Crosshair,
        };
        ui.set_cursor_icon(cursor);
    }
}

impl Window {
    pub fn look_at_video(&mut self, context: &egui::Context) {
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            self.problem = Some("Choose FFmpeg first.".to_owned());
            return;
        };
        self.problem = None;
        self.restart(context);
        let camera = self.config.camera.clone();
        let waiting = in_background(context, move || Snapshot::take(&ffmpeg, &camera));
        let chosen = self.config.area.map_or(Rect::from_min_max(pos2(0.1, 0.1), pos2(0.9, 0.9)), to_rect);
        self.picker = Some(Picker { waiting: Some(waiting), picture: None, chosen, grab: None });
    }

    pub fn check_snapshot(&mut self, context: &egui::Context) {
        let Some(picker) = &mut self.picker else { return };
        let Some(arrived) = picker.waiting.as_ref().and_then(|waiting| waiting.try_recv().ok()) else { return };
        picker.waiting = None;
        match arrived {
            Ok(Snapshot { width, height, color }) => {
                let image = ColorImage::from_rgb([width, height], &color);
                picker.picture = Some(context.load_texture("game video", image, egui::TextureOptions::LINEAR));
            }
            Err(error) => {
                self.picker = None;
                self.problem = Some(format!("Your game video could not be shown: {error}. Start it and try again."));
            }
        }
    }

    pub fn use_area(&mut self, area: Option<Area>, context: &egui::Context) {
        self.picker = None;
        if self.config.area != area {
            self.config.area = area;
            self.restart(context);
        }
    }

    pub fn choose_area(&mut self, ui: &mut Ui) {
        ui.add_space(10.0);
        let Some(mut picker) = self.picker.take() else {
            ui.horizontal(|ui| {
                let set = self.config.area.is_some();
                if ui.button(if set { "Change Game Area" } else { "Set Game Area" }).clicked() {
                    self.look_at_video(ui.ctx());
                }
                if set && ui.button("Use Whole Picture").clicked() {
                    self.use_area(None, ui.ctx());
                }
            });
            return;
        };
        let Some(picture) = picker.picture.clone() else {
            ui.label("Getting a picture of your video.");
            self.picker = Some(picker);
            return;
        };
        note(ui, "Drag the box around the game. Close is good enough.");
        choose(ui, &mut picker, &picture);
        let chosen = to_area(picker.chosen);
        self.picker = Some(picker);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if main_button(ui, "Save Game Area") {
                self.use_area(Some(chosen), ui.ctx());
            }
            if ui.button("Cancel").clicked() {
                self.picker = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_never_leaves_the_picture() {
        let start = Rect::from_min_max(pos2(0.2, 0.2), pos2(0.6, 0.7));
        let size = vec2(960.0, 540.0);
        let corner = grabbed(start, pos2(0.601, 0.699), size);
        assert!(corner == Grab::Corner(start.min));
        for pointer in [pos2(5.0, 5.0), pos2(-5.0, -5.0), pos2(0.21, 0.21)] {
            for grab in [corner, grabbed(start, pos2(0.4, 0.4), size), grabbed(start, pos2(0.9, 0.9), size)] {
                let area = to_area(dragged(start, grab, pointer));
                assert_eq!(Area::parse(&area.write()), Some(area));
            }
        }
        let area = Area { left: 123, top: 45, width: 678, height: 901 };
        assert_eq!(to_area(to_rect(area)), area);
    }
}
