use std::cell::Cell;
use std::fmt::Display;

use ninji_tracker::language::Language;

use crate::registry;

thread_local! {
    static CHOSEN: Cell<Language> = const { Cell::new(Language::English) };
}

pub fn speak(language: Language) {
    CHOSEN.set(language);
}

pub fn say(english: &str) -> &str {
    CHOSEN.get().say(english)
}

pub fn fill(english: &str, values: &[&dyn Display]) -> String {
    let mut pieces = say(english).split("{}");
    let mut text = pieces.next().unwrap_or_default().to_owned();
    for (piece, value) in pieces.zip(values) {
        text += &format!("{value}{piece}");
    }
    text
}

pub fn failure(english: &str, error: &impl Display) -> String {
    fill(english, &[&say(&error.to_string())])
}

pub fn reason(english: &str) -> String {
    let is_time = |letter: char| letter.is_ascii_digit() || letter == '.';
    let mut times = english.split(|letter| !is_time(letter)).map(|word| word.trim_end_matches('.'));
    match times.find(|word| word.contains('.')) {
        Some(time) => fill(&english.replacen(time, "{}", 1), &[&time]),
        None => say(english).to_owned(),
    }
}

pub fn of_windows() -> Language {
    let answer = registry(r"HKCU\Control Panel\International", Some("LocaleName")).unwrap_or_default();
    answer.split_whitespace().last().and_then(Language::from_code).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use ninji_tracker::attempts::Outcome;
    use ninji_tracker::control::Status;
    use ninji_tracker::look::{BESTS, Case, NUMBERS, STYLES};
    use ninji_tracker::overlay::LABELS;

    fn sources() -> Vec<String> {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folders = [here.join("src"), here.join("../src")];
        let files = folders.iter().flat_map(|folder| fs::read_dir(folder).unwrap()).map(|file| file.unwrap().path());
        files.filter(|file| !file.ends_with("words.rs")).map(|file| fs::read_to_string(file).unwrap()).collect()
    }

    fn spoken(source: &str) -> Vec<&str> {
        let calls = ["say(", "fill(", "failure("];
        let after = calls.iter().flat_map(|call| source.split(call).skip(1));
        after.filter_map(|text| text.trim_start().strip_prefix('"')?.split('"').next()).collect()
    }

    #[test]
    fn every_language_has_all_the_words() {
        let sources = sources();
        let spoken: Vec<&str> = sources.iter().flat_map(|source| spoken(source)).collect();
        assert!(spoken.len() > 150);
        let named = NUMBERS.into_iter().map(|(_, name)| name).chain(BESTS).chain(STYLES).chain(Case::ALL.map(|(_, name)| name));
        let named =
            named.chain(crate::PAGES.map(|(_, name)| name)).chain(crate::store::COLUMNS).chain(crate::setup::FFMPEG_STEPS);
        let named = named.chain([Outcome::Failed, Outcome::Finished].map(crate::store::result)).chain(LABELS);
        let named = named.chain([Status::WaitingForCamera, Status::LookingForTimer, Status::ClockCutOff].map(Status::text));
        let named = named.chain(["Capture Card", "Virtual Camera", "Mushroom", "Skull Platform"]);
        let needed: Vec<&str> = spoken.into_iter().chain(named).collect();
        for words in Language::ALL.into_iter().filter_map(Language::words) {
            let missing: Vec<_> = needed.iter().filter(|english| !words.contains_key(**english)).collect();
            assert!(missing.is_empty(), "{missing:#?}");
            for (english, said) in words {
                assert!(sources.iter().any(|source| source.contains(&format!("\"{english}\""))), "{english} is never used");
                assert_eq!(english.matches("{}").count(), said.matches("{}").count(), "{english}");
                assert!(!said.contains(['"', '\\']), "{said}");
            }
        }
    }

    #[test]
    fn values_land_in_the_sentence() {
        assert_eq!(fill("Step {} of {}", &[&2, &4]), "Step 2 of 4");
        speak(Language::German);
        assert_eq!(fill("Step {} of {}", &[&2, &4]), "Schritt 2 von 4");
        assert_eq!(say("Yoshi 2"), "Yoshi 2");
        let long = "That recording has a run longer than 99.99. Pick one with a faster run.";
        assert!(reason(long).contains("länger als 99.99 ist."));
        assert_eq!(reason("That recording is from another level."), "Diese Aufnahme ist aus einem anderen Level.");
    }
}
