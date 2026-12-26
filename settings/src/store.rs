use std::path::Path;

use ninji_tracker::attempts::{Ending, Outcome};
use ninji_tracker::bests::Bests;
use ninji_tracker::control::{Ended, Reached};
use ninji_tracker::recording::background;
use ninji_tracker::timer::clock;
use rusqlite::{Connection, Result, Row, params};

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
        part_one INTEGER
    );";
const BESTS: &str = "
    SELECT min(part_one), min(CASE WHEN finished THEN time - part_one END), min(CASE WHEN finished THEN time END)
    FROM attempts WHERE removed = 0";
const ATTEMPTS: &str = "
    SELECT id, session, coalesce(strftime('%Y-%m-%d %H:%M:%S', ended_at - minutes_behind_utc * 60, 'unixepoch'), day), finished, time,
        section, screen
    FROM attempts WHERE removed = 0 ORDER BY id";

pub const COLUMNS: [&str; 8] = ["Attempt", "Session", "Date", "Result", "Timer", "Frames", "Section", "Screen"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: i64,
    pub session: i64,
    pub date: Option<String>,
    pub outcome: Outcome,
    pub time: Option<u32>,
    pub reached: Option<Reached>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Csv,
    Json,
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
    Ok(Attempt { id: row.get(0)?, session: row.get(1)?, date: row.get(2)?, outcome, time: row.get(4)?, reached })
}

pub struct Store {
    connection: Connection,
    session: i64,
    minutes_behind_utc: i32,
}

fn minutes_behind_utc() -> Option<i32> {
    let key = r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation";
    let output =
        background(Path::new("C:/Windows/System32/reg.exe")).args(["query", key, "/v", "ActiveTimeBias"]).output().ok()?;
    read_bias(&String::from_utf8_lossy(&output.stdout))
}

fn read_bias(text: &str) -> Option<i32> {
    let value = text.split_whitespace().last()?.strip_prefix("0x")?;
    u32::from_str_radix(value, 16).ok().map(u32::cast_signed)
}

impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        Self::prepare(Connection::open(file)?, minutes_behind_utc().unwrap_or(0))
    }

    fn prepare(connection: Connection, minutes_behind_utc: i32) -> Result<Self> {
        connection.execute_batch(TABLES)?;
        for (name, added) in [
            ("day", "ALTER TABLE attempts ADD COLUMN day TEXT"),
            ("part_one", "ALTER TABLE attempts ADD COLUMN part_one INTEGER"),
        ] {
            let has_column = "SELECT count(*) FROM pragma_table_info('attempts') WHERE name = ?1";
            if connection.query_row(has_column, [name], |row| row.get::<_, i64>(0))? == 0 {
                connection.execute_batch(added)?;
            }
        }
        let latest: Option<i64> = connection.query_row("SELECT max(id) FROM sessions", [], |row| row.get(0))?;
        let mut store = Self { connection, session: latest.unwrap_or(0), minutes_behind_utc };
        if latest.is_none() {
            store.start_session()?;
        }
        Ok(store)
    }

    pub fn session(&self) -> i64 {
        self.session
    }

    pub fn is_empty(&self) -> Result<bool> {
        self.connection.query_row("SELECT NOT EXISTS (SELECT 1 FROM attempts)", [], |row| row.get(0))
    }

    pub fn start_session(&mut self) -> Result<()> {
        self.connection.execute("INSERT INTO sessions DEFAULT VALUES", [])?;
        self.session = self.connection.last_insert_rowid();
        Ok(())
    }

    pub fn add(&self, ended: Ended, ended_at: Option<i64>) -> Result<i64> {
        let Ended { outcome, time, part_one, reached } = ended;
        let finished = outcome == Outcome::Finished;
        let (section, screen) = reached.map(|reached| (reached.section, reached.screen)).unzip();
        self.connection.execute(
            "INSERT INTO attempts (session, ended_at, minutes_behind_utc, finished, time, section, screen, part_one)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![self.session, ended_at, self.minutes_behind_utc, finished, time, section, screen, part_one],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn import<'a>(&mut self, endings: impl Iterator<Item = &'a Ending>) -> Result<()> {
        self.connection.execute_batch("BEGIN")?;
        for ending in endings {
            let Ending { outcome, time, part_one, .. } = *ending;
            self.add(Ended { outcome, time: Some(time), part_one, reached: None }, None)?;
        }
        self.connection.execute_batch("COMMIT")
    }

    pub fn fill_days(&self, seconds: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE attempts SET day = date(?1 - ?2 * 60, 'unixepoch') WHERE ended_at IS NULL AND day IS NULL",
            params![seconds, self.minutes_behind_utc],
        )?;
        Ok(())
    }

    pub fn set_removed(&self, id: i64, removed: bool) -> Result<()> {
        self.connection.execute("UPDATE attempts SET removed = ?2 WHERE id = ?1", params![id, removed])?;
        Ok(())
    }

    pub fn bests(&self) -> Result<Bests> {
        self.connection.query_row(BESTS, [], |row| Ok([row.get(0)?, row.get(1)?, None, row.get(2)?]))
    }

    pub fn attempts(&self) -> Result<Vec<Attempt>> {
        self.connection.prepare(ATTEMPTS)?.query_map([], read)?.collect()
    }
}

fn row(attempt: &Attempt, empty: &str) -> [String; 8] {
    let or_empty = |value: Option<String>| value.unwrap_or_else(|| empty.to_owned());
    [
        attempt.id.to_string(),
        attempt.session.to_string(),
        or_empty(attempt.date.clone()),
        result(attempt.outcome).to_owned(),
        or_empty(attempt.time.map(clock)),
        or_empty(frames(attempt.time).map(|frames| frames.to_string())),
        or_empty(attempt.reached.map(|reached| reached.section.to_string())),
        or_empty(attempt.reached.map(|reached| reached.screen.to_string())),
    ]
}

