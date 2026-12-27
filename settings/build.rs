use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

const ICON: &str = "../assets/icon.ico";
const PICTURE: u16 = 3;
const GROUP: u16 = 14;
const HEADER: u32 = 32;
const LISTED: usize = 16;

fn add(resources: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) -> Result<(), Box<dyn Error>> {
    resources.extend(u32::try_from(data.len())?.to_le_bytes());
    resources.extend(HEADER.to_le_bytes());
    for word in [u16::MAX, kind, u16::MAX, id] {
        resources.extend(word.to_le_bytes());
    }
    resources.extend([0; 16]);
    resources.extend(data);
    resources.resize(resources.len().next_multiple_of(4), 0);
    Ok(())
}

fn number(entry: &[u8], at: usize) -> Result<usize, Box<dyn Error>> {
    Ok(usize::try_from(u32::from_le_bytes(entry[at..at + 4].try_into()?))?)
}

fn resources_of(icon: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut resources = Vec::new();
    add(&mut resources, 0, 0, &[])?;
    let count = usize::from(icon[4]);
    let mut group = icon[..6].to_vec();
    for (id, entry) in (1..).zip(icon[6..6 + count * LISTED].chunks_exact(LISTED)) {
        let (length, start) = (number(entry, 8)?, number(entry, 12)?);
        add(&mut resources, PICTURE, id, &icon[start..start + length])?;
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    add(&mut resources, GROUP, 1, &group)?;
    Ok(resources)
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ICON}");
    let file = PathBuf::from(env::var("OUT_DIR")?).join("icon.res");
    fs::write(&file, resources_of(&fs::read(ICON)?)?)?;
    println!("cargo:rustc-link-arg-bins={}", file.display());
    Ok(())
}
