//! The weather now, from Open-Meteo.

use crate::lyrics::escape;
use crate::settings::Town;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub temperature: f64,
    /// What it's like, as the weather services number it.
    pub code: u32,
    /// In km/h.
    pub wind: f64,
    /// How much of the sky, in percent.
    pub cloud: f64,
    pub is_day: bool,
    /// In seconds since 1970. The same where the sun doesn't rise or set.
    pub sunrise: i64,
    pub sunset: i64,
}

impl Weather {
    pub fn words(&self) -> &'static str {
        match self.code {
            0 => "Clear",
            1 => "Mostly clear",
            2 => "Partly cloudy",
            3 => "Cloudy",
            45 | 48 => "Fog",
            51..=57 => "Drizzle",
            61..=67 => "Rain",
            71..=77 => "Snow",
            80..=82 => "Showers",
            85 | 86 => "Snow showers",
            95.. => "Thunderstorm",
            _ => "",
        }
    }

    /// Windows' picture of the sun, the moon or a cloud.
    pub fn icon(&self) -> u16 {
        match (self.code <= 1, self.is_day) {
            (true, true) => 0xE706,
            (true, false) => 0xE708,
            _ => 0xE753,
        }
    }
}

pub const WEATHER_HOST: &str = "api.open-meteo.com";
pub const TOWNS_HOST: &str = "geocoding-api.open-meteo.com";

/// What to ask for the weather. The place is rounded to about a kilometre.
pub fn weather_path(town: &Town, fahrenheit: bool) -> String {
    let (latitude, longitude) = (town.latitude, town.longitude);
    let unit = if fahrenheit { "&temperature_unit=fahrenheit" } else { "" };
    format!(
        "/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,weather_code,wind_speed_10m,cloud_cover,is_day\
         &daily=sunrise,sunset&forecast_days=1&timezone=auto&timeformat=unixtime\
         &minutely_15=precipitation,weather_code&forecast_minutely_15=8{unit}"
    )
}

pub fn read_weather(answer: &str) -> Option<Weather> {
    let all: Value = serde_json::from_str(answer).ok()?;
    let now = |name: &str| all["current"][name].as_f64().filter(|v| v.is_finite());
    let sun = |name: &str| all["daily"][name][0].as_i64().unwrap_or(0);
    Some(Weather {
        temperature: now("temperature_2m")?.clamp(-150.0, 150.0),
        code: now("weather_code")? as u32,
        wind: now("wind_speed_10m").unwrap_or(0.0),
        cloud: now("cloud_cover").unwrap_or(0.0),
        is_day: now("is_day") != Some(0.0),
        sunrise: sun("sunrise"),
        sunset: sun("sunset"),
    })
}

/// A quarter of an hour of the forecast. Its rain is what falls in the 15 minutes before `ends`.
/// https://open-meteo.com/en/docs
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quarter {
    /// In seconds since 1970.
    pub ends: i64,
    /// Millimetres of rain, or of snow as water.
    pub mm: f64,
    pub code: u32,
}

const QUARTER: i64 = 15 * 60;
/// Less in a quarter of an hour is hardly felt.
const TRACE: f64 = 0.1;
/// After this long it may warn again, also if the rain it told of was never seen.
const SPELL: i64 = 3 * 60 * 60;

/// The next couple of hours. Quarters with something missing are left out.
pub fn read_ahead(answer: &str) -> Vec<Quarter> {
    let all: Value = serde_json::from_str(answer).unwrap_or_default();
    let ahead = &all["minutely_15"];
    let quarter = |i: usize| {
        let ends = ahead["time"][i].as_i64().filter(|t| (0..1 << 40).contains(t))?;
        let mm = ahead["precipitation"][i].as_f64()?;
        Some(Quarter { ends, mm, code: ahead["weather_code"][i].as_u64().unwrap_or(0) as u32 })
    };
    let many = ahead["time"].as_array().map_or(0, Vec::len);
    (0..many.min(100)).filter_map(quarter).collect()
}

/// Rain or snow on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coming {
    pub snow: bool,
    /// To the nearest five. 0 is any moment.
    pub minutes: i64,
}

