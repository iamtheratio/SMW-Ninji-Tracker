use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Stdio};

use eframe::egui::{
    self, Color32, ColorImage, Painter, Pos2, RichText, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use ninji_tracker::config::Against;
use ninji_tracker::icons::{self, IMAGE_KINDS, Icon};
use ninji_tracker::level::{Level, SCREEN, Section};
use ninji_tracker::overlay::{LEVEL, remove_level};
use ninji_tracker::reader::COMPARE_LOG;
use ninji_tracker::recording::background;
use ninji_tracker::timer::clock;
use ninji_tracker::trace::{Point, Trace, trace_run};

use crate::Window;
use crate::theme::{ACCENT, CONTROL, INK, QUIET, SUNKEN, WHOLE, display, location, room_for, row_button, section, title};
use crate::watch::pick_video;
use crate::words::{self, failure, fill, say};

const LONGEST_REASON: u64 = 500;
const TILE: f32 = 56.0;
const BETWEEN_DOTS: f32 = 12.0;
const CLOSEST: f32 = 0.5;
const DARKER: f32 = 0.55;
const DOT: f32 = 1.5;

pub struct Study(Child);

impl Study {
    fn start(program: &Path, ffmpeg: &Path, video: &Path, folder: &Path) -> io::Result<Self> {
        let mut command = background(program);
        command.arg("study").arg(ffmpeg).arg(video).arg(folder);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map(Self)
    }
}

impl Drop for Study {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[derive(Clone)]
pub struct KnownLevel {
    pub recorded: Level,
    pub level: Level,
    pub pictures: Vec<TextureHandle>,
    pub lines: Vec<Trace>,
}

impl KnownLevel {
    pub fn load(folder: &Path, context: &egui::Context) -> Option<Self> {
        Level::load(&folder.join(LEVEL)).map(|level| Self::show(level, "level", context))
    }

    pub fn show(level: Level, name: &str, context: &egui::Context) -> Self {
        let picture = |(number, section): (usize, &Section)| {
            let image = ColorImage::from_rgb([section.width, section.height], section.filled_colors().as_flattened());
            context.load_texture(format!("{name}-{number}"), image, TextureOptions::LINEAR)
        };
        let pictures = level.sections.iter().enumerate().map(picture).collect();
        Self { recorded: level.run(), lines: trace_run(&level, &level), level, pictures }
    }

    pub fn follow_run(&mut self, run: Option<&Level>) {
        self.level.follow_run(run.unwrap_or(&self.recorded));
        self.lines = trace_run(&self.level, &self.level);
    }
}

fn icon_texture(folder: &Path, icon: &Icon, context: &egui::Context) -> Option<TextureHandle> {
    let image = ColorImage::from_rgba_unmultiplied([icons::SIZE; 2], &icon.pixels(folder)?);
    Some(context.load_texture(icon.name(), image, TextureOptions::LINEAR))
}

pub fn draw_path(painter: &Painter, trace: &Trace, tint: Color32, place: impl Fn(&[Point]) -> Vec<Pos2>) {
    for (number, lines) in trace.tries.iter().enumerate() {
        let has_died = number < trace.deaths.len();
        let tint = if has_died { tint.lerp_to_gamma(SUNKEN, DARKER) } else { tint };
        for mut points in lines.iter().map(|line| place(line)) {
            points.dedup_by(|next, kept| next.distance(*kept) < CLOSEST);
            if number == 0 {
                painter.line(points, Stroke::new(2.0, tint));
            } else {
                painter.extend(Shape::dotted_line(&points, tint, BETWEEN_DOTS, DOT));
            }
        }
    }
}

pub fn section_map(ui: &mut Ui, known: &KnownLevel, index: usize, scale: f32, with_path: bool) -> egui::Rect {
    let (section, picture) = (&known.level.sections[index], &known.pictures[index]);
    let (rect, _) = ui.allocate_exact_size(vec2(section.width as f32, section.height as f32) * scale, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.image(picture.id(), rect, WHOLE, Color32::WHITE);
    for screen in 0..=(section.width as i32 / SCREEN) {
        let x = rect.left() + (screen * SCREEN) as f32 * scale;
        painter.vline(x, rect.y_range(), Stroke::new(1.0, Color32::from_white_alpha(90)));
        painter.text(pos2(x + 5.0, rect.top() + 2.0), egui::Align2::LEFT_TOP, screen + 1, display(13.0), INK);
    }
    if !with_path {
        return rect;
    }
    draw_path(&painter, &known.lines[index], ACCENT, |points| {
        points.iter().map(|&(x, y)| rect.min + vec2(x as f32, y as f32) * scale).collect()
    });
    rect
}

impl Window {
    pub fn compare(&mut self, ui: &mut Ui) {
        title(ui, say("Compare"));
        ui.add_space(14.0);
        self.choose_comparison(ui);
        self.map_progress(ui);
        if let Some(known) = &self.now.level {
            section(ui, &fill("Finish {}", &[&clock(known.level.total)]));
            let widest = known.level.sections.iter().map(|section| section.width).max().unwrap_or(1);
            for index in 0..known.level.sections.len() {
                ui.add_space(6.0);
                ui.label(RichText::new(fill("Section {}", &[&(index + 1)])).color(QUIET));
                section_map(ui, known, index, ui.available_width() / widest as f32, true);
            }
            ui.add_space(10.0);
            let is_waiting = self.config.regenerate_map;
            ui.horizontal(|ui| {
                if ui.button(if is_waiting { say("Cancel") } else { say("Regenerate Map") }).clicked() {
                    self.config.regenerate_map = !is_waiting;
                }
                let text = if is_waiting {
                    say("Your map will be regenerated from your next finish.")
                } else {
                    say("Map looks wrong? Get a new one from your next finish. Your attempts and comparison stay the same.")
                };
                ui.label(RichText::new(text).color(QUIET));
            });
        }
        ui.columns(2, |sides| {
            for (runner, name) in [say("Your Icon"), say("Comparison Icon")].into_iter().enumerate() {
                section(&mut sides[runner], name);
                self.choose_icon(&mut sides[runner], runner);
            }
        });
        ui.add_space(20.0);
    }

    pub fn map_progress(&self, ui: &mut Ui) {
        if self.study.is_some() {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(say("Building the map from your video. This happens once."));
            });
        }
    }

    pub fn choose_recording(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let chosen = self.config.personal_best.as_ref().map(|path| path.display().to_string());
            let buttons = [say("Browse"), say("Remove")];
            let shown = if chosen.is_some() { &buttons[..] } else { &buttons[..1] };
            location(ui, chosen.as_deref(), say("No Recording"), room_for(ui, shown));
            if row_button(ui, say("Browse"))
                && let Some(path) = pick_video(None)
            {
                self.config.personal_best = Some(path);
                self.config.against = Against::Recording;
                self.forget_level(ui.ctx());
                self.start_study();
            }
            if chosen.is_some() && row_button(ui, say("Remove")) {
                self.config.personal_best = None;
                self.forget_level(ui.ctx());
            }
        });
    }

    fn choose_icon(&mut self, ui: &mut Ui, runner: usize) {
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (icon, picture) in &self.icons {
                let selected = self.config.look.icons[runner] == *icon;
                let (rect, response) = ui.allocate_exact_size(vec2(TILE, TILE), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, say(icon.name())));
                let lit = selected || response.hovered();
                ui.painter().rect_filled(rect, 6.0, if lit { CONTROL } else { SUNKEN });
                if selected || response.has_focus() {
                    ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                }
                match picture {
                    Some(picture) => {
                        ui.painter().image(picture.id(), rect.shrink(9.0), WHOLE, Color32::WHITE);
                    }
                    None => {
                        ui.painter().circle_filled(rect.center(), 9.0, INK);
                    }
                }
                if response.on_hover_text(say(icon.name())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(icon.clone());
                }
            }
        });
        if ui.push_id(runner, |ui| ui.horizontal(|ui| ui.button(say("Upload Image")).clicked()).inner).inner
            && let Some(ffmpeg) = &self.ffmpeg
            && let Some(image) = rfd::FileDialog::new().add_filter(say("Image"), &IMAGE_KINDS).pick_file()
        {
            match icons::import(ffmpeg, &image, &self.folder) {
                Ok(icon) => {
                    self.load_icons(ui.ctx());
                    self.saved = None;
                    chosen = Some(icon);
                }
                Err(error) => self.problem = Some(failure("That image could not be used: {}", &error)),
            }
        }
        if let Some(icon) = chosen {
            self.config.look.icons[runner] = icon;
        }
    }

    pub fn load_icons(&mut self, context: &egui::Context) {
        let library = icons::library(&self.folder);
        for (icon, default) in self.config.look.icons.iter_mut().zip(Icon::defaults()) {
            if !library.contains(icon) {
                *icon = default;
            }
        }
        self.icons = library.into_iter().map(|icon| (icon.clone(), icon_texture(&self.folder, &icon, context))).collect();
    }

    fn forget_level(&mut self, context: &egui::Context) {
        self.clear_run();
        self.now.level = None;
        self.config.regenerate_map = false;
        self.now.runs.clear();
        self.now.worst = None;
        self.problem = None;
        self.restart(context);
        remove_level(&self.folder);
    }

    pub fn start_study(&mut self) {
        let (Some(ffmpeg), Some(video)) = (&self.ffmpeg, &self.config.personal_best) else {
            return;
        };
        match Study::start(&self.program, ffmpeg, video, &self.folder) {
            Ok(study) => self.study = Some(study),
            Err(error) => self.problem = Some(failure("The recording could not be opened: {}", &error)),
        }
    }

    pub fn check_study(&mut self, context: &egui::Context) {
        let Some(Ok(Some(ended))) = self.study.as_mut().map(|study| study.0.try_wait()) else {
            return;
        };
        self.log.take_in("Compare", &self.folder.join(COMPARE_LOG), "The recording could not be read");
        let mut reason = String::new();
        if let Some(output) = self.study.take().and_then(|mut study| study.0.stdout.take()) {
            drop(output.take(LONGEST_REASON).read_to_string(&mut reason));
        }
        self.now.level = KnownLevel::load(&self.folder, context).filter(|_| ended.success());
        if self.now.level.is_none() {
            let reason = reason.trim();
            self.problem = Some(words::reason(if reason.is_empty() { "That recording could not be read." } else { reason }));
            return;
        }
        let look = &mut self.config.look;
        look.height = look.height.max(look.best_height());
        self.find_runs();
        self.restart(context);
    }
}
