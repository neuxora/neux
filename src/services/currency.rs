use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::services::store::{app_data_dir, write_json_atomic};

const CURRENCY_CACHE_TTL_SECS: i64 = 6 * 3600; // 6 hours

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyConvertResult {
    pub amount: f64,
    pub from: String,
    pub to: String,
    pub result: f64,
    pub rate: f64,
    pub source: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyRateCache {
    pub fetched_at: i64,
    pub updated_at: String,
    pub source: String,
    /// Rates relative to USD (USD = 1.0).
    pub rates_usd: HashMap<String, f64>,
}

fn cache_path() -> PathBuf {
    app_data_dir().join("data").join("currency-cache.json")
}

/// Convert `amount` from `from` currency to `to` currency using a USD-based rate table.
pub fn compute_conversion(
    amount: f64,
    from: &str,
    to: &str,
    rates_usd: &HashMap<String, f64>,
    source: &str,
    updated_at: Option<String>,
) -> Result<CurrencyConvertResult, String> {
    let from_code = from.trim().to_ascii_uppercase();
    let to_code = to.trim().to_ascii_uppercase();

    if from_code.is_empty() || to_code.is_empty() {
        return Err("currency code cannot be empty".to_string());
    }
    if !amount.is_finite() {
        return Err("amount must be finite".to_string());
    }

    if from_code == to_code {
        return Ok(CurrencyConvertResult {
            amount,
            from: from_code,
            to: to_code,
            result: amount,
            rate: 1.0,
            source: source.to_string(),
            updated_at,
        });
    }

    let from_rate = if from_code == "USD" {
        1.0
    } else {
        *rates_usd
            .get(&from_code)
            .ok_or_else(|| format!("unsupported currency code: {from_code}"))?
    };

    let to_rate = if to_code == "USD" {
        1.0
    } else {
        *rates_usd
            .get(&to_code)
            .ok_or_else(|| format!("unsupported currency code: {to_code}"))?
    };

    if from_rate <= 0.0 || to_rate <= 0.0 {
        return Err("invalid exchange rate in table".to_string());
    }

    let rate = to_rate / from_rate;
    let result = amount * rate;

    Ok(CurrencyConvertResult {
        amount,
        from: from_code,
        to: to_code,
        result,
        rate,
        source: source.to_string(),
        updated_at,
    })
}

#[derive(Debug, Deserialize)]
struct FrankfurterResponse {
    date: Option<String>,
    rates: HashMap<String, f64>,
}

#[derive(Debug, Deserialize)]
struct OpenErApiResponse {
    time_last_update_utc: Option<String>,
    rates: HashMap<String, f64>,
}

async fn fetch_fresh_rates() -> Result<CurrencyRateCache, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("XarrIsland/1.0 (+https://github.com/xarrisland/xarrisland)")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;

    let now = Utc::now().timestamp();

    // Primary: Frankfurter (ECB reference rates).
    if let Ok(resp) = client
        .get("https://api.frankfurter.app/latest?from=USD")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(mut parsed) = resp.json::<FrankfurterResponse>().await {
                parsed.rates.insert("USD".to_string(), 1.0);
                return Ok(CurrencyRateCache {
                    fetched_at: now,
                    updated_at: parsed.date.unwrap_or_else(|| Utc::now().to_rfc3339()),
                    source: "Frankfurter (ECB)".to_string(),
                    rates_usd: parsed.rates,
                });
            }
        }
    }

    // Fallback: open.er-api.com (broader currency coverage).
    let resp = client
        .get("https://open.er-api.com/v6/latest/USD")
        .send()
        .await
        .map_err(|e| format!("currency rate fetch failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("open.er-api returned HTTP {}", resp.status()));
    }

    let mut parsed: OpenErApiResponse = resp
        .json()
        .await
        .map_err(|e| format!("open.er-api json parse failed: {e}"))?;
    parsed.rates.insert("USD".to_string(), 1.0);

    Ok(CurrencyRateCache {
        fetched_at: now,
        updated_at: parsed
            .time_last_update_utc
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
        source: "ExchangeRate-API".to_string(),
        rates_usd: parsed.rates,
    })
}

async fn fetch_open_er_fallback() -> Result<CurrencyRateCache, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("XarrIsland/1.0 (+https://github.com/xarrisland/xarrisland)")
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;
    let now = Utc::now().timestamp();
    let resp = client
        .get("https://open.er-api.com/v6/latest/USD")
        .send()
        .await
        .map_err(|e| format!("open.er-api request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("open.er-api returned HTTP {}", resp.status()));
    }
    let mut parsed: OpenErApiResponse = resp
        .json()
        .await
        .map_err(|e| format!("open.er-api json parse failed: {e}"))?;
    parsed.rates.insert("USD".to_string(), 1.0);
    Ok(CurrencyRateCache {
        fetched_at: now,
        updated_at: parsed
            .time_last_update_utc
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
        source: "ExchangeRate-API".to_string(),
        rates_usd: parsed.rates,
    })
}

/// Convert `amount` from `from` to `to` using cached (6h) ECB / ExchangeRate-API rates.
pub async fn convert_currency(
    amount: f64,
    from: &str,
    to: &str,
) -> Result<CurrencyConvertResult, String> {
    let path = cache_path();
    let now = Utc::now().timestamp();

    let cached = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<CurrencyRateCache>(&raw).ok());

    let table = if let Some(ref c) = cached {
        if (now - c.fetched_at).abs() < CURRENCY_CACHE_TTL_SECS {
            c.clone()
        } else {
            match fetch_fresh_rates().await {
                Ok(fresh) => {
                    let _ = write_json_atomic(&path, &fresh);
                    fresh
                }
                Err(_) => c.clone(),
            }
        }
    } else {
        let fresh = fetch_fresh_rates().await?;
        let _ = write_json_atomic(&path, &fresh);
        fresh
    };

    // If a currency isn't in ECB's ~30 currencies (e.g. SAR, AED, VND), try open.er-api fallback.
    match compute_conversion(
        amount,
        from,
        to,
        &table.rates_usd,
        &table.source,
        Some(table.updated_at.clone()),
    ) {
        Ok(res) => Ok(res),
        Err(_) if table.source.contains("Frankfurter") => {
            let fallback = fetch_open_er_fallback().await?;
            let _ = write_json_atomic(&path, &fallback);
            compute_conversion(
                amount,
                from,
                to,
                &fallback.rates_usd,
                &fallback.source,
                Some(fallback.updated_at),
            )
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_via_usd_cross_rate() {
        let mut rates = HashMap::new();
        rates.insert("USD".to_string(), 1.0);
        rates.insert("IDR".to_string(), 16_000.0);
        rates.insert("EUR".to_string(), 0.92);

        let res = compute_conversion(100.0, "usd", "idr", &rates, "test", None).unwrap();
        assert_eq!(res.from, "USD");
        assert_eq!(res.to, "IDR");
        assert!((res.result - 1_600_000.0).abs() < 1e-6);

        let cross = compute_conversion(92.0, "EUR", "IDR", &rates, "test", None).unwrap();
        assert!((cross.result - 1_600_000.0).abs() < 1e-4);
    }

    #[test]
    fn rejects_unknown_currency() {
        let mut rates = HashMap::new();
        rates.insert("USD".to_string(), 1.0);
        assert!(compute_conversion(10.0, "USD", "ZZZ", &rates, "test", None).is_err());
    }
}
