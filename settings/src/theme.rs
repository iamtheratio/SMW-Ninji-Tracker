use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::words::say;
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, TextFormat, Ui, Vec2,
    pos2, vec2,
};

pub const SURFACE: Color32 = Color32::from_rgb(10, 25, 47);
pub const SIDEBAR: Color32 = Color32::from_rgb(7, 18, 35);
pub const SUNKEN: Color32 = Color32::from_rgb(23, 42, 69);
pub const CONTROL: Color32 = Color32::from_rgb(40, 58, 85);
pub const CONTROL_LIT: Color32 = Color32::from_rgb(57, 73, 101);
pub const INK: Color32 = Color32::from_rgb(230, 241, 255);
pub const QUIET: Color32 = Color32::from_rgb(136, 146, 176);
pub const ACCENT: Color32 = Color32::from_rgb(100, 255, 218);
const ACCENT_DIM: Color32 = Color32::from_rgb(46, 117, 115);
const ERROR: Color32 = Color32::from_rgb(255, 138, 138);

pub const WHOLE: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

const POPUP_CORNER: u8 = 8;
const BUTTON_PADDING: Vec2 = vec2(14.0, 8.0);
const NARROWEST_MENU: f32 = 140.0;
const HIDDEN: &str = "****************";
const ROW: f32 = 38.0;
const BUTTON: f32 = 96.0;
const DISPLAY: &str = "display";
const PREVIEW: &str = "preview";
const PREVIEW_REGULAR: &str = "preview regular";
const SYSTEM_FONTS: &str = "C:/Windows/Fonts";
pub const OVERLAY_FONTS: [(&str, &str, &str); 8] = [
    ("Segoe UI", "segoeuib.ttf", "segoeui.ttf"),
    ("Arial", "arialbd.ttf", "arial.ttf"),
    ("Bahnschrift", "bahnschrift.ttf", "bahnschrift.ttf"),
    ("Calibri", "calibrib.ttf", "calibri.ttf"),
    ("Consolas", "consolab.ttf", "consola.ttf"),
    ("Impact", "impact.ttf", "impact.ttf"),
    ("Trebuchet MS", "trebucbd.ttf", "trebuc.ttf"),
    ("Verdana", "verdanab.ttf", "verdana.ttf"),
];

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

pub fn preview(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(PREVIEW.into()))
}

pub fn written(size: f32, [bold, italics, underline]: [bool; 3], color: Color32) -> TextFormat {
    let family = if bold { PREVIEW } else { PREVIEW_REGULAR };
    let underline = if underline { Stroke::new((size * 0.06).max(1.0), color) } else { Stroke::NONE };
    TextFormat { font_id: FontId::new(size, FontFamily::Name(family.into())), color, italics, underline, ..Default::default() }
}

fn add(fonts: &mut FontDefinitions, family: FontFamily, file: &str) -> bool {
    let read = fs::read(Path::new(SYSTEM_FONTS).join(file));
    let found = read.is_ok();
    let mut names = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Ok(data) = read {
        fonts.font_data.insert(file.to_owned(), Arc::new(FontData::from_owned(data)));
        names.insert(0, file.to_owned());
    }
    fonts.families.insert(family, names);
    found
}

pub fn load_fonts(context: &egui::Context, overlay_font: &str) -> bool {
    let mut fonts = FontDefinitions::default();
    add(&mut fonts, FontFamily::Proportional, "segoeui.ttf");
    add(&mut fonts, FontFamily::Name(DISPLAY.into()), "seguisb.ttf");
    let known = OVERLAY_FONTS.iter().find(|(name, ..)| name.eq_ignore_ascii_case(overlay_font.trim()));
    let (family, thin) = (FontFamily::Name(PREVIEW.into()), FontFamily::Name(PREVIEW_REGULAR.into()));
    let shown = match known {
        Some((_, bold, regular)) => {
            let thin_found = add(&mut fonts, thin.clone(), regular) || add(&mut fonts, thin, bold);
            let bold_found = add(&mut fonts, family.clone(), bold) || add(&mut fonts, family, regular);
            thin_found && bold_found
        }
        None => {
            add(&mut fonts, family, "segoeuib.ttf");
            add(&mut fonts, thin, "segoeui.ttf");
            false
        }
    };
    context.set_fonts(fonts);
    shown
}

