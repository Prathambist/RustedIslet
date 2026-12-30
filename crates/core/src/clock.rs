pub(crate) const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub(crate) const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

/// The clock's texts, in the UTF-16 Windows draws. Kept until the minute changes.
#[derive(Default)]
pub struct Clock {
    now: Option<Now>,
    /// "4:05", or "16:05"
    pub time: Vec<u16>,
    /// "Wed 29"
    pub short: Vec<u16>,
    /// "Wednesday, October 29"
    pub long: Vec<u16>,
}

/// `month` counts from 1 and `weekday` from Sunday as 0, as Windows gives them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub month: u16,
    pub day: u16,
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub hours24: bool,
}

impl Clock {
    /// Returns whether anything changed.
    pub fn update(&mut self, now: Now) -> bool {
        if self.now == Some(now) {
            return false;
        }
        self.now = Some(now);
        let hour = match now.hour % 12 {
            _ if now.hours24 => now.hour,
            0 => 12,
            h => h,
        };
        let weekday = DAYS[usize::from(now.weekday) % 7];
        let month = MONTHS[usize::from(now.month.clamp(1, 12)) - 1];
        self.time = utf16(&if now.hours24 { format!("{hour:02}:{:02}", now.minute) } else { format!("{hour}:{:02}", now.minute) });
        self.short = utf16(&format!("{} {}", &weekday[..3], now.day));
        self.long = utf16(&format!("{weekday}, {month} {}", now.day));
        true
    }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(hour: u16, minute: u16, hours24: bool) -> String {
        let mut clock = Clock::default();
        clock.update(Now { month: 1, day: 1, weekday: 0, hour, minute, hours24 });
        String::from_utf16(&clock.time).unwrap()
    }

    #[test]
    fn times_in_12_and_24_hours() {
        for (hour, minute, short, long) in
            [(0, 5, "12:05", "00:05"), (9, 0, "9:00", "09:00"), (12, 30, "12:30", "12:30"), (23, 59, "11:59", "23:59")]
        {
            assert_eq!(time(hour, minute, false), short);
            assert_eq!(time(hour, minute, true), long);
        }
    }

    #[test]
    fn dates_and_changes() {
        let mut clock = Clock::default();
        let now = Now { month: 12, day: 26, weekday: 6, hour: 18, minute: 30, hours24: false };
        assert!(clock.update(now));
        assert_eq!(String::from_utf16(&clock.short).unwrap(), "Sat 26");
        assert_eq!(String::from_utf16(&clock.long).unwrap(), "Saturday, December 26");
        assert!(!clock.update(now));
        assert!(clock.update(Now { minute: 31, ..now }));
    }
}
