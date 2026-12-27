use std::collections::HashMap;
use std::sync::OnceLock;

const GERMAN: &str = include_str!("../assets/languages/german.txt");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
}

type Words = HashMap<&'static str, &'static str>;

fn read(file: &'static str) -> Words {
    let mut lines = file.lines().filter(|line| !line.is_empty());
    std::iter::from_fn(|| lines.next().zip(lines.next())).collect()
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::German];

    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let short = code.split('-').next()?;
        Self::ALL.into_iter().find(|language| language.code().eq_ignore_ascii_case(short))
    }

    pub fn words(self) -> Option<&'static Words> {
        static READ: OnceLock<Words> = OnceLock::new();
        match self {
            Self::English => None,
            Self::German => Some(READ.get_or_init(|| read(GERMAN))),
        }
    }

    pub fn say(self, english: &str) -> &str {
        self.words().and_then(|words| words.get(english).copied()).unwrap_or(english)
    }
}