pub fn dress(context: &egui::Context) {
    context.set_theme(egui::Theme::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SUNKEN;
    visuals.window_stroke = Stroke::new(1.0, CONTROL_LIT);
    visuals.window_corner_radius = POPUP_CORNER.into();
    visuals.menu_corner_radius = POPUP_CORNER.into();
    visuals.extreme_bg_color = SUNKEN;
    visuals.faint_bg_color = Color32::from_rgb(16, 34, 58);
    visuals.error_fg_color = ERROR;
    visuals.selection.bg_fill = ACCENT_DIM;
    visuals.selection.stroke = Stroke::new(2.0, INK);
    visuals.slider_trailing_fill = true;
    visuals.widgets.noninteractive.fg_stroke.color = QUIET;
    visuals.widgets.noninteractive.bg_stroke.color = CONTROL;
    for (widget, fill) in [
        (&mut visuals.widgets.inactive, CONTROL),
        (&mut visuals.widgets.hovered, CONTROL_LIT),
        (&mut visuals.widgets.active, CONTROL_LIT),
        (&mut visuals.widgets.open, CONTROL_LIT),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.fg_stroke.color = INK;
        widget.corner_radius = 4.into();
        widget.expansion = 0.0;
    }
    context.set_visuals(visuals);
    context.all_styles_mut(|style| {
        for font in style.text_styles.values_mut() {
            font.size *= 1.2;
        }
        style.spacing.button_padding = BUTTON_PADDING;
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.slider_width = 180.0;
        style.spacing.menu_margin = 10.into();
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(display(30.0)).color(INK));
}

pub fn title_with(ui: &mut Ui, text: &str, state: &str) {
    ui.horizontal(|ui| {
        title(ui, text);
        state_label(ui, state);
    });
}

fn state_label(ui: &mut Ui, state: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.label(RichText::new(state).color(QUIET));
    });
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(22.0);
    ui.label(RichText::new(text).font(display(20.0)).color(INK));
    ui.add_space(2.0);
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(QUIET));
    ui.add_space(4.0);
}

pub fn step(ui: &mut Ui, name: &str, state: &str) {
    ui.add_space(26.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).font(display(20.0)).color(INK));
        state_label(ui, state);
    });
}

fn shown_location() -> egui::Id {
    egui::Id::unique("shown location")
}

pub fn hide_locations(ui: &Ui) {
    ui.data_mut(|data| data.remove::<String>(shown_location()));
}

fn eye(ui: &mut Ui, rect: Rect, open: bool) -> bool {
    let response = ui.interact(rect, ui.scope_id().with("eye"), Sense::click());
    let name = if open { say("Hide Location") } else { say("Show Location") };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let lit = response.hovered() || response.has_focus();
    let line = Stroke::new(1.6, if lit { INK } else { QUIET });
    let center = rect.center();
    let lid = |way: f32| -> Vec<egui::Pos2> {
        (-8..=8).map(|step| step as f32).map(|x| center + vec2(x, way * 5.5 * (1.0 - (x / 8.0).powi(2)))).collect()
    };
    ui.painter().line(lid(-1.0), line);
    ui.painter().line(lid(1.0), line);
    ui.painter().circle_filled(center, 2.5, line.color);
    if !open {
        ui.painter().line_segment([center + vec2(-7.0, 7.0), center + vec2(7.0, -7.0)], line);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect.shrink(3.0), 4.0, Stroke::new(2.0, INK), egui::StrokeKind::Inside);
    }
    response.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub fn location(ui: &mut Ui, place: Option<&str>, empty: &str, room_for_buttons: f32) {
    let width = (ui.available_width() - room_for_buttons).max(160.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    ui.painter().rect(rect, 4.0, SUNKEN, Stroke::new(1.0, CONTROL), egui::StrokeKind::Inside);
    let open = place.is_some_and(|place| ui.data(|data| data.get_temp::<String>(shown_location()).as_deref() == Some(place)));
    let text = if open { place.unwrap_or(empty) } else { place.map_or(empty, |_| HIDDEN) };
    let mut room = rect.shrink2(vec2(12.0, 0.0));
    if let Some(place) = place {
        let button = Rect::from_min_max(egui::pos2(rect.right() - ROW, rect.top()), rect.max);
        room.max.x = button.left();
        let corner = egui::UiBuilder::new().id_salt(place).max_rect(button);
        let clicked = eye(&mut ui.new_child(corner), button, open);
        if clicked && open {
            hide_locations(ui);
        } else if clicked {
            ui.data_mut(|data| data.insert_temp(shown_location(), place.to_owned()));
        }
    }
    let inside = egui::UiBuilder::new().max_rect(room).layout(egui::Layout::left_to_right(egui::Align::Center));
    let label = egui::Label::new(RichText::new(text).monospace().size(14.0).color(INK)).truncate().show_tooltip_when_elided(open);
    ui.new_child(inside).add(label);
}

pub fn row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), ROW);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(ROW);
        contents(ui);
    });
}

pub fn room_for(ui: &Ui, buttons: &[&str]) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let wide = |text: &&str| ui.painter().layout_no_wrap((*text).to_owned(), font.clone(), INK).size().x;
    let padding = 2.0 * ui.spacing().button_padding.x;
    buttons.iter().map(|text| (wide(text) + padding).max(BUTTON).ceil() + ui.spacing().item_spacing.x).sum()
}

pub fn row_button(ui: &mut Ui, text: &str) -> bool {
    ui.add(egui::Button::new(text).min_size(vec2(BUTTON, ROW))).clicked()
}

