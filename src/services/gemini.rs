//! Minimal BYOK Gemini client (Generative Language API, non-streaming `generateContent`).
//! The key is decrypted from `ai.key.bin` (DPAPI) by the caller and only sent as a header.

use serde_json::{json, Value};
use std::time::Duration;

/// Model used when settings carry none (spec lists `gemini-2.5-flash` as the stable default).
pub const DEFAULT_MODEL: &str = "gemini-2.5-flash";
const BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/models";

/// One chat turn: `(is_user, text)`.
pub type Turn = (bool, String);

/// Build the `generateContent` request body.
pub fn build_request(system: &str, history: &[Turn], prompt: &str) -> Value {
    let mut contents: Vec<Value> = history
        .iter()
        .map(|(user, text)| {
            json!({ "role": if *user { "user" } else { "model" }, "parts": [{ "text": text }] })
        })
        .collect();
    contents.push(json!({ "role": "user", "parts": [{ "text": prompt }] }));
    json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": contents,
    })
}

/// System prompt for chat, aware of the local date/time.
pub fn chat_system(now_local: &str) -> String {
    format!(
        "You are Neux, a concise assistant inside a Windows desktop overlay. \
         Answer in plain text (no markdown tables), in as few sentences as needed. \
         Current local date/time: {now_local}."
    )
}

/// Extract the reply text (or a readable error) from a `generateContent` response.
pub fn parse_response(v: &Value) -> Result<String, String> {
    if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
        return Err(msg.to_string());
    }
    let text: String = v
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect())
        .unwrap_or_default();
    if !text.trim().is_empty() {
        return Ok(text.trim().to_string());
    }
    match v.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
        Some(r) => Err(format!("Blocked by the model ({r})")),
        None => Err("The model returned an empty reply".to_string()),
    }
}

/// Model ids go into the URL path: allow only the characters real ids use.
fn valid_model(m: &str) -> bool {
    !m.is_empty() && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

/// POST the request (runs on the tokio runtime, never the UI thread).
pub async fn generate(key: &str, model: &str, body: &Value) -> Result<String, String> {
    let model = if valid_model(model) { model } else { DEFAULT_MODEL };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("http client build failed: {e}"))?;
    let resp = client
        .post(format!("{BASE_URL}/{model}:generateContent"))
        .header("x-goog-api-key", key)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() && v.pointer("/error/message").is_none() {
        return Err(format!("Gemini returned HTTP {status}"));
    }
    parse_response(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_has_history_then_prompt() {
        let hist = vec![(true, "hi".to_string()), (false, "hello".to_string())];
        let v = build_request("sys", &hist, "next");
        assert_eq!(v["systemInstruction"]["parts"][0]["text"], "sys");
        let c = v["contents"].as_array().unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[1]["role"], "model");
        assert_eq!(c[2]["role"], "user");
        assert_eq!(c[2]["parts"][0]["text"], "next");
    }

    #[test]
    fn parses_reply_error_and_block() {
        let ok = json!({"candidates":[{"content":{"parts":[{"text":"A "},{"text":"B"}]}}]});
        assert_eq!(parse_response(&ok).unwrap(), "A B");
        let err = json!({"error":{"message":"API key not valid"}});
        assert_eq!(parse_response(&err).unwrap_err(), "API key not valid");
        let blocked = json!({"promptFeedback":{"blockReason":"SAFETY"}});
        assert!(parse_response(&blocked).unwrap_err().contains("SAFETY"));
        assert!(parse_response(&json!({})).is_err());
    }

    #[test]
    fn model_ids_are_validated() {
        assert!(valid_model("gemini-2.5-flash"));
        assert!(!valid_model("a/b?x=1"));
        assert!(!valid_model(""));
    }
}