impl Coming {
    pub fn title(&self) -> String {
        let what = if self.snow { "Snow" } else { "Rain" };
        match self.minutes {
            0 => format!("{what} soon"),
            minutes => format!("{what} in about {minutes} minutes"),
        }
    }
}

/// What starts within the next hour, if it's dry `now`. `code` is what the weather is like now.
fn coming(ahead: &[Quarter], code: u32, now: i64) -> Option<Coming> {
    let current = ahead.iter().find(|q| q.ends > now && q.ends - QUARTER <= now)?;
    // Drizzle and everything after it is already falling.
    if current.mm >= TRACE || code >= 51 {
        return None;
    }
    let next = ahead.iter().find(|q| q.mm >= TRACE && q.ends - QUARTER > now && q.ends - QUARTER <= now + 3600)?;
    let minutes = (next.ends - QUARTER - now + 150) / 300 * 5;
    Some(Coming { snow: matches!(next.code, 71..=77 | 85 | 86), minutes })
}

/// So that each spell of rain is told of once.
#[derive(Default)]
pub struct RainSpell {
    warned: Option<i64>,
    rained: bool,
}

impl RainSpell {
    /// Takes in a new forecast, and says what to warn of. Call `warned` once that's been shown.
    pub fn heard(&mut self, ahead: &[Quarter], code: u32, now: i64) -> Option<Coming> {
        if let Some(at) = self.warned {
            let falls = |q: &Quarter| q.mm >= TRACE;
            let wet = code >= 51 || ahead.iter().any(|q| falls(q) && q.ends > now && q.ends - QUARTER <= now);
            // Also what fell just now, as a short shower can pass between two looks.
            self.rained |= wet || ahead.iter().any(|q| falls(q) && q.ends <= now && q.ends > at);
            if self.rained && !wet || now - at >= SPELL {
                *self = Self::default();
            }
        }
        coming(ahead, code, now).filter(|_| self.warned.is_none())
    }

    pub fn warned(&mut self, now: i64) {
        self.warned = Some(now);
    }
}

/// What to ask for where a town is.
pub fn town_path(name: &str) -> String {
    let name: String = name.trim().chars().take(100).collect();
    format!("/v1/search?count=1&name={}", escape(&name))
}

