//! Days of the calendar, named as Islet's listening files name them, and how long things take.

use crate::clock::{DAYS, MONTHS};
use std::fmt;

/// Counted from 1 January 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(i32);

impl Date {
    /// `None` if there's no such day.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // Years here begin in March, so the odd day out is at their end.
        let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
        let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400);
        let date = Self(days + ((153 * m + 2) / 5 + day) as i32 - 719_469);
        (date.ymd() == (year, month, day)).then_some(date)
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        let days = self.0 + 719_468;
        let era = days.div_euclid(146_097);
        let day = days.rem_euclid(146_097);
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let rest = day - (365 * year + year / 4 - year / 100);
        let month = (5 * rest + 2) / 153;
        let (d, m) = (rest - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
        (year + era * 400 + i32::from(m <= 2), m as u32, d as u32)
    }

    /// "2026-11-09"
    pub fn parse(key: &str) -> Option<Self> {
        let mut parts = key.splitn(3, '-').map(|p| p.parse::<u32>().ok());
        Self::new(parts.next()?? as i32, parts.next()??, parts.next()??)
    }

    pub fn plus(self, days: i32) -> Self {
        Self(self.0 + days)
    }

    /// How many days after the other it is.
    pub fn since(self, other: Self) -> i32 {
        self.0 - other.0
    }

    /// 0 is Sunday.
    pub fn weekday(self) -> usize {
        (self.0 + 4).rem_euclid(7) as usize
    }

    /// The Monday it's in the week of, the first of its month, and of its year.
    pub fn week(self) -> Self {
        self.plus(-((self.weekday() as i32 + 6) % 7))
    }

    pub fn month(self) -> Self {
        self.plus(1 - self.ymd().2 as i32)
    }

    pub fn year(self) -> Self {
        Self::new(self.ymd().0, 1, 1).unwrap_or(self)
    }

    pub fn weekday_name(self) -> &'static str {
        DAYS[self.weekday()]
    }

    pub fn month_name(self) -> &'static str {
        MONTHS[self.ymd().1 as usize - 1]
    }

    /// "Nov 15", or "15 Nov" where Windows writes the day first.
    pub fn month_day(self, day_first: bool) -> String {
        self.in_order(&self.month_name()[..3], day_first)
    }

    fn in_order(self, month: &str, day_first: bool) -> String {
        let day = self.ymd().2;
        if day_first { format!("{day} {month}") } else { format!("{month} {day}") }
    }

    /// "Sun, Nov 15"
    pub fn short(self, day_first: bool) -> String {
        format!("{}, {}", &self.weekday_name()[..3], self.month_day(day_first))
    }

    /// "Sunday, November 15"
    pub fn long(self, day_first: bool) -> String {
        format!("{}, {}", self.weekday_name(), self.in_order(self.month_name(), day_first))
    }

    /// "Nov 15, 2026", or "15 Nov 2026".
    pub fn with_year(self, day_first: bool) -> String {
        format!("{}{} {}", self.month_day(day_first), if day_first { "" } else { "," }, self.ymd().0)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

/// A moment on the owner's own clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub date: Date,
    /// Of that day.
    pub second: f64,
}

impl Moment {
    /// In seconds, to compare with another.
    pub fn at(self) -> f64 {
        f64::from(self.date.0) * 86_400.0 + self.second
    }

    pub fn plus(self, seconds: f64) -> Self {
        let at = self.at() + seconds;
        let day = (at / 86_400.0).floor();
        Self { date: Date(day as i32), second: at - day * 86_400.0 }
    }

    pub fn hour(self) -> usize {
        (self.second / 3600.0).clamp(0.0, 23.0) as usize
    }

    /// "2026-11-09T21:00:00", as Islet writes it. What follows, like the time zone, isn't needed.
    pub fn parse(text: &str) -> Option<Self> {
        let (date, time) = text.split_once('T')?;
        let mut parts = time.get(..8)?.split(':').map(|p| p.parse::<u32>().ok());
        let (hour, minute, second) = (parts.next()??, parts.next()??, parts.next()??);
        (hour < 24 && minute < 60).then_some(())?;
        Some(Self { date: Date::parse(date)?, second: f64::from(hour * 3600 + minute * 60 + second) })
    }

