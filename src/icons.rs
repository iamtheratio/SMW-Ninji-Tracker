use std::fmt::Write;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Stdio;

use crate::files::replace_bytes;
use crate::recording::{file_address, quiet};

pub const SIZE: usize = 64;
pub const IMAGE_KINDS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "avif"];
const IMAGE_READERS: &str = "png_pipe,jpeg_pipe,webp_pipe,webp_anim,gif,mov,image2";
const BYTES: usize = SIZE * SIZE * 4;
const BUILT_IN: [(&str, &[u8; BYTES]); 4] = [
    ("Mario", include_bytes!("../assets/icons/mario.rgba")),
    ("Mushroom", include_bytes!("../assets/icons/mushroom.rgba")),
    ("Ninji", include_bytes!("../assets/icons/ninji.rgba")),
    ("Skull Platform", include_bytes!("../assets/icons/skull-platform.rgba")),
];
const FOLDER: &str = "icons";
const KIND: &str = "rgba";
const LONGEST_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon(String);

fn name_is_allowed(name: &str) -> bool {
    let plain = |letter: char| letter.is_alphanumeric() || letter == ' ' || letter == '-' || letter == '_';
    !name.trim().is_empty() && name.chars().count() <= LONGEST_NAME && name.chars().all(plain)
}

impl Icon {
    pub fn named(name: &str) -> Option<Self> {
        name_is_allowed(name).then(|| Self(name.to_owned()))
    }

    pub fn defaults() -> [Self; 2] {
        ["Mario", "Ninji"].map(|name| Self(name.to_owned()))
    }

    fn built_in(&self) -> Option<&'static [u8; BYTES]> {
        BUILT_IN.iter().find(|(name, _)| name.eq_ignore_ascii_case(&self.0)).map(|&(_, pixels)| pixels)
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    pub fn pixels(&self, folder: &Path) -> Option<Vec<u8>> {
        if let Some(pixels) = self.built_in() {
            return Some(pixels.to_vec());
        }
        let file = folder.join(FOLDER).join(format!("{}.{KIND}", self.0));
        fs::read(file).ok().filter(|pixels| pixels.len() == BYTES)
    }

    fn hex(&self, folder: &Path) -> String {
        let Some(pixels) = self.pixels(folder) else {
            return "null".to_owned();
        };
        let mut text = String::from("\"");
        for byte in pixels {
            let _ = write!(text, "{byte:02x}");
        }
        text + "\""
    }
}

pub fn library(folder: &Path) -> Vec<Icon> {
    let files = fs::read_dir(folder.join(FOLDER)).into_iter().flatten().flatten().map(|entry| entry.path());
    let wanted = files.filter(|file| file.extension().is_some_and(|kind| kind == KIND));
    let added = wanted.filter_map(|file| Icon::named(file.file_stem()?.to_str()?));
    let mut added: Vec<Icon> = added.filter(|icon| icon.built_in().is_none()).collect();
    added.sort_by_key(|icon| icon.0.to_lowercase());
    BUILT_IN.iter().map(|(name, _)| Icon((*name).to_owned())).chain(added).collect()
}

fn unused(folder: &Path, icon: Icon) -> Icon {
    let is_free = |icon: &Icon| icon.built_in().is_none() && !folder.join(FOLDER).join(format!("{}.{KIND}", icon.0)).exists();
    let short: String = icon.0.chars().take(LONGEST_NAME - 5).collect();
    let numbered = (2..10_000).map(|number| Icon(format!("{} {number}", short.trim())));
    std::iter::once(icon.clone()).chain(numbered).find(is_free).unwrap_or(icon)
}

pub fn import(ffmpeg: &Path, image: &Path, folder: &Path) -> io::Result<Icon> {
    let kind = image.extension().unwrap_or_default().to_ascii_lowercase();
    if !IMAGE_KINDS.iter().any(|known| kind == *known) {
        return Err(io::Error::other("pick a PNG, JPG, WebP, GIF or AVIF image"));
    }
    let given = image.file_stem().unwrap_or_default().to_string_lossy();
    let kept: String =
        given.chars().map(|letter| if name_is_allowed(&letter.to_string()) { letter } else { ' ' }).take(LONGEST_NAME).collect();
    let named = Icon::named(kept.trim()).unwrap_or_else(|| Icon("My Icon".to_owned()));
    let icon = unused(folder, named);
    let fit =
        format!("scale={SIZE}:{SIZE}:force_original_aspect_ratio=decrease,format=rgba,pad={SIZE}:{SIZE}:-1:-1:color=black@0");
    let output = quiet(ffmpeg)
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file", "-format_whitelist", IMAGE_READERS, "-i"])
        .arg(file_address(image))
        .args(["-frames:v", "1", "-vf", &fit, "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .output()?;
    if output.stdout.len() != BYTES {
        return Err(io::Error::other("the image could not be read"));
    }
    fs::create_dir_all(folder.join(FOLDER))?;
    replace_bytes(&folder.join(FOLDER).join(format!("{}.{KIND}", icon.0)), &output.stdout)?;
    Ok(icon)
}

pub fn script(folder: &Path, [you, comparison]: &[Icon; 2]) -> String {
    format!("icons({{\"you\":{},\"comparison\":{}}});\n", you.hex(folder), comparison.hex(folder))
}

#[cfg(test)]
mod tests {
    use super::{FOLDER, Icon, library, unused};

    #[test]
    fn a_new_icon_never_replaces_an_old_one() {
        let folder = std::env::temp_dir().join(format!("ninji-icons-{}", std::process::id()));
        std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
        let named = |name: &str| Icon(name.to_owned());
        assert_eq!(unused(&folder, named("mario")), named("mario 2"));
        assert_eq!(unused(&folder, named("Yoshi")), named("Yoshi"));
        std::fs::write(folder.join(FOLDER).join("Yoshi.rgba"), "").unwrap();
        assert_eq!(unused(&folder, named("Yoshi")), named("Yoshi 2"));
        let names: Vec<String> = library(&folder).into_iter().map(|icon| icon.0).collect();
        assert_eq!(names, ["Mario", "Mushroom", "Ninji", "Skull Platform", "Yoshi"]);
        assert!(Icon::defaults().iter().all(|icon| icon.pixels(&folder).is_some()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn icon_names_cannot_leave_the_folder() {
        assert!(Icon::named("Red Ninji").is_some());
        for name in ["", "..", "../a", "a\\b", "C:x", "a\nb", "a.b"] {
            assert_eq!(Icon::named(name), None);
        }
    }
}
