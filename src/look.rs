use std::ops::RangeInclusive;

use crate::icons::Icon;
use crate::level::SCREEN;

pub const WIDTHS: RangeInclusive<u32> = 200..=1920;
pub const HEIGHTS: RangeInclusive<u32> = 80..=1080;
pub const TEXT_SIZES: RangeInclusive<u32> = 8..=120;
pub const NUMBERS: [(&str, &str); 4] =
    [("attempts", "Attempts"), ("failed", "Death + Resets"), ("finished", "Finishes"), ("played", "Time Played")];
pub const BESTS: [&str; 4] = ["Part 1 PB", "Part 2 PB", "SOB PB", "Full Run PB"];
const WIDE: u32 = 600;

pub const SCREENS: RangeInclusive<u32> = 1..=14;
pub const ICON_SIZES: RangeInclusive<u32> = 10..=120;
pub const CORNERS: RangeInclusive<u32> = 0..=60;

pub const LEVEL_HEIGHT: f32 = 184.0;
const CHART_HEIGHT: f32 = 70.0;
const ONE_LINE_CHART_HEIGHT: f32 = 50.0;
const ONE_LINE_EDGE: f32 = 14.0;
const MAP_SHARE: f32 = 0.75;
const LINE: f32 = 4.0;
const LEAST_ROOM: f32 = 30.0;
const BLANK_ABOVE: f32 = 0.21;
const BLANK_BELOW: f32 = 0.09;
const LONGEST_FONT: usize = 64;

pub const STYLES: [&str; 3] = ["Bold", "Italic", "Underline"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Title,
    Upper,
    Lower,
}

impl Case {
    pub const ALL: [(Self, &str); 3] = [(Self::Title, "Title Case"), (Self::Upper, "UPPERCASE"), (Self::Lower, "lowercase")];