    /// "9:14 PM", or "21:14".
    pub fn clock(self, hours24: bool) -> String {
        let (hour, minute) = (self.hour(), self.second as u32 / 60 % 60);
        if hours24 {
            return format!("{hour:02}:{minute:02}");
        }
        format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let second = self.second as u32;
        write!(f, "{}T{:02}:{:02}:{:02}", self.date, second / 3600, second / 60 % 60, second % 60)
    }
}

/// "9 PM", or "21:00".
pub fn hour_name(hour: usize, hours24: bool) -> String {
    if hours24 {
        return format!("{hour:02}:00");
    }
    format!("{} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
}

/// "under a minute", "45 min", "2 h", "2 h 14 min".
pub fn duration(seconds: f64) -> String {
    match (seconds as u64 / 3600, seconds as u64 / 60 % 60) {
        (0, 0) => "under a minute".into(),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// "45m", "10h", "10h 5m", where there's little room.
pub fn tight(seconds: f64) -> String {
    match (seconds as u64 / 3600, seconds as u64 / 60 % 60) {
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_go_there_and_back() {
        assert_eq!(Date::new(1970, 1, 1), Some(Date(0)));
        let first = Date::new(1999, 12, 1).unwrap();
        for n in 0..12_000 {
            let date = first.plus(n);
            let (y, m, d) = date.ymd();
            assert_eq!(Date::new(y, m, d), Some(date));
            assert_eq!(Date::parse(&date.to_string()), Some(date));
        }
        for odd in ["2026-02-29", "2026-13-01", "2026-11", "x", "", "2026-11-0x", "2026-04-31"] {
            assert_eq!(Date::parse(odd), None, "{odd}");
        }
        assert!(Date::parse("2028-02-29").is_some());
    }

    #[test]
    fn weeks_begin_on_monday() {
        let monday = Date::new(2026, 11, 9).unwrap();
        assert_eq!((monday.weekday(), monday.weekday_name()), (1, "Monday"));
        for n in 0..7 {
            assert_eq!(monday.plus(n).week(), monday);
        }
        assert_eq!(monday.month().to_string(), "2026-11-01");
        assert_eq!(monday.year().to_string(), "2026-01-01");
    }

    #[test]
    fn dates_read_as_in_islet() {
        let date = Date::new(2026, 11, 15).unwrap();
        assert_eq!([date.short(false), date.short(true)], ["Sun, Nov 15", "Sun, 15 Nov"]);
        assert_eq!([date.long(false), date.long(true)], ["Sunday, November 15", "Sunday, 15 November"]);
        assert_eq!([date.with_year(false), date.with_year(true)], ["Nov 15, 2026", "15 Nov 2026"]);
    }

    #[test]
    fn moments_and_hours() {
        let text = "2026-11-09T21:14:05.1234567+05:45";
        let moment = Moment::parse(text).unwrap();
        assert_eq!(moment.to_string(), "2026-11-09T21:14:05");
        assert_eq!([moment.clock(false), moment.clock(true)], ["9:14 PM", "21:14"]);
        assert_eq!(moment.plus(3.0 * 3600.0).to_string(), "2026-11-10T00:14:05");
        assert_eq!(moment.plus(-22.0 * 3600.0).date.to_string(), "2026-11-08");
        assert_eq!([0, 9, 12, 21].map(|h| hour_name(h, false)), ["12 AM", "9 AM", "12 PM", "9 PM"]);
        assert_eq!(hour_name(9, true), "09:00");
        assert_eq!(Moment::parse("2026-11-09"), None);
    }

    #[test]
    fn describes_how_long() {
        for (seconds, long, short) in [
            (30.0, "under a minute", "0m"),
            (45.0 * 60.0, "45 min", "45m"),
            (7200.0, "2 h", "2h"),
            (8040.0, "2 h 14 min", "2h 14m"),
        ] {
            assert_eq!((duration(seconds).as_str(), tight(seconds).as_str()), (long, short));
        }
    }
}
