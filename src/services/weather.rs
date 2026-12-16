use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::services::store::{app_data_dir, write_json_atomic};

const WEATHER_CACHE_TTL_SECS: i64 = 6 * 3600; // 6 hours

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherHourlyEntry {
    pub hour_label: String,
    pub temp_c: f64,
    pub symbol_code: String,
    pub condition: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherDailyEntry {
    pub day_label: String,
    pub symbol_code: String,
    pub condition: String,
    pub high_c: f64,
    pub low_c: f64,
    pub precip_pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeatherResult {
    pub temp_c: f64,
    #[serde(default)]
    pub feels_like_c: Option<f64>,
    pub condition: String,
    pub symbol_code: String,
    pub sky_tone: String,
    pub sunrise: Option<String>,
    pub humidity: Option<f64>,
    pub wind_kmh: Option<f64>,
    pub updated_at: String,
    #[serde(default)]
    pub hourly: Vec<WeatherHourlyEntry>,
    #[serde(default)]
    pub daily: Vec<WeatherDailyEntry>,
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

/// Map WMO weather interpretation code (Open-Meteo) to `(condition_label, symbol_code, sky_tone)`.
pub fn classify_wmo_code(code: u32) -> (String, String, String) {
    match code {
        0 => ("Clear Sky".into(), "clearsky_day".into(), "clear-day".into()),
        1 | 2 => (
            "Partly Cloudy".into(),
            "partlycloudy_day".into(),
            "clear-day".into(),
        ),
        3 => ("Cloudy".into(), "cloudy".into(), "cloudy".into()),
        45 | 48 => ("Fog".into(), "fog".into(), "fog".into()),
        51 | 53 | 55 | 56 | 57 => ("Drizzle".into(), "lightrain".into(), "rain".into()),
        61 | 63 | 66 | 80 | 81 => ("Rain".into(), "rain".into(), "rain".into()),
        65 | 67 | 82 => ("Heavy Rain".into(), "heavyrain".into(), "rain".into()),
        71 | 73 | 75 | 77 | 85 | 86 => ("Snow".into(), "snow".into(), "snow".into()),
        95 | 96 | 99 => (
            "Thunderstorm".into(),
            "heavyrainandthunder".into(),
            "storm".into(),
        ),
        _ => ("Clear".into(), "clearsky_day".into(), "clear-day".into()),
    }
}

fn format_day_label(date_str: &str, index: usize) -> String {
    if index == 0 {
        return "Today".to_string();
    }
    if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let wd = match date.weekday() {
            chrono::Weekday::Mon => "Mon",
            chrono::Weekday::Tue => "Tue",
            chrono::Weekday::Wed => "Wed",
            chrono::Weekday::Thu => "Thu",
            chrono::Weekday::Fri => "Fri",
            chrono::Weekday::Sat => "Sat",
            chrono::Weekday::Sun => "Sun",
        };
        return wd.to_string();
    }
    format!("Day {}", index + 1)
}

/// Parse an Open-Meteo `/v1/forecast` JSON payload into a [`WeatherResult`]
/// with current conditions, next 6 hourly slots, and 5-7 daily forecast entries.
pub fn parse_open_meteo_response(body: &Value) -> Result<WeatherResult, String> {
    let current = body
        .get("current")
        .ok_or_else(|| "Open-Meteo response missing current".to_string())?;

    let temp_c = current
        .get("temperature_2m")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "Open-Meteo response missing current.temperature_2m".to_string())?;
    let feels_like_c = current
        .get("apparent_temperature")
        .and_then(|v| v.as_f64())
        .map(|t| (t * 10.0).round() / 10.0);
    let humidity = current.get("relative_humidity_2m").and_then(|v| v.as_f64());
    let wind_kmh = current
        .get("wind_speed_10m")
        .and_then(|v| v.as_f64())
        .map(|w| (w * 10.0).round() / 10.0);
    let cur_wmo = current
        .get("weather_code")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cur_time_prefix = current
        .get("time")
        .and_then(|v| v.as_str())
        .map(|s| s.get(..13).unwrap_or(s))
        .unwrap_or("");

    let (condition, symbol_code, sky_tone) = classify_wmo_code(cur_wmo);

    // Parse next 6 hourly slots starting from current local hour.
    let mut hourly = Vec::new();
    if let (Some(times), Some(temps), Some(codes)) = (
        body.pointer("/hourly/time").and_then(|v| v.as_array()),
        body.pointer("/hourly/temperature_2m")
            .and_then(|v| v.as_array()),
        body.pointer("/hourly/weather_code")
            .and_then(|v| v.as_array()),
    ) {
        let start_idx = if !cur_time_prefix.is_empty() {
            times
                .iter()
                .position(|t| {
                    t.as_str()
                        .is_some_and(|s| s.get(..13).unwrap_or(s) >= cur_time_prefix)
                })
                .unwrap_or(0)
        } else {
            0
        };

        for idx in start_idx..times.len().min(start_idx + 6) {
            let Some(t_str) = times.get(idx).and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(t_val) = temps.get(idx).and_then(|v| v.as_f64()) else {
                continue;
            };
            let wmo = codes.get(idx).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let (h_cond, h_sym, _) = classify_wmo_code(wmo);
            let hour_label = t_str
                .split('T')
                .nth(1)
                .map(|hhmm| hhmm.get(..5).unwrap_or(hhmm).to_string())
                .unwrap_or_else(|| t_str.to_string());
            hourly.push(WeatherHourlyEntry {
                hour_label,
                temp_c: (t_val * 10.0).round() / 10.0,
                symbol_code: h_sym,
                condition: h_cond,
            });
        }
    }

    // Parse 5-7 daily forecast entries.
    let mut daily = Vec::new();
    if let (Some(dates), Some(codes), Some(highs), Some(lows)) = (
        body.pointer("/daily/time").and_then(|v| v.as_array()),
        body.pointer("/daily/weather_code")
            .and_then(|v| v.as_array()),
        body.pointer("/daily/temperature_2m_max")
            .and_then(|v| v.as_array()),
        body.pointer("/daily/temperature_2m_min")
            .and_then(|v| v.as_array()),
    ) {
        let precips = body
            .pointer("/daily/precipitation_probability_max")
            .and_then(|v| v.as_array());
        let n = dates.len().min(7);
        for idx in 0..n {
            let Some(date_str) = dates.get(idx).and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(high_c) = highs.get(idx).and_then(|v| v.as_f64()) else {
                continue;
            };
            let Some(low_c) = lows.get(idx).and_then(|v| v.as_f64()) else {
                continue;
            };
            let wmo = codes.get(idx).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let (d_cond, d_sym, _) = classify_wmo_code(wmo);
            let precip_pct = precips
                .and_then(|p| p.get(idx))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(100) as u8;
            daily.push(WeatherDailyEntry {
                day_label: format_day_label(date_str, idx),
                symbol_code: d_sym,
                condition: d_cond,
                high_c: (high_c * 10.0).round() / 10.0,
                low_c: (low_c * 10.0).round() / 10.0,
                precip_pct,
            });
        }
    }

    Ok(WeatherResult {
        temp_c: (temp_c * 10.0).round() / 10.0,
        feels_like_c,
        condition,
        symbol_code,
        sky_tone,
        sunrise: None,
        humidity,
        wind_kmh,
        updated_at: Utc::now().to_rfc3339(),
        hourly,
        daily,
    })
}

async fn fetch_open_meteo(
    client: &reqwest::Client,
    lat: f64,
    lon: f64,
) -> Result<WeatherResult, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code&hourly=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&forecast_days=7&timezone=auto",
        lat, lon
    );
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Open-Meteo request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Open-Meteo returned HTTP {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Open-Meteo json parse failed: {e}"))?;
    parse_open_meteo_response(&body)
}