fn icon_button(ui: &mut Ui, name: &str, selected: bool, lines: &[&[(f32, f32)]]) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let is_lit = response.hovered() || response.has_focus();
    let (color, fill) = match (selected, is_lit) {
        (true, _) => (SUNKEN, ACCENT),
        (false, true) => (INK, CONTROL_LIT),
        (false, false) => (QUIET, Color32::TRANSPARENT),
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    for line in lines {
        let points = line.iter().map(|&(x, y)| rect.center() + vec2(x, y)).collect();
        ui.painter().line(points, Stroke::new(1.5, color));
    }
    response.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn trash_button(ui: &mut Ui, name: &str) -> egui::Response {
    let lines: [&[(f32, f32)]; 5] = [
        &[(-6.5, -4.0), (6.5, -4.0)],
        &[(-2.5, -4.0), (-2.5, -7.0), (2.5, -7.0), (2.5, -4.0)],
        &[(-5.0, -4.0), (-4.0, 7.0), (4.0, 7.0), (5.0, -4.0)],
        &[(-1.5, -1.0), (-1.5, 4.0)],
        &[(1.5, -1.0), (1.5, 4.0)],
    ];
    icon_button(ui, name, false, &lines)
}

pub fn view_button(ui: &mut Ui, name: &str) -> egui::Response {
    let curve =
        |points: u8, at: fn(f32) -> (f32, f32)| (0..=points).map(|step| at(f32::from(step) / f32::from(points))).collect();
    let lid: Vec<_> = curve(12, |along| (along * 16.0 - 8.0, -5.5 * (along * PI).sin()));
    let under: Vec<_> = lid.iter().map(|&(x, y)| (x, -y)).collect();
    let pupil: Vec<_> = curve(12, |along| (2.2 * (along * TAU).cos(), 2.2 * (along * TAU).sin()));
    icon_button(ui, name, false, &[&lid, &under, &pupil])
}

pub fn compare_button(ui: &mut Ui, name: &str, selected: bool) -> egui::Response {
    let lines: [&[(f32, f32)]; 4] = [
        &[(-7.0, -3.5), (7.0, -3.5)],
        &[(3.5, -7.0), (7.0, -3.5), (3.5, 0.0)],
        &[(7.0, 3.5), (-7.0, 3.5)],
        &[(-3.5, 0.0), (-7.0, 3.5), (-3.5, 7.0)],
    ];
    icon_button(ui, name, selected, &lines)
}

pub fn main_button(ui: &mut Ui, text: &str) -> bool {
    main_button_when(ui, true, text)
}

pub fn main_button_when(ui: &mut Ui, ready: bool, text: &str) -> bool {
    ui.add_enabled(ready, egui::Button::new(RichText::new(text).color(SUNKEN).strong()).fill(ACCENT)).clicked()
}

pub fn ask(ui: &Ui, title: &str, text: &str, action: &str) -> Option<bool> {
    ask_with(ui, title, action, true, |ui| {
        ui.label(RichText::new(text).color(QUIET));
    })
}

pub fn ask_with(ui: &Ui, title: &str, action: &str, ready: bool, contents: impl FnOnce(&mut Ui)) -> Option<bool> {
    let frame = egui::Frame::popup(ui.style()).inner_margin(24.0);
    let answer = egui::Modal::new(egui::Id::unique("question")).frame(frame).show(ui.ctx(), |ui| {
        ui.set_width(340.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(RichText::new(title).font(display(20.0)).color(INK));
        ui.add_space(10.0);
        contents(ui);
        ui.add_space(24.0);
        ui.horizontal(|ui| (main_button_when(ui, ready, action), ui.button(say("Cancel")).clicked())).inner
    });
    let (confirmed, cancelled) = answer.inner;
    (confirmed || cancelled || answer.should_close()).then_some(confirmed)
}

pub fn menu(ui: &mut Ui, name: &str, contents: impl FnOnce(&mut Ui)) {
    let roomy = |style: &mut egui::Style| {
        egui::containers::menu::menu_style(style);
        style.spacing.button_padding = BUTTON_PADDING;
        style.spacing.item_spacing.y = 2.0;
    };
    let config = egui::containers::menu::MenuConfig::new().style(roomy);
    egui::containers::menu::MenuButton::new(name).config(config).ui(ui, |ui| {
        ui.set_min_width(NARROWEST_MENU);
        contents(ui);
    });
}

pub fn choice(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let (color, fill) = if selected { (INK, CONTROL_LIT) } else { (QUIET, SURFACE) };
    ui.add(egui::Button::new(RichText::new(text).color(color)).fill(fill).selected(selected)).clicked()
}

pub fn page_link(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, text));
    let lit = selected || response.hovered();
    if lit {
        ui.painter().rect_filled(rect, 4.0, if selected { CONTROL_LIT } else { SUNKEN });
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(2.0, INK), egui::StrokeKind::Inside);
    }
    let color = if lit { INK } else { QUIET };
    ui.painter().text(rect.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, text, display(18.0), color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub fn duration(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{rest:02}") } else { format!("{minutes}:{rest:02}") }
}
