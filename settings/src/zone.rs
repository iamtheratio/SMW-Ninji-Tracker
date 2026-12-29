use std::sync::OnceLock;

use ninji_tracker::library::days;

use crate::registry;

const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation";
const DAY: i64 = 86_400;
const YEAR: i64 = 31_556_952;
const FIRST_YEAR: i64 = 1970;
const FIRST_WEEKDAY: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    month: i64,
    week: i64,
    weekday: i64,
    second: i64,
}

impl Change {
    fn read(bytes: &str) -> Option<Self> {
        let part = |index: usize| {
            let part = bytes.get(index * 4..index * 4 + 4)?;
            u16::from_str_radix(part, 16).ok().map(|value| i64::from(value.swap_bytes()))
        };
        let [year, month, week, hour, minute, second, _, weekday] = [0, 1, 2, 3, 4, 5, 6, 7].map(part);
        let is_yearly = year? == 0 && (1..=12).contains(&month?) && (1..=5).contains(&week?) && (0..7).contains(&weekday?);
        let second = hour? * 3600 + minute? * 60 + second?;
        is_yearly.then_some(Self { month: month?, week: week?, weekday: weekday?, second })
    }

    fn in_year(self, year: i64) -> i64 {
        let first = days(year, self.month, 1);
        let next_month = if self.month == 12 { days(year + 1, 1, 1) } else { days(year, self.month + 1, 1) };
        let mut day = first + (self.weekday - first - FIRST_WEEKDAY).rem_euclid(7) + 7 * (self.week - 1);
        if day >= next_month {
            day -= 7;
        }
        day * DAY + self.second
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Summer {
    behind: i32,
    starts: Change,
    ends: Change,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    behind: i32,
    summer: Option<Summer>,
}

impl Zone {
    pub fn here() -> Self {
        static HERE: OnceLock<Zone> = OnceLock::new();
        *HERE.get_or_init(|| registry(KEY, None).and_then(|text| Self::read(&text)).unwrap_or_default())
    }

    #[cfg(test)]
    pub fn fixed(behind: i32) -> Self {
        Self { behind, summer: None }
    }

    fn read(text: &str) -> Option<Self> {
        let value = |name: &str| {
            let words = text.lines().map(|line| line.split_whitespace().collect::<Vec<_>>());
            words.filter(|words| words.first() == Some(&name)).find_map(|words| words.last().map(|word| (*word).to_owned()))
        };
        let number = |name: &str| u32::from_str_radix(value(name)?.strip_prefix("0x")?, 16).ok().map(u32::cast_signed);
        let Some(bias) = number("Bias") else {
            return number("ActiveTimeBias").map(|behind| Self { behind, summer: None });
        };
        let is_off = number("DynamicDaylightTimeDisabled").is_some_and(|off| off != 0);
        let summer = || {
            let [starts, ends] = ["DaylightStart", "StandardStart"].map(|name| Change::read(&value(name)?));
            Some(Summer { behind: bias.checked_add(number("DaylightBias")?)?, starts: starts?, ends: ends? })
        };
        let behind = bias.checked_add(number("StandardBias").unwrap_or(0))?;
        Some(Self { behind, summer: if is_off { None } else { summer() } })
    }

    pub fn behind_utc_at(&self, unix: i64) -> i32 {
        let Some(Summer { behind, starts, ends }) = self.summer else { return self.behind };
        let year = FIRST_YEAR + unix.div_euclid(YEAR);
        let starts = starts.in_year(year) + i64::from(self.behind) * 60;
        let ends = ends.in_year(year) + i64::from(behind) * 60;
        let is_summer = if starts < ends { (starts..ends).contains(&unix) } else { !(ends..starts).contains(&unix) };
        if is_summer { behind } else { self.behind }
    }

    pub fn to_utc(&self, local: i64) -> i64 {
        let guess = local + i64::from(self.behind) * 60;
        local + i64::from(self.behind_utc_at(guess)) * 60
    }
}

#[cfg(test)]
mod tests {
    use super::Zone;

    fn zone(bias: &str, starts: &str, ends: &str, more: &str) -> Zone {
        let text = format!(
            "\r\nHKEY_LOCAL_MACHINE\\X\r\n    Bias    REG_DWORD    {bias}\r\n    DaylightBias    REG_DWORD    0xffffffc4\r\n    \
             DaylightStart    REG_BINARY    {starts}\r\n    StandardBias    REG_DWORD    0x0\r\n    \
             StandardStart    REG_BINARY    {ends}\r\n{more}"
        );
        Zone::read(&text).unwrap()
    }

    fn eastern(more: &str) -> Zone {
        zone("0x12c", "00000300020002000000000000000000", "00000B00010002000000000000000000", more)
    }

    #[test]
    fn a_date_before_the_clock_change_gets_its_own_difference() {
        let zone = eastern("");
        let changes = [(1_772_953_200, 300, 240), (1_793_512_800, 240, 300)];
        for (at, before, after) in changes {
            assert_eq!((zone.behind_utc_at(at - 1), zone.behind_utc_at(at)), (before, after));
        }
        for unix in [1_783_728_000, 1_793_400_000, 1_793_600_000, 1_798_300_000, 1_798_800_000] {
            assert_eq!(zone.to_utc(unix - i64::from(zone.behind_utc_at(unix)) * 60), unix);
        }
    }

    #[test]
    fn the_last_sunday_and_the_southern_summer_are_understood() {
        let berlin = zone("0xffffffc4", "00000300050002000000000000000000", "00000A00050003000000000000000000", "");
        for (at, before, after) in [(1_774_746_000, -60, -120), (1_792_890_000, -120, -60)] {
            assert_eq!((berlin.behind_utc_at(at - 1), berlin.behind_utc_at(at)), (before, after));
        }
        let sydney = zone("0xfffffda8", "00000A00010002000000000000000000", "00000400010003000000000000000000", "");
        assert_eq!((sydney.behind_utc_at(1_783_728_000), sydney.behind_utc_at(1_798_300_000)), (-600, -660));
    }

    #[test]
    fn a_zone_without_clock_changes_stays_the_same() {
        let none = "00000000000000000000000000000000";
        let off = "    DynamicDaylightTimeDisabled    REG_DWORD    0x1\r\n";
        for zone in [eastern(off), zone("0x12c", none, none, "")] {
            assert_eq!((zone.behind_utc_at(1_783_728_000), zone.behind_utc_at(1_798_300_000)), (300, 300));
        }
        assert_eq!(Zone::read(""), None);
    }
}
