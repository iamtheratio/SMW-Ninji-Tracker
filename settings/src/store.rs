use std::path::Path;

use ninji_tracker::attempts::{Ending, Outcome};
use ninji_tracker::bests::Bests;
use ninji_tracker::control::{Ended, Reached};
use ninji_tracker::library::Moment;
use ninji_tracker::timer::clock;
use rusqlite::{Connection, Result, Row, params};

use crate::matching::Known;
use crate::registry;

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
        source TEXT
    );";
const BESTS: &str = "
    SELECT min(part_one), min(CASE WHEN finished THEN time - part_one END), min(CASE WHEN finished THEN time END)
    FROM attempts WHERE removed = 0 AND coalesce(ended_at, 0) >= ?1";
const ATTEMPTS: &str = "
    SELECT id, nullif(session, 0), coalesce(strftime('%Y-%m-%d %H:%M:%S', ended_at - minutes_behind_utc * 60, 'unixepoch'), day), finished, time,
        section, screen, source, ended_at, minutes_behind_utc, part_one
    FROM attempts WHERE removed = 0 ORDER BY coalesce(ended_at, 0), id";
const KNOWN: &str = "
    SELECT id, finished, time, part_one, ended_at, removed FROM attempts WHERE ended_at IS NOT NULL ORDER BY ended_at, id";
const BEHIND_UTC: &str = "SELECT (?1 - strftime('%s', ?1, 'unixepoch', 'localtime')) / 60";
const FROM_RECORDINGS: i64 = 0;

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
    pub untimed: Option<i64>,
}

fn read_known(row: &Row) -> Result<Known> {
    let outcome = if row.get(1)? { Outcome::Finished } else { Outcome::Failed };
    let (id, time, part_one) = (row.get(0)?, row.get(2)?, row.get(3)?);
    Ok(Known { id, outcome, time, part_one, unix: row.get(4)?, removed: row.get(5)? })
}

pub struct Store {
    connection: Connection,
    session: i64,
    minutes_behind_utc: i32,
}