pub fn export(attempts: &[&Attempt], format: Format) -> String {
    let mut text = String::new();
    match format {
        Format::Csv => {
            text += &(COLUMNS.join(",") + "\r\n");
            for attempt in attempts {
                text += &(row(attempt, "").join(",") + "\r\n");
            }
        }
        Format::Text => {
            let line = |cells: [&str; 8]| {
                let [attempt, session, date, result, timer, frames, section, screen] = cells;
                format!("{attempt:<9}{session:<9}{date:<21}{result:<16}{timer:<9}{frames:<9}{section:<9}{screen}\r\n")
            };
            text += &line(COLUMNS);
            for attempt in attempts {
                text += &line(row(attempt, "Unknown").each_ref().map(String::as_str));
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
    let [id, session, date, result, timer, frames, section, screen] = row(attempt, "null");
    let date = if attempt.date.is_some() { format!("\"{date}\"") } else { date };
    format!(
        "  {{\"attempt\": {id}, \"session\": {session}, \"date\": {date}, \"result\": \"{result}\", \"timer\": {timer}, \"frames\": {frames}, \
         \"section\": {section}, \"screen\": {screen}}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::prepare(Connection::open_in_memory().unwrap(), 300).unwrap()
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
        store.add(Ended { reached, ..ended(Outcome::Failed, 104, None) }, Some(1_798_300_000)).unwrap();
        let attempts = store.attempts().unwrap();
        assert_eq!(attempts.iter().map(|attempt| attempt.session).collect::<Vec<_>>(), [1, 2]);
        assert_eq!((attempts[0].date.clone(), attempts[0].time), (None, Some(2986)));
        assert_eq!(attempts[1].date.as_deref(), Some("2026-12-26 10:46:40"));
        assert_eq!((attempts[0].reached, attempts[1].reached), (None, Some(Reached { section: 1, screen: 6 })));
    }

    #[test]
    fn reads_time_zones_on_both_sides_of_utc() {
        assert_eq!(read_bias("ActiveTimeBias    REG_DWORD    0x12c\r\n"), Some(300));
        assert_eq!(read_bias("ActiveTimeBias    REG_DWORD    0xffffffc4"), Some(-60));
        assert_eq!(read_bias(""), None);
    }

    #[test]
    fn older_attempts_get_the_day_they_were_saved() {
        let connection = Connection::open_in_memory().unwrap();
        let older = TABLES.replace("DEFAULT 0,\n        day TEXT,\n        part_one INTEGER", "DEFAULT 0");
        assert_ne!(older, TABLES);
        connection.execute_batch(&older).unwrap();
        let store = Store::prepare(connection, 300).unwrap();
        store.add(ended(Outcome::Failed, 104, None), None).unwrap();
        store.add(ended(Outcome::Failed, 104, None), Some(1_798_300_000)).unwrap();
        store.fill_days(1_798_300_000).unwrap();
        store.fill_days(1_800_000_000).unwrap();
        let dates: Vec<_> = store.attempts().unwrap().into_iter().filter_map(|attempt| attempt.date).collect();
        assert_eq!(dates, ["2026-12-26", "2026-12-26 10:46:40"]);
    }

    #[test]
    fn finds_the_best_part_times_and_the_best_run() {
        let store = store();
        assert_eq!(store.bests().unwrap(), [None; 4]);
        store.add(ended(Outcome::Finished, 2900, None), None).unwrap();
        assert_eq!(store.bests().unwrap(), [None, None, None, Some(2900)]);
        store.add(ended(Outcome::Finished, 3374, Some(1386)), None).unwrap();
        store.add(ended(Outcome::Finished, 3154, Some(1370)), None).unwrap();
        store.add(ended(Outcome::Failed, 1500, Some(1300)), None).unwrap();
        assert_eq!(store.bests().unwrap(), [Some(1300), Some(1784), None, Some(2900)]);
        store.set_removed(4, true).unwrap();
        assert_eq!(store.bests().unwrap(), [Some(1370), Some(1784), None, Some(2900)]);
    }

    #[test]
    fn a_removed_attempt_can_come_back() {
        let store = store();
        store.add(ended(Outcome::Failed, 104, None), None).unwrap();
        store.set_removed(1, true).unwrap();
        assert!(store.attempts().unwrap().is_empty());
        store.set_removed(1, false).unwrap();
        assert_eq!(store.attempts().unwrap().len(), 1);
    }

    #[test]
    fn exports_every_format() {
        let reached = Some(Reached { section: 2, screen: 9 });
        let attempt = Attempt { id: 7, session: 2, date: None, outcome: Outcome::Finished, time: Some(2986), reached };
        assert_eq!(
            export(&[&attempt], Format::Csv),
            "Attempt,Session,Date,Result,Timer,Frames,Section,Screen\r\n7,2,,Finish,29.86,1493,2,9\r\n"
        );
        assert!(export(&[&attempt], Format::Text).contains("Unknown              Finish          29.86    1493     2        9"));
        let json = export(&[&attempt], Format::Json);
        assert!(json.contains(
            "\"date\": null, \"result\": \"Finish\", \"timer\": 29.86, \"frames\": 1493, \"section\": 2, \"screen\": 9}"
        ));
        assert_eq!(export(&[], Format::Json), "[\n\n]\n");
    }
}