/// Fetch weather from Open-Meteo (current + next 6h hourly + 7-day daily) with graceful fallback
/// to MET Norway `locationforecast/2.0/compact` and 6-hour disk cache.
pub async fn fetch_met_weather(lat: f64, lon: f64) -> Result<WeatherResult, String> {
    let key = cache_key(lat, lon);
    let path = cache_path();
    let now = Utc::now().timestamp();

    let mut cache_map: HashMap<String, CachedWeatherEntry> = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if let Some(entry) = cache_map.get(&key) {
        let has_forecast = !entry.result.hourly.is_empty() && !entry.result.daily.is_empty();
        if has_forecast && (now - entry.fetched_at).abs() < WEATHER_CACHE_TTL_SECS {
            return Ok(entry.result.clone());
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Neux/1.0")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    // Primary: Open-Meteo (real current + apparent temp + 6-hour + 7-day forecast).
    if let Ok(result) = fetch_open_meteo(&client, lat, lon).await {
        cache_map.insert(
            key,
            CachedWeatherEntry {
                fetched_at: now,
                result: result.clone(),
            },
        );
        let _ = write_json_atomic(&path, &cache_map);
        return Ok(result);
    }

    // Fallback: MET Norway compact endpoint.
    let url = format!(
        "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={:.4}&lon={:.4}",
        lat, lon
    );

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
        feels_like_c: None,
        condition,
        symbol_code,
        sky_tone,
        sunrise: None,
        humidity,
        wind_kmh,
        updated_at,
        hourly: Vec::new(),
        daily: Vec::new(),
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

    #[test]
    fn parses_open_meteo_hourly_and_daily_forecast() {
        let sample: Value = serde_json::json!({
            "current": {
                "time": "2026-12-16T19:00",
                "temperature_2m": 29.2,
                "apparent_temperature": 31.4,
                "relative_humidity_2m": 64.0,
                "wind_speed_10m": 12.6,
                "weather_code": 2
            },
            "hourly": {
                "time": [
                    "2026-12-16T18:00",
                    "2026-12-16T19:00",
                    "2026-12-16T20:00",
                    "2026-12-16T21:00",
                    "2026-12-16T22:00",
                    "2026-12-16T23:00",
                    "2026-12-17T00:00",
                    "2026-12-17T01:00"
                ],
                "temperature_2m": [30.0, 29.2, 28.0, 27.1, 26.5, 25.9, 25.2, 24.8],
                "weather_code": [1, 2, 2, 3, 61, 61, 3, 0]
            },
            "daily": {
                "time": [
                    "2026-12-16",
                    "2026-12-17",
                    "2026-12-18",
                    "2026-12-19",
                    "2026-12-20"
                ],
                "weather_code": [2, 61, 0, 3, 95],
                "temperature_2m_max": [31.0, 28.5, 32.0, 29.0, 27.0],
                "temperature_2m_min": [23.0, 22.0, 24.0, 22.5, 21.0],
                "precipitation_probability_max": [20, 80, 5, 30, 90]
            }
        });

        let parsed = parse_open_meteo_response(&sample).expect("parses open-meteo");
        assert_eq!(parsed.temp_c, 29.2);
        assert_eq!(parsed.feels_like_c, Some(31.4));
        assert_eq!(parsed.condition, "Partly Cloudy");
        assert_eq!(parsed.hourly.len(), 6);
        assert_eq!(parsed.hourly[0].hour_label, "19:00");
        assert_eq!(parsed.hourly[5].hour_label, "00:00");
        assert_eq!(parsed.daily.len(), 5);
        assert_eq!(parsed.daily[0].day_label, "Today");
        assert_eq!(parsed.daily[1].day_label, "Thu");
        assert_eq!(parsed.daily[1].precip_pct, 80);
    }
}
