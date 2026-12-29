use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use ninji_tracker::attempts::{Ending, Outcome};
use ninji_tracker::bests::Bests;
use ninji_tracker::control::{Ended, Reached};
use ninji_tracker::library::Moment;
use ninji_tracker::timer::clock;
use rusqlite::{Connection, OptionalExtension, Result, Row, params};

use crate::matching::Known;
use crate::unix_seconds;
use crate::zone::Zone;

const TABLES: &str = "
    PRAGMA trusted_schema = OFF;
    CREATE TABLE IF NOT EXISTS sessions (id INTEGER PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS attempts (
        id INTEGER PRIMARY KEY,
        session INTEGER NOT NULL REFERENCES sessions (id),
        ended_at INTEGER,
        minutes_behind_utc INTEGER NOT NULL,
        finished INTEGER NOT NULL,
        time INTEGER,
        section INTEGER,
        screen INTEGER,
        removed INTEGER NOT NULL DEFAULT 0,
        day TEXT,
        part_one INTEGER,
        source TEXT,
        level INTEGER
    );
    CREATE TABLE IF NOT EXISTS levels (
        id INTEGER PRIMARY KEY,
        season INTEGER NOT NULL,
        number INTEGER NOT NULL,
        kept TEXT NOT NULL DEFAULT '',
        session INTEGER REFERENCES sessions (id),
        active INTEGER NOT NULL DEFAULT 0,
        UNIQUE (season, number)
    );";
const BESTS: &str = "
    SELECT min(part_one), min(CASE WHEN finished THEN time - part_one END), min(CASE WHEN finished THEN time END)
    FROM attempts WHERE removed = 0 AND coalesce(ended_at, 0) >= ?1 AND level IS ?2";
const ATTEMPTS: &str = "
    SELECT id, nullif(session, 0), coalesce(strftime('%Y-%m-%d %H:%M:%S', ended_at - minutes_behind_utc * 60, 'unixepoch'), day), finished, time,
        section, screen, source, ended_at, minutes_behind_utc, part_one
    FROM attempts WHERE removed = 0 AND level IS ?1 ORDER BY coalesce(ended_at, 0), id";
const KNOWN: &str = "
    SELECT id, finished, time, part_one, ended_at, removed, level IS ?1 FROM attempts WHERE ended_at IS NOT NULL ORDER BY ended_at, id";
const FROM_RECORDINGS: i64 = 0;
const BACKUP: &str = "attempts-before-levels.db";
const FIRST_LEVEL: (u32, u32) = (8, 1);
const SECOND_LEVEL: (u32, u32) = (8, 2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelName {
    pub id: i64,
    pub season: u32,
    pub number: u32,
}

pub const COLUMNS: [&str; 11] =
    ["Attempt", "Session", "Date", "Result", "P1", "P2", "Timer", "Frames", "Section", "Screen", "Played On"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: i64,
    pub session: Option<i64>,
    pub date: Option<String>,
    pub outcome: Outcome,
    pub time: Option<u32>,
    pub part_one: Option<u32>,
    pub reached: Option<Reached>,
    pub source: Option<String>,
    pub ended: Option<Moment>,
}

impl Attempt {
    pub fn part_two(&self) -> Option<u32> {
        let time = self.time.filter(|_| self.outcome == Outcome::Finished)?;
        time.checked_sub(self.part_one?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Csv,
    Json,
}

pub const MISSED: &str = "--";

pub fn shown(time: Option<u32>) -> String {
    time.map_or_else(|| MISSED.to_owned(), clock)
}

pub const fn result(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Failed => "Death or Reset",
        Outcome::Finished => "Finish",
    }
}

pub fn frames(time: Option<u32>) -> Option<u32> {
    time.map(|time| time / 2)
}

fn read(row: &Row) -> Result<Attempt> {
    let outcome = if row.get(3)? { Outcome::Finished } else { Outcome::Failed };
    let (section, screen): (Option<u32>, Option<u32>) = (row.get(5)?, row.get(6)?);
    let reached = section.zip(screen).map(|(section, screen)| Reached { section, screen });
    let (id, session, date, time, source) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(4)?, row.get(7)?);
    let (ended_at, minutes_behind_utc): (Option<i64>, i32) = (row.get(8)?, row.get(9)?);
    let ended = ended_at.map(|unix| Moment { unix, minutes_behind_utc });
    let part_one = row.get(10)?;
    Ok(Attempt { id, session, date, outcome, time, part_one, reached, source, ended })
}

#[derive(Clone, Copy, Debug)]
pub struct Recorded {
    pub ended: Ended,
    pub ended_at: Option<i64>,
    pub known: Option<i64>,
}

fn read_known(row: &Row) -> Result<Known> {
    let outcome = if row.get(1)? { Outcome::Finished } else { Outcome::Failed };
    let (id, time, part_one) = (row.get(0)?, row.get(2)?, row.get(3)?);
    Ok(Known { id, outcome, time, part_one, unix: row.get(4)?, removed: row.get(5)?, is_here: row.get(6)? })
}

pub struct Store {
    connection: Connection,
    session: i64,
    zone: Zone,
    level: Option<i64>,
}

fn has_column(connection: &Connection, name: &str) -> Result<bool> {
    let query = "SELECT count(*) > 0 FROM pragma_table_info('attempts') WHERE name = ?1";
    connection.query_row(query, [name], |row| row.get(0))
}

fn back_up(connection: &Connection, file: &Path) -> std::result::Result<(), Box<dyn Error>> {
    let backup = file.with_file_name(BACKUP);
    if backup.exists() || !has_column(connection, "id")? || has_column(connection, "level")? {
        return Ok(());
    }
    let draft = backup.with_extension("tmp");
    drop(fs::remove_file(&draft));
    connection.execute("VACUUM INTO ?1", [draft.to_string_lossy()])?;
    fs::rename(draft, backup)?;
    Ok(())
}

pub fn local_time() -> Option<String> {
    let clock = Connection::open_in_memory().ok()?;
    let now = unix_seconds(SystemTime::now())?;
    let now = now - i64::from(Zone::here().behind_utc_at(now)) * 60;
    clock.query_row("SELECT strftime('%Y-%m-%d %H:%M:%S', ?1, 'unixepoch')", [now], |row| row.get(0)).ok()
}

impl Store {
    pub fn open(file: &Path) -> std::result::Result<Self, Box<dyn Error>> {
        let connection = Connection::open(file)?;
        back_up(&connection, file)?;
        Ok(Self::prepare(connection, Zone::here())?)
    }

    fn prepare(connection: Connection, zone: Zone) -> Result<Self> {
        connection.execute_batch(TABLES)?;
        for (name, added) in [
            ("day", "ALTER TABLE attempts ADD COLUMN day TEXT"),
            ("part_one", "ALTER TABLE attempts ADD COLUMN part_one INTEGER"),
            ("source", "ALTER TABLE attempts ADD COLUMN source TEXT"),
            ("level", "ALTER TABLE attempts ADD COLUMN level INTEGER"),
        ] {
            if !has_column(&connection, name)? {
                connection.execute_batch(added)?;
            }
        }
        connection.execute_batch("CREATE INDEX IF NOT EXISTS attempts_of_level ON attempts (level)")?;
        let latest: Option<i64> = connection.query_row("SELECT max(id) FROM sessions", [], |row| row.get(0))?;
        let mut store = Self { connection, session: latest.unwrap_or(0), zone, level: None };
        if latest.is_none() {
            store.start_session()?;
        }
        Ok(store)
    }

    pub fn session(&self) -> i64 {
        self.session
    }

    pub fn use_level(&mut self, level: Option<i64>) -> Result<bool> {
        self.level = level;
        let query = "SELECT session FROM levels WHERE id = ?1";
        let last: Option<i64> = self.connection.query_row(query, [level], |row| row.get(0)).optional()?.flatten();
        self.session = last.unwrap_or(self.session);
        let marked = "UPDATE levels SET active = id = ?1 WHERE EXISTS (SELECT 1 FROM levels WHERE id = ?1)";
        self.connection.execute(marked, [level])?;
        Ok(last.is_some())
    }

    pub fn active_level(&self) -> Result<Option<i64>> {
        let query = "SELECT id FROM levels ORDER BY active DESC, id DESC LIMIT 1";
        self.connection.query_row(query, [], |row| row.get(0)).optional()
    }

    pub fn levels(&self) -> Result<Vec<LevelName>> {
        let read = |row: &Row| Ok(LevelName { id: row.get(0)?, season: row.get(1)?, number: row.get(2)? });
        let query = "SELECT id, season, number FROM levels ORDER BY season DESC, number DESC";
        self.connection.prepare(query)?.query_map([], read)?.collect()
    }

    pub fn add_level(&self, season: u32, number: u32) -> Result<i64> {
        self.connection.execute("INSERT INTO levels (season, number) VALUES (?1, ?2)", [season, number])?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn number_level(&self, level: i64, season: u32, number: u32) -> Result<()> {
        self.connection.execute("UPDATE levels SET season = ?2, number = ?3 WHERE id = ?1", params![level, season, number])?;
        Ok(())
    }

    pub fn keep_level(&self, level: i64, lines: &str) -> Result<()> {
        let kept = "UPDATE levels SET kept = ?2, session = ?3 WHERE id = ?1";
        self.connection.execute(kept, params![level, lines, self.session])?;
        Ok(())
    }

    pub fn kept_level(&self, level: i64) -> Result<String> {
        self.connection.query_row("SELECT kept FROM levels WHERE id = ?1", [level], |row| row.get(0))
    }

    pub fn sort_into_levels(&self, since: i64, is_sure: bool) -> Result<(i64, bool)> {
        let all_or_none = self.connection.unchecked_transaction()?;
        let pressed = "
            SELECT count(*) > 0 AND coalesce(max(ended_at), 0) <> ?1 - 1 AND (?2 OR (
                max(finished) AND EXISTS (SELECT 1 FROM attempts WHERE finished AND ended_at >= ?1)))
            FROM attempts WHERE coalesce(ended_at, 0) < ?1";
        let was_pressed = since > 0 && self.connection.query_row(pressed, params![since, is_sure], |row| row.get(0))?;
        let (season, number) = if self.is_empty()? { SECOND_LEVEL } else { FIRST_LEVEL };
        let mut level = self.add_level(season, number)?;
        self.connection.execute("UPDATE attempts SET level = ?1", [level])?;
        if was_pressed {
            level = self.add_level(SECOND_LEVEL.0, SECOND_LEVEL.1)?;
            self.connection.execute("UPDATE attempts SET level = ?1 WHERE coalesce(ended_at, 0) >= ?2", [level, since])?;
        }
        all_or_none.commit()?;
        Ok((level, was_pressed))
    }

    pub fn is_empty(&self) -> Result<bool> {
        self.connection.query_row("SELECT NOT EXISTS (SELECT 1 FROM attempts)", [], |row| row.get(0))
    }

    pub fn start_session(&mut self) -> Result<()> {
        self.connection.execute("INSERT INTO sessions DEFAULT VALUES", [])?;
        self.session = self.connection.last_insert_rowid();
        self.connection.execute("UPDATE levels SET session = ?2 WHERE id = ?1", params![self.level, self.session])?;
        Ok(())
    }

    fn behind_utc_at(&self, unix: Option<i64>) -> i32 {
        let at = unix.or_else(|| unix_seconds(SystemTime::now())).unwrap_or(0);
        self.zone.behind_utc_at(at)
    }

    pub fn to_utc(&self, local: i64) -> i64 {
        self.zone.to_utc(local)
    }

    pub fn known(&self) -> Result<Vec<Known>> {
        self.connection.prepare(KNOWN)?.query_map([self.level], read_known)?.collect()
    }

    pub fn add(&self, ended: Ended, ended_at: Option<i64>, source: Option<&str>) -> Result<i64> {
        self.insert(self.session, ended, ended_at, source)
    }

    pub fn add_recorded(&self, attempts: impl Iterator<Item = Recorded>) -> Result<Vec<i64>> {
        let all_or_none = self.connection.unchecked_transaction()?;
        self.connection.execute("INSERT OR IGNORE INTO sessions (id) VALUES (?1)", [FROM_RECORDINGS])?;
        let added = attempts.map(|recorded| self.add_or_fill(recorded)).collect::<Result<_>>()?;
        all_or_none.commit()?;
        Ok(added)
    }

    fn add_or_fill(&self, recorded: Recorded) -> Result<i64> {
        let Recorded { ended, ended_at, known } = recorded;
        let Some(attempt) = known else {
            return self.insert(FROM_RECORDINGS, ended, ended_at, Some("Recording"));
        };
        let (section, screen) = ended.reached.map(|reached| (reached.section, reached.screen)).unzip();
        self.connection.execute(
            "UPDATE attempts SET time = ?2, part_one = COALESCE(?3, part_one), section = ?4, screen = ?5, finished = ?8,
                minutes_behind_utc = CASE WHEN ?6 IS NULL THEN minutes_behind_utc ELSE ?7 END,
                ended_at = COALESCE(?6, ended_at)
             WHERE id = ?1",
            params![
                attempt,
                ended.time,
                ended.part_one,
                section,
                screen,
                ended_at,
                self.behind_utc_at(ended_at),
                ended.outcome == Outcome::Finished
            ],
        )?;
        Ok(attempt)
    }

    fn insert(&self, session: i64, ended: Ended, ended_at: Option<i64>, source: Option<&str>) -> Result<i64> {
        let Ended { outcome, time, part_one, reached } = ended;
        let finished = outcome == Outcome::Finished;
        let (section, screen) = reached.map(|reached| (reached.section, reached.screen)).unzip();
        self.connection.execute(
            "INSERT INTO attempts (session, ended_at, minutes_behind_utc, finished, time, section, screen, part_one, source, level)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![session, ended_at, self.behind_utc_at(ended_at), finished, time, section, screen, part_one, source, self.level],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn import<'a>(&mut self, endings: impl Iterator<Item = &'a Ending>) -> Result<()> {
        self.connection.execute_batch("BEGIN")?;
        for ending in endings {
            let Ending { outcome, time, part_one, .. } = *ending;
            self.add(Ended { outcome, time: Some(time), part_one, reached: None }, None, None)?;
        }
        self.connection.execute_batch("COMMIT")
    }

    pub fn fill_days(&self, seconds: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE attempts SET day = date(?1 - ?2 * 60, 'unixepoch') WHERE ended_at IS NULL AND day IS NULL",
            params![seconds, self.behind_utc_at(Some(seconds))],
        )?;
        Ok(())
    }

    pub fn set_removed(&self, ids: impl IntoIterator<Item = i64>, removed: bool) -> Result<()> {
        let all_or_none = self.connection.unchecked_transaction()?;
        let mut update = self.connection.prepare("UPDATE attempts SET removed = ?2 WHERE id = ?1")?;
        for id in ids {
            update.execute(params![id, removed])?;
        }
        all_or_none.commit()
    }

    pub fn bests(&self, since: i64) -> Result<Bests> {
        self.connection.query_row(BESTS, params![since, self.level], |row| Ok([row.get(0)?, row.get(1)?, None, row.get(2)?]))
    }

    pub fn attempts(&self) -> Result<Vec<Attempt>> {
        self.connection.prepare(ATTEMPTS)?.query_map([self.level], read)?.collect()
    }
}

fn quoted(text: &str) -> String {
    if text.contains([',', '"']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

fn row(attempt: &Attempt, empty: &str, missed: &str) -> [String; 11] {
    let or_empty = |value: Option<String>| value.unwrap_or_else(|| empty.to_owned());
    let part = |time: Option<u32>| time.map_or_else(|| missed.to_owned(), clock);
    [
        attempt.id.to_string(),
        or_empty(attempt.session.map(|session| session.to_string())),
        or_empty(attempt.date.clone()),
        result(attempt.outcome).to_owned(),
        part(attempt.part_one),
        part(attempt.part_two()),
        or_empty(attempt.time.map(clock)),
        or_empty(frames(attempt.time).map(|frames| frames.to_string())),
        or_empty(attempt.reached.map(|reached| reached.section.to_string())),
        or_empty(attempt.reached.map(|reached| reached.screen.to_string())),
        or_empty(attempt.source.clone()),
    ]
}

pub fn export(attempts: &[&Attempt], format: Format) -> String {
    let mut text = String::new();
    match format {
        Format::Csv => {
            text += &(COLUMNS.join(",") + "\r\n");
            for attempt in attempts {
                text += &(row(attempt, "", "").map(|cell| quoted(&cell)).join(",") + "\r\n");
            }
        }
        Format::Text => {
            let line = |cells: [&str; 11]| {
                let [attempt, session, date, result, part_one, part_two, timer, frames, section, screen, source] = cells;
                format!(
                    "{attempt:<9}{session:<9}{date:<21}{result:<16}{part_one:<9}{part_two:<9}{timer:<9}{frames:<9}{section:<9}{screen:<9}{source}\r\n"
                )
            };
            text += &line(COLUMNS);
            for attempt in attempts {
                text += &line(row(attempt, "Unknown", MISSED).each_ref().map(String::as_str));
            }
        }
        Format::Json => {
            let lines: Vec<String> = attempts.iter().map(|attempt| object(attempt)).collect();
            text += &format!("[\n{}\n]\n", lines.join(",\n"));
        }
    }
    text
}

fn object(attempt: &Attempt) -> String {
    let [id, session, date, result, part_one, part_two, timer, frames, section, screen, _] = row(attempt, "null", "null");
    let date = if attempt.date.is_some() { format!("\"{date}\"") } else { date };
    let written = |source: &String| format!("\"{}\"", source.replace('\\', "\\\\").replace('"', "\\\""));
    let source = attempt.source.as_ref().map_or_else(|| "null".to_owned(), written);
    format!(
        "  {{\"attempt\": {id}, \"session\": {session}, \"date\": {date}, \"result\": \"{result}\", \"p1\": {part_one}, \"p2\": {part_two}, \"timer\": {timer}, \"frames\": {frames}, \
         \"section\": {section}, \"screen\": {screen}, \"playedOn\": {source}}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::prepare(Connection::open_in_memory().unwrap(), Zone::fixed(300)).unwrap()
    }

    fn ended(outcome: Outcome, time: u32, part_one: Option<u32>) -> Ended {
        Ended { outcome, time: Some(time), part_one, reached: None }
    }

    #[test]
    fn keeps_every_attempt_across_sessions() {
        let mut store = store();
        assert!(store.is_empty().unwrap());
        store.import([Ending { outcome: Outcome::Finished, frame: 5, time: 2986, part_one: None }].iter()).unwrap();
        store.start_session().unwrap();
        let reached = Some(Reached { section: 1, screen: 6 });
        store.add(Ended { reached, ..ended(Outcome::Failed, 104, None) }, Some(1_798_300_000), Some("Snes9x")).unwrap();
        let attempts = store.attempts().unwrap();
        assert_eq!(attempts.iter().map(|attempt| attempt.session).collect::<Vec<_>>(), [Some(1), Some(2)]);
        assert_eq!((attempts[0].date.clone(), attempts[0].time), (None, Some(2986)));
        assert_eq!(attempts[1].date.as_deref(), Some("2026-12-26 10:46:40"));
        assert_eq!((attempts[0].source.clone(), attempts[1].source.as_deref()), (None, Some("Snes9x")));
        assert_eq!((attempts[0].reached, attempts[1].reached), (None, Some(Reached { section: 1, screen: 6 })));
    }

    #[test]
    fn recorded_attempts_stay_out_of_the_live_session() {
        let store = store();
        store.add(ended(Outcome::Finished, 2966, Some(1370)), Some(1_798_300_000), None).unwrap();
        let recorded = Recorded { ended: ended(Outcome::Finished, 2960, Some(1362)), ended_at: Some(1_798_200_000), known: None };
        assert_eq!(store.add_recorded([recorded].into_iter()).unwrap(), [2]);
        let attempts = store.attempts().unwrap();
        assert_eq!(attempts.iter().map(|attempt| (attempt.id, attempt.session)).collect::<Vec<_>>(), [(2, None), (1, Some(1))]);
        assert_eq!(store.bests(0).unwrap(), [Some(1362), Some(1596), None, Some(2960)]);
        assert_eq!(store.bests(1_798_250_000).unwrap(), [Some(1370), Some(1596), None, Some(2966)]);
        assert_eq!(Store::prepare(store.connection, Zone::fixed(300)).unwrap().session(), 1);
    }

    #[test]
    fn a_recording_fills_in_the_time_of_an_attempt_added_by_hand() {
        let store = store();
        let by_hand = Ended { outcome: Outcome::Finished, time: None, part_one: None, reached: None };
        let attempt = store.add(by_hand, Some(1_798_300_000), None).unwrap();
        let recorded =
            Recorded { ended: ended(Outcome::Finished, 2960, Some(1362)), ended_at: Some(1_798_299_970), known: Some(attempt) };
        assert_eq!(store.add_recorded([recorded].into_iter()).unwrap(), [attempt]);
        store.set_removed([attempt], true).unwrap();
        let known = store.known().unwrap();
        assert_eq!((known.len(), known[0].time, known[0].unix, known[0].removed), (1, Some(2960), 1_798_299_970, true));
    }

    #[test]
    fn a_corrected_attempt_keeps_its_place_and_date() {
        let store = store();
        let attempt = store.add(ended(Outcome::Failed, 2966, Some(1362)), Some(1_798_300_000), Some("Capture Card")).unwrap();
        let correct = Recorded { ended: ended(Outcome::Finished, 2968, None), ended_at: None, known: Some(attempt) };
        assert_eq!(store.add_recorded([correct].into_iter()).unwrap(), [attempt]);
        let known = store.known().unwrap();
        assert_eq!((known.len(), known[0].outcome, known[0].time), (1, Outcome::Finished, Some(2968)));
        assert_eq!((known[0].unix, known[0].part_one), (1_798_300_000, Some(1362)));
    }

    #[test]
    fn older_attempts_get_the_day_they_were_saved() {
        let connection = Connection::open_in_memory().unwrap();
        let older = TABLES.replace(
            "DEFAULT 0,\n        day TEXT,\n        part_one INTEGER,\n        source TEXT,\n        level INTEGER",
            "DEFAULT 0",
        );
        assert_ne!(older, TABLES);
        connection.execute_batch(&older).unwrap();
        let store = Store::prepare(connection, Zone::fixed(300)).unwrap();
        store.add(ended(Outcome::Failed, 104, None), None, None).unwrap();
        store.add(ended(Outcome::Failed, 104, None), Some(1_798_300_000), None).unwrap();
        store.fill_days(1_798_300_000).unwrap();
        store.fill_days(1_800_000_000).unwrap();
        let dates: Vec<_> = store.attempts().unwrap().into_iter().filter_map(|attempt| attempt.date).collect();
        assert_eq!(dates, ["2026-12-26", "2026-12-26 10:46:40"]);
    }

    #[test]
    fn finds_the_best_part_times_and_the_best_run() {
        let store = store();
        assert_eq!(store.bests(0).unwrap(), [None; 4]);
        store.add(ended(Outcome::Finished, 2900, None), None, None).unwrap();
        assert_eq!(store.bests(0).unwrap(), [None, None, None, Some(2900)]);
        store.add(ended(Outcome::Finished, 3374, Some(1386)), None, None).unwrap();
        store.add(ended(Outcome::Finished, 3154, Some(1370)), None, None).unwrap();
        store.add(ended(Outcome::Failed, 1500, Some(1300)), None, None).unwrap();
        assert_eq!(store.bests(0).unwrap(), [Some(1300), Some(1784), None, Some(2900)]);
        assert_eq!(store.bests(1).unwrap(), [None; 4]);
        store.set_removed([4], true).unwrap();
        assert_eq!(store.bests(0).unwrap(), [Some(1370), Some(1784), None, Some(2900)]);
    }

    #[test]
    fn attempts_from_before_levels_move_into_the_first_one() {
        let mut store = store();
        store.add(ended(Outcome::Finished, 2966, Some(1370)), Some(1_798_300_000), None).unwrap();
        store.add(ended(Outcome::Failed, 104, None), None, None).unwrap();
        let (level, _) = store.sort_into_levels(1_798_300_001, true).unwrap();
        assert_eq!(store.levels().unwrap(), [LevelName { id: level, season: 8, number: 1 }]);
        assert!(store.attempts().unwrap().is_empty());
        store.use_level(Some(level)).unwrap();
        assert_eq!(store.attempts().unwrap().len(), 2);
    }

    #[test]
    fn a_level_started_before_the_update_keeps_its_own_attempts() {
        let mut store = store();
        store.add(ended(Outcome::Finished, 2966, Some(1370)), Some(1_798_300_000), None).unwrap();
        store.add(ended(Outcome::Finished, 4100, Some(2000)), Some(1_798_400_000), None).unwrap();
        let (level, was_pressed) = store.sort_into_levels(1_798_350_000, false).unwrap();
        assert!(was_pressed);
        let levels = store.levels().unwrap();
        assert_eq!(levels.iter().map(|level| (level.season, level.number)).collect::<Vec<_>>(), [(8, 2), (8, 1)]);
        assert_eq!(levels[0].id, level);
        for (level, best) in [(level, 4100), (levels[1].id, 2966)] {
            store.use_level(Some(level)).unwrap();
            assert_eq!(store.bests(0).unwrap()[3], Some(best));
        }
    }

    #[test]
    fn a_guessed_start_does_not_split_one_level() {
        for (is_sure, levels) in [(false, 1), (true, 2)] {
            let store = store();
            store.add(ended(Outcome::Failed, 900, None), Some(1_798_300_000), None).unwrap();
            assert_eq!(store.sort_into_levels(1_798_350_000, is_sure).unwrap().1, is_sure);
            assert_eq!(store.levels().unwrap().len(), levels);
        }
    }

    #[test]
    fn each_level_keeps_its_own_attempts_and_lines() {
        let mut store = store();
        let (one, two) = (store.sort_into_levels(0, false).unwrap().0, store.add_level(9, 1).unwrap());
        assert!(store.add_level(9, 1).is_err());
        for (level, time) in [(one, 2966), (two, 3500)] {
            store.use_level(Some(level)).unwrap();
            store.add(ended(Outcome::Finished, time, None), None, None).unwrap();
        }
        assert_eq!(store.bests(0).unwrap()[3], Some(3500));
        store.keep_level(one, "full-run-pb=2950\n").unwrap();
        assert_eq!(
            (store.kept_level(one).unwrap().as_str(), store.kept_level(two).unwrap().as_str()),
            ("full-run-pb=2950\n", "")
        );
        let first_session = store.session();
        store.use_level(Some(two)).unwrap();
        store.start_session().unwrap();
        assert!(store.use_level(Some(one)).unwrap() && store.session() == first_session);
        assert!(store.use_level(Some(two)).unwrap() && store.session() != first_session);
        store.number_level(two, 9, 2).unwrap();
        assert_eq!(store.levels().unwrap()[0], LevelName { id: two, season: 9, number: 2 });
    }

    #[test]
    fn an_older_file_is_backed_up_once_before_it_changes() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/levels-test");
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("attempts.db");
        let connection = Connection::open(&file).unwrap();
        connection.execute_batch(&TABLES.replace("source TEXT,\n        level INTEGER", "source TEXT")).unwrap();
        let old = "INSERT INTO sessions VALUES (1); INSERT INTO attempts (session, minutes_behind_utc, finished, time) VALUES (1, 300, 1, 2966)";
        connection.execute_batch(old).unwrap();
        drop(connection);
        for _ in 0..2 {
            assert_eq!(Store::open(&file).unwrap().attempts().unwrap().len(), 1);
        }
        let backup = Connection::open(folder.join(BACKUP)).unwrap();
        assert!(!has_column(&backup, "level").unwrap());
        assert_eq!(backup.query_row("SELECT time FROM attempts", [], |row| row.get::<_, i64>(0)).unwrap(), 2966);
        drop(backup);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_removed_attempt_can_come_back() {
        let store = store();
        store.add(ended(Outcome::Failed, 104, None), None, None).unwrap();
        store.set_removed([1], true).unwrap();
        assert!(store.attempts().unwrap().is_empty());
        store.set_removed([1], false).unwrap();
        assert_eq!(store.attempts().unwrap().len(), 1);
    }

    #[test]
    fn exports_every_format() {
        let reached = Some(Reached { section: 2, screen: 9 });
        let attempt = Attempt {
            id: 7,
            session: Some(2),
            date: None,
            outcome: Outcome::Finished,
            time: Some(2986),
            part_one: Some(1382),
            reached,
            source: Some("Nt, \"Super\"".to_owned()),
            ended: None,
        };
        assert_eq!(
            export(&[&attempt], Format::Csv),
            "Attempt,Session,Date,Result,P1,P2,Timer,Frames,Section,Screen,Played On\r\n7,2,,Finish,13.82,16.04,29.86,1493,2,9,\"Nt, \"\"Super\"\"\"\r\n"
        );
        assert!(
            export(&[&attempt], Format::Text)
                .contains("Unknown              Finish          13.82    16.04    29.86    1493     2        9        Nt")
        );
        let json = export(&[&attempt], Format::Json);
        assert!(json.contains(
            "\"date\": null, \"result\": \"Finish\", \"p1\": 13.82, \"p2\": 16.04, \"timer\": 29.86, \"frames\": 1493, \"section\": 2, \"screen\": 9, \"playedOn\": \"Nt, \\\"Super\\\"\"}"
        ));
        let died = Attempt { outcome: Outcome::Failed, ..attempt.clone() };
        assert_eq!((died.part_one, died.part_two()), (Some(1382), None));
        assert!(export(&[&died], Format::Text).contains("13.82    --       29.86    1493"));
        assert_eq!(export(&[], Format::Json), "[\n\n]\n");
    }
}