/// `None` if there's no such town.
pub fn read_town(answer: &str) -> Option<Town> {
    let all: Value = serde_json::from_str(answer).ok()?;
    let first = &all["results"][0];
    Some(Town {
        name: first["name"].as_str()?.chars().take(100).collect(),
        latitude: first["latitude"].as_f64()?,
        longitude: first["longitude"].as_f64()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_weather_and_does_without_what_is_missing() {
        let answer = r#"{ "current": { "time": 1, "temperature_2m": -3.6, "weather_code": 73, "wind_speed_10m": 12.5,
            "cloud_cover": 88, "is_day": 0 }, "daily": { "sunrise": [100], "sunset": [200] } }"#;
        let snow = Weather { temperature: -3.6, code: 73, wind: 12.5, cloud: 88.0, is_day: false, sunrise: 100, sunset: 200 };
        assert_eq!(read_weather(answer), Some(snow));
        assert_eq!((snow.words(), snow.icon()), ("Snow", 0xE753));
        assert!(read_weather(r#"{ "current": { "temperature_2m": 20, "weather_code": 0 } }"#).unwrap().is_day);
        for bad in ["", "[]", r#"{ "error": true }"#] {
            assert_eq!(read_weather(bad), None);
        }
    }

    const NOON: i64 = 1_798_891_200;

    /// Quarters from the one going on at noon, which ends at a quarter past.
    fn ahead(mm: &[f64]) -> Vec<Quarter> {
        mm.iter().enumerate().map(|(i, &mm)| Quarter { ends: NOON + QUARTER * (i as i64 + 1), mm, code: 61 }).collect()
    }

    #[test]
    fn tells_when_rain_starts_within_the_hour() {
        let minutes = |mm: &[f64], now| coming(&ahead(mm), 0, now).map(|c| c.minutes);
        assert_eq!(minutes(&[0.0, 0.0, 0.3], NOON), Some(30));
        assert_eq!(minutes(&[0.0, 0.1], NOON + 7 * 60), Some(10));
        assert_eq!(minutes(&[0.0, 0.1], NOON + 14 * 60), Some(0));
        assert_eq!(minutes(&[0.0, 0.0, 0.0, 0.0, 0.2], NOON), Some(60));
        // Too late, a trace, or already falling.
        assert_eq!(minutes(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0], NOON), None);
        assert_eq!(minutes(&[0.0, 0.09, 0.0], NOON), None);
        assert_eq!(minutes(&[0.5, 0.5], NOON), None);
        assert_eq!(coming(&ahead(&[0.0, 1.0]), 53, NOON), None);
        // Nothing known about now.
        assert_eq!(minutes(&[], NOON), None);
        assert_eq!(coming(&ahead(&[0.0, 1.0])[1..], 0, NOON), None);
        assert_eq!(Coming { snow: false, minutes: 20 }.title(), "Rain in about 20 minutes");
        let mut snow = ahead(&[0.0, 1.0]);
        snow[1].code = 73;
        assert_eq!(coming(&snow, 0, NOON + 14 * 60).unwrap().title(), "Snow soon");
    }

    #[test]
    fn reads_the_quarters_and_leaves_out_what_is_missing() {
        let answer = r#"{ "current": { "temperature_2m": 5, "weather_code": 0 }, "minutely_15":
            { "time": [900, 1800, "x", 3600], "precipitation": [0.0, null, 1.0, 0.4], "weather_code": [0, 61, 61] } }"#;
        assert_eq!(read_ahead(answer), [Quarter { ends: 900, mm: 0.0, code: 0 }, Quarter { ends: 3600, mm: 0.4, code: 0 }]);
        for bad in ["", "[]", r#"{ "minutely_15": 3 }"#] {
            assert_eq!(read_ahead(bad), []);
        }
        // The weather itself is read all the same.
        assert!(read_weather(r#"{ "current": { "temperature_2m": 5, "weather_code": 0 }, "minutely_15": "odd" }"#).is_some());
    }

    #[test]
    fn warns_once_for_each_spell() {
        let (dry_then_wet, dry, wet) = (ahead(&[0.0, 1.0]), ahead(&[0.0, 0.0]), ahead(&[1.0, 1.0]));
        let mut spell = RainSpell::default();
        // Not shown, so it isn't used up.
        assert!(spell.heard(&dry_then_wet, 0, NOON).is_some());
        assert!(spell.heard(&dry_then_wet, 0, NOON).is_some());
        spell.warned(NOON);
        assert_eq!(spell.heard(&dry_then_wet, 0, NOON), None);
        assert_eq!(spell.heard(&dry, 0, NOON), None);
        assert_eq!(spell.heard(&dry_then_wet, 0, NOON), None);
        // It rained, and was dry again.
        assert_eq!(spell.heard(&wet, 61, NOON), None);
        assert!(spell.heard(&dry_then_wet, 0, NOON).is_some());
        // Or the rain never came.
        spell.warned(NOON - SPELL);
        assert!(spell.heard(&dry_then_wet, 0, NOON).is_some());
        // A shower that passed between two looks.
        spell.warned(NOON - 20 * 60);
        let mut passed = dry_then_wet.clone();
        passed.insert(0, Quarter { ends: NOON, mm: 0.4, code: 61 });
        assert!(spell.heard(&passed, 0, NOON).is_some());
    }

    #[test]
    fn asks_for_towns_by_name_and_for_weather_by_rounded_place() {
        assert_eq!(town_path(" São & Paulo "), "/v1/search?count=1&name=S%C3%A3o%20%26%20Paulo");
        let town = read_town(r#"{ "results": [{ "name": "Pokhara", "latitude": 28.26689, "longitude": 83.96851 }] }"#).unwrap();
        assert!(weather_path(&town, true).starts_with("/v1/forecast?latitude=28.27&longitude=83.97&"));
        assert!(weather_path(&town, false).contains("&minutely_15=precipitation,weather_code&forecast_minutely_15=8"));
        assert!(weather_path(&town, true).ends_with("fahrenheit") && !weather_path(&town, false).contains("fahrenheit"));
        assert_eq!(read_town(r#"{ "generationtime_ms": 0.5 }"#), None);
    }
}
