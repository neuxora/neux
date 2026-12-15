use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::services::store::{app_data_dir, write_json_atomic};

const WEATHER_CACHE_TTL_SECS: i64 = 6 * 3600; // 6 hours

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherResult {
    pub temp_c: f64,
    pub condition: String,
    pub symbol_code: String,
    pub sky_tone: String,
    pub sunrise: Option<String>,
    pub humidity: Option<f64>,
    pub wind_kmh: Option<f64>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedWeatherEntry {
    fetched_at: i64,
    result: WeatherResult,
}

fn cache_path() -> PathBuf {
    app_data_dir().join("data").join("weather-cache.json")
}

fn cache_key(lat: f64, lon: f64) -> String {
    format!("{:.2},{:.2}", lat, lon)
}

/// Map MET Norway symbol codes to human-readable condition label and sky ambient tone.
pub fn classify_symbol_code(symbol: &str) -> (String, String) {
    let s = symbol.to_ascii_lowercase();
    let is_night = s.contains("night");

    if s.contains("thunder") {
        ("Thunderstorm".to_string(), "storm".to_string())
    } else if s.contains("snow") || s.contains("sleet") {
        ("Snow".to_string(), "snow".to_string())
    } else if s.contains("heavyrain") {
        ("Heavy Rain".to_string(), "rain".to_string())
    } else if s.contains("rain") || s.contains("drizzle") {
        ("Rain".to_string(), "rain".to_string())
    } else if s.contains("fog") {
        ("Fog".to_string(), "fog".to_string())
    } else if s.contains("cloudy") && !s.contains("partly") {
        ("Cloudy".to_string(), "cloudy".to_string())
    } else if s.contains("partlycloudy") || s.contains("fair") {
        (
            if s.contains("partlycloudy") {
                "Partly Cloudy".to_string()
            } else {
                "Fair".to_string()
            },
            if is_night {
                "clear-night".to_string()
            } else {
                "clear-day".to_string()
            },
        )
    } else if s.contains("clearsky") {
        (
            if is_night {
                "Clear Night".to_string()
            } else {
                "Clear Sky".to_string()
            },
            if is_night {
                "clear-night".to_string()
            } else {
                "clear-day".to_string()
            },
        )
    } else {
        (
            "Clear".to_string(),
            if is_night {
                "clear-night".to_string()
            } else {
                "clear-day".to_string()
            },
        )
    }
}

/// Fetch weather from MET Norway `locationforecast/2.0/compact` with 6-hour disk cache.
pub async fn fetch_met_weather(lat: f64, lon: f64) -> Result<WeatherResult, String> {
    let key = cache_key(lat, lon);
    let path = cache_path();
    let now = Utc::now().timestamp();

    let mut cache_map: HashMap<String, CachedWeatherEntry> = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if let Some(entry) = cache_map.get(&key) {
        if (now - entry.fetched_at).abs() < WEATHER_CACHE_TTL_SECS {
            return Ok(entry.result.clone());
        }
    }

    let url = format!(
        "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={:.4}&lon={:.4}",
        lat, lon
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("XarrIsland/1.0 (+https://github.com/xarrisland/xarrisland)")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    let resp = match client.get(&url).send().await {
        Ok(r) => r,
        Err(e) => {
            if let Some(entry) = cache_map.get(&key) {
                return Ok(entry.result.clone());
            }
            return Err(format!("MET Norway request failed: {e}"));
        }
    };

    if !resp.status().is_success() {
        if let Some(entry) = cache_map.get(&key) {
            return Ok(entry.result.clone());
        }
        return Err(format!("MET Norway returned HTTP {}", resp.status()));
    }

    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("MET Norway json parse failed: {e}"))?;

    let first = body
        .pointer("/properties/timeseries/0/data")
        .ok_or_else(|| "MET Norway response missing timeseries[0].data".to_string())?;

    let details = first
        .pointer("/instant/details")
        .ok_or_else(|| "MET Norway response missing instant.details".to_string())?;

    let temp_c = details
        .get("air_temperature")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "MET Norway response missing air_temperature".to_string())?;

    let humidity = details.get("relative_humidity").and_then(|v| v.as_f64());
    let wind_ms = details.get("wind_speed").and_then(|v| v.as_f64());
    let wind_kmh = wind_ms.map(|ms| (ms * 3.6 * 10.0).round() / 10.0);

    let symbol_code = first
        .pointer("/next_1_hours/summary/symbol_code")
        .or_else(|| first.pointer("/next_6_hours/summary/symbol_code"))
        .or_else(|| first.pointer("/next_12_hours/summary/symbol_code"))
        .and_then(|v| v.as_str())
        .unwrap_or("clearsky_day")
        .to_string();

    let (condition, sky_tone) = classify_symbol_code(&symbol_code);
    let updated_at = Utc::now().to_rfc3339();

    let result = WeatherResult {
        temp_c: (temp_c * 10.0).round() / 10.0,
        condition,
        symbol_code,
        sky_tone,
        sunrise: None,
        humidity,
        wind_kmh,
        updated_at,
    };

    cache_map.insert(
        key,
        CachedWeatherEntry {
            fetched_at: now,
            result: result.clone(),
        },
    );
    let _ = write_json_atomic(&path, &cache_map);

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_met_norway_symbols() {
        assert_eq!(
            classify_symbol_code("clearsky_day"),
            ("Clear Sky".to_string(), "clear-day".to_string())
        );
        assert_eq!(
            classify_symbol_code("clearsky_night"),
            ("Clear Night".to_string(), "clear-night".to_string())
        );
        assert_eq!(
            classify_symbol_code("heavyrainandthunder"),
            ("Thunderstorm".to_string(), "storm".to_string())
        );
        assert_eq!(
            classify_symbol_code("lightrain"),
            ("Rain".to_string(), "rain".to_string())
        );
    }
}