fn minutes_behind_utc() -> Option<i32> {
    read_bias(&registry(r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation", "ActiveTimeBias")?)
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
            ("source", "ALTER TABLE attempts ADD COLUMN source TEXT"),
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

    fn behind_utc_at(&self, unix: i64) -> i32 {
        self.connection.query_row(BEHIND_UTC, [unix], |row| row.get(0)).unwrap_or(self.minutes_behind_utc)
    }

    pub fn to_utc(&self, local: i64) -> i64 {
        local + i64::from(self.behind_utc_at(local + i64::from(self.minutes_behind_utc) * 60)) * 60
    }

    pub fn known(&self) -> Result<Vec<Known>> {
        self.connection.prepare(KNOWN)?.query_map([], read_known)?.collect()
    }

    pub fn add(&self, ended: Ended, ended_at: Option<i64>, source: Option<&str>) -> Result<i64> {
        self.insert(self.session, ended, ended_at, self.minutes_behind_utc, source)
    }

    pub fn add_recorded(&self, attempts: impl Iterator<Item = Recorded>) -> Result<Vec<i64>> {
        let all_or_none = self.connection.unchecked_transaction()?;
        self.connection.execute("INSERT OR IGNORE INTO sessions (id) VALUES (?1)", [FROM_RECORDINGS])?;
        let added = attempts.map(|recorded| self.add_or_fill(recorded)).collect::<Result<_>>()?;
        all_or_none.commit()?;
        Ok(added)
    }

    fn add_or_fill(&self, recorded: Recorded) -> Result<i64> {
        let Recorded { ended, ended_at, untimed } = recorded;
        let behind_utc = ended_at.map_or(self.minutes_behind_utc, |at| self.behind_utc_at(at));
        let Some(attempt) = untimed else {
            return self.insert(FROM_RECORDINGS, ended, ended_at, behind_utc, Some("Recording"));
        };
        let (section, screen) = ended.reached.map(|reached| (reached.section, reached.screen)).unzip();
        self.connection.execute(
            "UPDATE attempts SET time = ?2, part_one = ?3, section = ?4, screen = ?5, ended_at = ?6, minutes_behind_utc = ?7
             WHERE id = ?1",
            params![attempt, ended.time, ended.part_one, section, screen, ended_at, behind_utc],
        )?;
        Ok(attempt)
    }

    fn insert(&self, session: i64, ended: Ended, ended_at: Option<i64>, behind_utc: i32, source: Option<&str>) -> Result<i64> {
        let Ended { outcome, time, part_one, reached } = ended;
        let finished = outcome == Outcome::Finished;
        let (section, screen) = reached.map(|reached| (reached.section, reached.screen)).unzip();
        self.connection.execute(
            "INSERT INTO attempts (session, ended_at, minutes_behind_utc, finished, time, section, screen, part_one, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![session, ended_at, behind_utc, finished, time, section, screen, part_one, source],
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
            params![seconds, self.minutes_behind_utc],
        )?;
        Ok(())
    }

    pub fn set_removed(&self, id: i64, removed: bool) -> Result<()> {
        self.connection.execute("UPDATE attempts SET removed = ?2 WHERE id = ?1", params![id, removed])?;
        Ok(())
    }

    pub fn bests(&self, since: i64) -> Result<Bests> {
        self.connection.query_row(BESTS, [since], |row| Ok([row.get(0)?, row.get(1)?, None, row.get(2)?]))
    }

    pub fn attempts(&self) -> Result<Vec<Attempt>> {
        self.connection.prepare(ATTEMPTS)?.query_map([], read)?.collect()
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
        let recorded = Recorded { ended: ended(Outcome::Finished, 2960, Some(1362)), ended_at: Some(1_798_200_000), untimed: None };
        assert_eq!(store.add_recorded([recorded].into_iter()).unwrap(), [2]);
        let attempts = store.attempts().unwrap();
        assert_eq!(attempts.iter().map(|attempt| (attempt.id, attempt.session)).collect::<Vec<_>>(), [(2, None), (1, Some(1))]);
        assert_eq!(store.bests(0).unwrap(), [Some(1362), Some(1596), None, Some(2960)]);
        assert_eq!(store.bests(1_798_250_000).unwrap(), [Some(1370), Some(1596), None, Some(2966)]);
        assert_eq!(Store::prepare(store.connection, 300).unwrap().session(), 1);
    }

    #[test]
    fn a_recording_fills_in_the_time_of_an_attempt_added_by_hand() {
        let store = store();
        let by_hand = Ended { outcome: Outcome::Finished, time: None, part_one: None, reached: None };
        let attempt = store.add(by_hand, Some(1_798_300_000), None).unwrap();
        let recorded = Recorded { ended: ended(Outcome::Finished, 2960, Some(1362)), ended_at: Some(1_798_299_970), untimed: Some(attempt) };
        assert_eq!(store.add_recorded([recorded].into_iter()).unwrap(), [attempt]);
        store.set_removed(attempt, true).unwrap();
        let known = store.known().unwrap();
        assert_eq!((known.len(), known[0].time, known[0].unix, known[0].removed), (1, Some(2960), 1_798_299_970, true));
    }

    #[test]
    fn local_times_use_the_clock_of_their_own_date() {
        let store = store();
        for unix in [1_783_728_000, 1_798_300_000] {
            assert_eq!(store.to_utc(unix - i64::from(store.behind_utc_at(unix)) * 60), unix);
        }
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
        let older = TABLES.replace("DEFAULT 0,\n        day TEXT,\n        part_one INTEGER,\n        source TEXT", "DEFAULT 0");
        assert_ne!(older, TABLES);
        connection.execute_batch(&older).unwrap();
        let store = Store::prepare(connection, 300).unwrap();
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
        store.set_removed(4, true).unwrap();
        assert_eq!(store.bests(0).unwrap(), [Some(1370), Some(1784), None, Some(2900)]);
    }

    #[test]
    fn a_removed_attempt_can_come_back() {
        let store = store();
        store.add(ended(Outcome::Failed, 104, None), None, None).unwrap();
        store.set_removed(1, true).unwrap();
        assert!(store.attempts().unwrap().is_empty());
        store.set_removed(1, false).unwrap();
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