    fn name(self) -> &'static str {
        match self {
            Self::Title => "none",
            Self::Upper => "uppercase",
            Self::Lower => "lowercase",
        }
    }

    pub fn apply(self, text: &str) -> String {
        match self {
            Self::Title => text.to_owned(),
            Self::Upper => text.to_uppercase(),
            Self::Lower => text.to_lowercase(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub width: u32,
    pub height: u32,
    pub one_line: bool,
    pub font: String,
    pub label_size: u32,
    pub number_size: u32,
    pub label_case: Case,
    pub label_style: [bool; 3],
    pub number_style: [bool; 3],
    pub label_color: [u8; 3],
    pub number_color: [u8; 3],
    pub accent_color: [u8; 3],
    pub background_color: [u8; 3],
    pub background_opacity: u32,
    pub shown: [bool; 4],
    pub bests: [bool; 4],
    pub map: bool,
    pub chart: bool,
    pub screens: u32,
    pub icon_size: u32,
    pub corner_radius: u32,
    pub icons: [Icon; 2],
}

impl Default for Look {
    fn default() -> Self {
        Self {
            width: 1080,
            height: 0,
            one_line: false,
            font: "Segoe UI".to_owned(),
            label_size: 26,
            number_size: 60,
            label_case: Case::Title,
            label_style: [true, false, false],
            number_style: [true, false, false],
            label_color: [136, 146, 176],
            number_color: [230, 241, 255],
            accent_color: [100, 255, 218],
            background_color: [10, 25, 47],
            background_opacity: 90,
            shown: [true; 4],
            bests: [true; 4],
            map: true,
            chart: true,
            screens: 0,
            icon_size: 26,
            corner_radius: 0,
            icons: Icon::defaults(),
        }
        .fitted()
    }
}

pub fn font_is_allowed(font: &str) -> bool {
    let plain = font.chars().all(|letter| letter.is_alphanumeric() || letter == ' ' || letter == '-');
    plain && !font.trim().is_empty() && font.chars().count() <= LONGEST_FONT
}

fn hex(color: [u8; 3]) -> String {
    let [red, green, blue] = color;
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn color(text: &str) -> Option<[u8; 3]> {
    let digits =
        text.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
    let part = |start: usize| u8::from_str_radix(&digits[start..start + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

fn choose(chosen: &mut [bool], marks: &str) -> Option<()> {
    if marks.len() != chosen.len() {
        return None;
    }
    for (chosen, mark) in chosen.iter_mut().zip(marks.bytes()) {
        *chosen = mark == b'1';
    }
    Some(())
}

fn within(text: &str, range: &RangeInclusive<u32>) -> Option<u32> {
    text.parse().ok().map(|number: u32| number.clamp(*range.start(), *range.end()))
}

fn count(chosen: &[bool]) -> usize {
    chosen.iter().filter(|&&chosen| chosen).count()
}

fn marks(chosen: &[bool]) -> String {
    chosen.iter().map(|&chosen| if chosen { '1' } else { '0' }).collect()
}

fn whole(height: f32) -> u32 {
    (height.ceil() as u32).clamp(*HEIGHTS.start(), *HEIGHTS.end())
}

fn quoted(text: &str) -> String {
    format!("\"{text}\"")
}

impl Look {
    fn is_wide(&self) -> bool {
        self.width >= WIDE
    }

    pub fn margin(&self) -> f32 {
        if self.is_wide() { 40.0 } else { 24.0 }
    }

    fn edge(&self) -> f32 {
        if self.one_line { ONE_LINE_EDGE } else { self.margin() }
    }

    fn between_rows(&self) -> f32 {
        if self.is_wide() { 28.0 } else { 16.0 }
    }

    pub fn caption_height(&self) -> f32 {
        self.label_size as f32 * if self.caption_is_on_chart() { 1.2 } else { 1.8 }
    }

    pub fn caption_is_on_chart(&self) -> bool {
        self.one_line && self.chart
    }

    fn caption_room(&self) -> f32 {
        if self.caption_is_on_chart() { 0.0 } else { self.caption_height() }
    }

    pub fn columns(&self) -> usize {
        if self.one_line {
            return (count(&self.shown) + count(&self.bests)).max(1);
        }
        let most = count(&self.shown).max(count(&self.bests)).max(1);
        if self.is_wide() { most } else { most.min(2) }
    }

    fn rows(&self) -> usize {
        if self.one_line {
            return usize::from(count(&self.shown) + count(&self.bests) > 0);
        }
        count(&self.bests).div_ceil(self.columns()) + count(&self.shown).div_ceil(self.columns())
    }

    pub fn text_top(&self) -> f32 {
        (self.edge() - self.label_size as f32 * BLANK_ABOVE).max(0.0)
    }

    fn text_bottom(&self) -> f32 {
        (self.edge() - self.number_size as f32 * BLANK_BELOW).max(0.0)
    }

    pub fn row_gap(&self) -> f32 {
        (self.between_rows() - self.label_size as f32 * BLANK_ABOVE - self.number_size as f32 * BLANK_BELOW).max(0.0)
    }

    pub fn text_height(&self) -> f32 {
        let rows = self.rows() as f32;
        let text = rows * (self.label_size + self.number_size) as f32 + (rows - 1.0) * self.row_gap();
        if rows > 0.0 { self.text_top() + text + self.text_bottom() } else { 0.0 }
    }

    fn map_room(&self) -> f32 {
        (self.height as f32 - LINE - self.text_height() - self.caption_room()).floor()
    }

    pub fn run_fits(&self) -> bool {
        (self.map || self.chart) && self.map_room() >= LEAST_ROOM
    }

    pub fn screens(&self) -> u32 {
        if self.screens == 0 { (self.width / 135).clamp(2, *SCREENS.end()) } else { self.screens }
    }

    fn widest_scale(&self) -> f32 {
        self.width as f32 / (self.screens() as f32 * SCREEN as f32)
    }

    fn tallest_map(&self) -> f32 {
        self.map_room() * if self.chart { MAP_SHARE } else { 1.0 }
    }

    pub fn map_scale(&self, level_height: f32) -> f32 {
        if self.map { self.widest_scale().min(self.tallest_map() / level_height) } else { 0.0 }
    }

    pub fn best_height(&self) -> u32 {
        let map = if self.map { LEVEL_HEIGHT * self.widest_scale() } else { 0.0 };
        let least_chart = if self.one_line { ONE_LINE_CHART_HEIGHT } else { CHART_HEIGHT };
        let chart = if self.chart { least_chart.max(map * (1.0 / MAP_SHARE - 1.0)) } else { 0.0 };
        let caption = if self.map || self.chart { self.caption_room() } else { 0.0 };
        whole(LINE + self.text_height() + caption + map + chart)
    }

    pub fn with_room_for_level(self) -> Self {
        if self.height == whole(LINE + self.text_height()) { self.fitted() } else { self }
    }

    pub fn fitted(self) -> Self {
        Self { height: self.best_height(), ..self }
    }

    pub fn lines(&self) -> String {
        [
            ("width", self.width.to_string()),
            ("height", self.height.to_string()),
            ("one-line", self.one_line.to_string()),
            ("font", self.font.clone()),
            ("label-size", self.label_size.to_string()),
            ("number-size", self.number_size.to_string()),
            ("label-case", self.label_case.name().to_owned()),
            ("label-style", marks(&self.label_style)),
            ("number-style", marks(&self.number_style)),
            ("label-color", hex(self.label_color)),
            ("number-color", hex(self.number_color)),
            ("accent-color", hex(self.accent_color)),
            ("background-color", hex(self.background_color)),
            ("background-opacity", self.background_opacity.to_string()),
            ("shown", marks(&self.shown)),
            ("bests", marks(&self.bests)),
            ("map", self.map.to_string()),
            ("chart", self.chart.to_string()),
            ("screens", self.screens.to_string()),
            ("icon-size", self.icon_size.to_string()),
            ("corner-radius", self.corner_radius.to_string()),
            ("your-icon", self.icons[0].name().to_owned()),
            ("comparison-icon", self.icons[1].name().to_owned()),
        ]
        .map(|(name, value)| format!("{name}={value}\n"))
        .concat()
    }

    pub fn set(&mut self, name: &str, value: &str) -> Option<()> {
        match name {
            "width" => self.width = within(value, &WIDTHS)?,
            "height" => self.height = within(value, &HEIGHTS)?,
            "one-line" => self.one_line = value.parse().ok()?,
            "font" if font_is_allowed(value) => self.font = value.to_owned(),
            "label-size" => self.label_size = within(value, &TEXT_SIZES)?,
            "number-size" => self.number_size = within(value, &TEXT_SIZES)?,
            "label-color" => self.label_color = color(value)?,
            "number-color" => self.number_color = color(value)?,
            "accent-color" => self.accent_color = color(value)?,
            "background-color" => self.background_color = color(value)?,
            "background-opacity" => self.background_opacity = within(value, &(0..=100))?,
            "map" => self.map = value.parse().ok()?,
            "chart" => self.chart = value.parse().ok()?,
            "screens" if value == "0" => self.screens = 0,
            "screens" => self.screens = within(value, &SCREENS)?,
            "icon-size" => self.icon_size = within(value, &ICON_SIZES)?,
            "corner-radius" => self.corner_radius = within(value, &CORNERS)?,
            "your-icon" => self.icons[0] = Icon::named(value)?,
            "comparison-icon" => self.icons[1] = Icon::named(value)?,
            "label-case" => self.label_case = Case::ALL.into_iter().find(|(case, _)| case.name() == value)?.0,
            "shown" => choose(&mut self.shown, value)?,
            "bests" => choose(&mut self.bests, value)?,
            "label-style" => choose(&mut self.label_style, value)?,
            "number-style" => choose(&mut self.number_style, value)?,
            _ => return None,
        }
        Some(())
    }

    pub fn script(&self) -> String {
        let font = if font_is_allowed(&self.font) { &self.font } else { "Segoe UI" };
        let [red, green, blue] = self.background_color;
        let background = format!("rgb({red} {green} {blue} / {}%)", self.background_opacity.min(100));
        let shown: Vec<String> =
            NUMBERS.iter().zip(self.shown).filter(|&(_, shown)| shown).map(|((name, _), _)| quoted(name)).collect();
        let values = [
            ("width", self.width.to_string()),
            ("height", self.height.to_string()),
            ("oneLine", self.one_line.to_string()),
            ("font", quoted(font)),
            ("labelSize", self.label_size.to_string()),
            ("numberSize", self.number_size.to_string()),
            ("labelCase", quoted(self.label_case.name())),
            ("labelStyle", format!("{:?}", self.label_style)),
            ("numberStyle", format!("{:?}", self.number_style)),
            ("label", quoted(&hex(self.label_color))),
            ("number", quoted(&hex(self.number_color))),
            ("accent", quoted(&hex(self.accent_color))),
            ("background", quoted(&background)),
            ("radius", self.corner_radius.to_string()),
            ("shown", format!("[{}]", shown.join(","))),
            ("bests", format!("{:?}", self.bests)),
            ("map", self.map.to_string()),
            ("chart", self.chart.to_string()),
            ("iconSize", self.icon_size.to_string()),
            ("columns", self.columns().to_string()),
            ("margin", self.margin().to_string()),
            ("textTop", self.text_top().to_string()),
            ("rowGap", self.row_gap().to_string()),
            ("textHeight", self.text_height().to_string()),
            ("captionHeight", self.caption_height().to_string()),
            ("captionOnChart", self.caption_is_on_chart().to_string()),
            ("room", self.map_room().to_string()),
            ("runFits", self.run_fits().to_string()),
            ("widestScale", self.widest_scale().to_string()),
            ("tallestMap", self.tallest_map().to_string()),
        ]
        .map(|(name, value)| format!("\"{name}\":{value}"));
        format!("look({{{}}});\n", values.join(","))
    }
}
