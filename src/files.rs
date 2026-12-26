use std::fs;
use std::io;
use std::path::Path;
use std::str::FromStr;
use std::thread;
use std::time::Duration;

const TRIES: u32 = 5;
const BETWEEN_TRIES: Duration = Duration::from_millis(100);

pub fn replace(file: &Path, text: &str) -> io::Result<()> {
    replace_bytes(file, text.as_bytes())
}

pub fn replace_bytes(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let draft = file.with_extension("tmp");
    fs::write(&draft, bytes)?;
    fs::rename(draft, file)
}

fn read_small(file: &Path, largest: u64) -> io::Result<String> {
    match fs::metadata(file) {
        Ok(details) if details.len() > largest => Err(io::ErrorKind::InvalidData.into()),
        Ok(_) => fs::read_to_string(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

pub fn set_aside(file: &Path) -> io::Result<()> {
    fs::rename(file, file.with_extension("old"))
}

pub fn read_or_set_aside(file: &Path, largest: u64) -> io::Result<String> {
    let mut tries = 1;
    loop {
        match read_small(file, largest) {
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                set_aside(file)?;
                return Ok(String::new());
            }
            Err(_) if tries < TRIES => {
                tries += 1;
                thread::sleep(BETWEEN_TRIES);
            }
            read => return read,
        }
    }
}

pub fn numbers<T: FromStr, const COUNT: usize>(text: &str) -> Option<[T; COUNT]> {
    text.split(',').map(|part| part.parse().ok()).collect::<Option<Vec<T>>>()?.try_into().ok()
}
