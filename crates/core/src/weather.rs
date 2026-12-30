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
         &daily=sunrise,sunset&forecast_days=1&timezone=auto&timeformat=unixtime{unit}"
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

    #[test]
    fn asks_for_towns_by_name_and_for_weather_by_rounded_place() {
        assert_eq!(town_path(" São & Paulo "), "/v1/search?count=1&name=S%C3%A3o%20%26%20Paulo");
        let town = read_town(r#"{ "results": [{ "name": "Pokhara", "latitude": 28.26689, "longitude": 83.96851 }] }"#).unwrap();
        assert!(weather_path(&town, true).starts_with("/v1/forecast?latitude=28.27&longitude=83.97&"));
        assert!(weather_path(&town, true).ends_with("fahrenheit") && !weather_path(&town, false).contains("fahrenheit"));
        assert_eq!(read_town(r#"{ "generationtime_ms": 0.5 }"#), None);
    }
}
