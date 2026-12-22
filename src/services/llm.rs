//! Multi-provider LLM client for Ask Neux: Gemini (BYOK), Ollama (local) and
//! OpenAI-compatible endpoints. Request building and stream parsing are pure functions;
//! HTTP calls run on the tokio runtime and never on the UI thread.

use std::time::Duration;

use serde_json::{json, Value};

use crate::services::gemini::{self, Turn};
use crate::services::store::AskXarrSettings;

pub const DEFAULT_OLLAMA_URL: &str = "http://localhost:11434";
pub const DEFAULT_OLLAMA_MODEL: &str = "llama3.2";
pub const DEFAULT_OPENAI_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4o-mini";
pub const NO_GEMINI_KEY_MSG: &str = "Set your Gemini key in Settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Gemini,
    Ollama,
    OpenAi,
}

impl Provider {
    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "ollama" => Self::Ollama,
            "openai" => Self::OpenAi,
            _ => Self::Gemini,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
            Self::OpenAi => "openai",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmConfig {
    pub provider: Provider,
    pub gemini_model: String,
    pub ollama_url: String,
    pub ollama_model: String,
    pub openai_url: String,
    pub openai_model: String,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: Provider::Gemini,
            gemini_model: gemini::DEFAULT_MODEL.to_string(),
            ollama_url: DEFAULT_OLLAMA_URL.to_string(),
            ollama_model: DEFAULT_OLLAMA_MODEL.to_string(),
            openai_url: DEFAULT_OPENAI_URL.to_string(),
            openai_model: DEFAULT_OPENAI_MODEL.to_string(),
        }
    }
}

fn non_empty_or(s: &str, fallback: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        fallback.to_string()
    } else {
        t.to_string()
    }
}

impl LlmConfig {
    pub fn from_settings(s: &AskXarrSettings, fallback_model: &str) -> Self {
        let gemini_model = if !s.model.trim().is_empty() {
            s.model.trim().to_string()
        } else if !fallback_model.trim().is_empty() {
            fallback_model.trim().to_string()
        } else {
            gemini::DEFAULT_MODEL.to_string()
        };
        Self {
            provider: Provider::from_id(&s.provider),
            gemini_model,
            ollama_url: non_empty_or(&s.ollama_url, DEFAULT_OLLAMA_URL),
            ollama_model: non_empty_or(&s.ollama_model, DEFAULT_OLLAMA_MODEL),
            openai_url: non_empty_or(&s.openai_url, DEFAULT_OPENAI_URL),
            openai_model: non_empty_or(&s.openai_model, DEFAULT_OPENAI_MODEL),
        }
    }
}

/// Chat messages in the OpenAI/Ollama `{role, content}` shape.
pub fn build_messages(system: &str, history: &[Turn], prompt: &str) -> Vec<Value> {
    let mut msgs = Vec::with_capacity(history.len() + 2);
    if !system.trim().is_empty() {
        msgs.push(json!({ "role": "system", "content": system }));
    }
    for (user, text) in history {
        msgs.push(json!({
            "role": if *user { "user" } else { "assistant" },
            "content": text,
        }));
    }
    msgs.push(json!({ "role": "user", "content": prompt }));
    msgs
}

/// Build the Ollama `/api/chat` request body.
pub fn build_ollama_request(
    model: &str,
    system: &str,
    history: &[Turn],
    prompt: &str,
    stream: bool,
) -> Value {
    json!({
        "model": model,
        "messages": build_messages(system, history, prompt),
        "stream": stream,
    })
}

/// Build the OpenAI-compatible `/chat/completions` request body.
pub fn build_openai_request(
    model: &str,
    system: &str,
    history: &[Turn],
    prompt: &str,
    stream: bool,
) -> Value {
    json!({
        "model": model,
        "messages": build_messages(system, history, prompt),
        "stream": stream,
    })
}

/// Extract the reply text (or a readable error) from an Ollama `/api/chat` response.
pub fn parse_ollama_response(v: &Value) -> Result<String, String> {
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let text = v
        .pointer("/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    if text.trim().is_empty() {
        return Err("The model returned an empty reply".to_string());
    }
    Ok(text.trim().to_string())
}

/// Extract the reply text (or a readable error) from an OpenAI-compatible response.
pub fn parse_openai_response(v: &Value) -> Result<String, String> {
    if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
        return Err(msg.to_string());
    }
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let text = v
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    if text.trim().is_empty() {
        return Err("The model returned an empty reply".to_string());
    }
    Ok(text.trim().to_string())
}

/// One parsed stream line: optional text delta plus whether the provider signalled completion.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StreamEvent {
    pub delta: Option<String>,
    pub done: bool,
}

/// Parse one SSE line from an OpenAI-compatible stream (`data: {...}` / `data: [DONE]`).
pub fn parse_openai_sse_line(line: &str) -> Result<StreamEvent, String> {
    let line = line.trim();
    let Some(rest) = line.strip_prefix("data:") else {
        return Ok(StreamEvent::default());
    };
    let data = rest.trim();
    if data.is_empty() {
        return Ok(StreamEvent::default());
    }
    if data == "[DONE]" {
        return Ok(StreamEvent {
            delta: None,
            done: true,
        });
    }
    let v: Value = serde_json::from_str(data).map_err(|e| format!("Invalid stream chunk: {e}"))?;
    if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
        return Err(msg.to_string());
    }
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let delta = v
        .pointer("/choices/0/delta/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(StreamEvent {
        delta: (!delta.is_empty()).then(|| delta.to_string()),
        done: false,
    })
}

/// Parse one NDJSON line from an Ollama `/api/chat` stream.
pub fn parse_ollama_ndjson_line(line: &str) -> Result<StreamEvent, String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(StreamEvent::default());
    }
    let v: Value = serde_json::from_str(line).map_err(|e| format!("Invalid stream chunk: {e}"))?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let delta = v
        .pointer("/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
    Ok(StreamEvent {
        delta: (!delta.is_empty()).then(|| delta.to_string()),
        done,
    })
}

/// Split complete newline-terminated lines out of a byte buffer, trimming `\r\n` and skipping blanks.
pub fn take_lines(buf: &mut Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
        let raw: Vec<u8> = buf.drain(..=pos).collect();
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim_end_matches(['\r', '\n']);
        if !line.trim().is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

/// Join a configurable base URL with an endpoint path without doubling slashes.
pub fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("http client build failed: {e}"))
}

fn http_error(provider: &str, status: u16, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(msg) = v.get("error").and_then(Value::as_str) {
            return msg.to_string();
        }
    }
    let snippet: String = body.trim().chars().take(200).collect();
    if snippet.is_empty() {
        format!("{provider} returned HTTP {status}")
    } else {
        format!("{provider} returned HTTP {status}: {snippet}")
    }
}

async fn read_stream(
    mut resp: reqwest::Response,
    provider: &str,
    parse_line: fn(&str) -> Result<StreamEvent, String>,
    on_delta: &mut (dyn FnMut(String) + Send),
) -> Result<String, String> {
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(http_error(provider, status.as_u16(), &body));
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut full = String::new();
    let mut done = false;
    while !done {
        let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Stream error: {e}"))?
        else {
            break;
        };
        buf.extend_from_slice(&chunk);
        for line in take_lines(&mut buf) {
            let ev = parse_line(&line)?;
            if let Some(delta) = ev.delta {
                full.push_str(&delta);
                on_delta(delta);
            }
            if ev.done {
                done = true;
                break;
            }
        }
    }
    if !done && !buf.is_empty() {
        let tail = String::from_utf8_lossy(&buf).trim().to_string();
        if !tail.is_empty() {
            let ev = parse_line(&tail)?;
            if let Some(delta) = ev.delta {
                full.push_str(&delta);
                on_delta(delta);
            }
            done = ev.done;
        }
    }
    if !done {
        return Err(format!("{provider} stream ended before completion"));
    }
    let text = full.trim().to_string();
    if text.is_empty() {
        Err("The model returned an empty reply".to_string())
    } else {
        Ok(text)
    }
}

async fn ollama_stream(
    cfg: &LlmConfig,
    system: &str,
    history: &[Turn],
    prompt: &str,
    on_delta: &mut (dyn FnMut(String) + Send),
) -> Result<String, String> {
    let body = build_ollama_request(&cfg.ollama_model, system, history, prompt, true);
    let client = http_client(120)?;
    let resp = client
        .post(join_url(&cfg.ollama_url, "api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    read_stream(resp, "Ollama", parse_ollama_ndjson_line, on_delta).await
}

async fn ollama_full(
    cfg: &LlmConfig,
    system: &str,
    history: &[Turn],
    prompt: &str,
) -> Result<String, String> {
    let body = build_ollama_request(&cfg.ollama_model, system, history, prompt, false);
    let client = http_client(60)?;
    let resp = client
        .post(join_url(&cfg.ollama_url, "api/chat"))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() && v.get("error").is_none() {
        return Err(format!("Ollama returned HTTP {status}"));
    }
    parse_ollama_response(&v)
}

fn openai_post(
    client: &reqwest::Client,
    cfg: &LlmConfig,
    body: &Value,
    key: Option<&str>,
) -> reqwest::RequestBuilder {
    let mut req = client
        .post(join_url(&cfg.openai_url, "chat/completions"))
        .json(body);
    if let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    req
}

async fn openai_stream(
    cfg: &LlmConfig,
    system: &str,
    history: &[Turn],
    prompt: &str,
    key: Option<&str>,
    on_delta: &mut (dyn FnMut(String) + Send),
) -> Result<String, String> {
    let body = build_openai_request(&cfg.openai_model, system, history, prompt, true);
    let client = http_client(120)?;
    let resp = openai_post(&client, cfg, &body, key)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    read_stream(resp, "OpenAI", parse_openai_sse_line, on_delta).await
}

async fn openai_full(
    cfg: &LlmConfig,
    system: &str,
    history: &[Turn],
    prompt: &str,
    key: Option<&str>,
) -> Result<String, String> {
    let body = build_openai_request(&cfg.openai_model, system, history, prompt, false);
    let client = http_client(60)?;
    let resp = openai_post(&client, cfg, &body, key)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() && v.pointer("/error/message").is_none() && v.get("error").is_none() {
        return Err(format!("OpenAI returned HTTP {status}"));
    }
    parse_openai_response(&v)
}

/// Run one chat/translate request through the configured provider, emitting streamed deltas
/// (when the provider supports streaming) and returning the full reply text.
pub async fn complete(
    cfg: &LlmConfig,
    system: &str,
    history: &[Turn],
    prompt: &str,
    key: Option<&str>,
    on_delta: &mut (dyn FnMut(String) + Send),
) -> Result<String, String> {
    match cfg.provider {
        Provider::Gemini => {
            let key = key.ok_or_else(|| NO_GEMINI_KEY_MSG.to_string())?;
            let body = gemini::build_request(system, history, prompt);
            gemini::generate(key, &cfg.gemini_model, &body).await
        }
        Provider::Ollama => {
            let mut any = false;
            let streamed = {
                let mut emit = |delta: String| {
                    any = true;
                    on_delta(delta);
                };
                ollama_stream(cfg, system, history, prompt, &mut emit).await
            };
            match streamed {
                Ok(text) => Ok(text),
                Err(e) if !any => match ollama_full(cfg, system, history, prompt).await {
                    Ok(text) => Ok(text),
                    Err(fallback_err) => Err(format!("{e} (fallback: {fallback_err})")),
                },
                Err(e) => Err(e),
            }
        }
        Provider::OpenAi => {
            let mut any = false;
            let streamed = {
                let mut emit = |delta: String| {
                    any = true;
                    on_delta(delta);
                };
                openai_stream(cfg, system, history, prompt, key, &mut emit).await
            };
            match streamed {
                Ok(text) => Ok(text),
                Err(e) if !any => match openai_full(cfg, system, history, prompt, key).await {
                    Ok(text) => Ok(text),
                    Err(fallback_err) => Err(format!("{e} (fallback: {fallback_err})")),
                },
                Err(e) => Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hist() -> Vec<Turn> {
        vec![(true, "hi".to_string()), (false, "hello".to_string())]
    }

    #[test]
    fn provider_ids_parse_and_default_to_gemini() {
        assert_eq!(Provider::from_id("gemini"), Provider::Gemini);
        assert_eq!(Provider::from_id(" Ollama "), Provider::Ollama);
        assert_eq!(Provider::from_id("OPENAI"), Provider::OpenAi);
        assert_eq!(Provider::from_id("unknown"), Provider::Gemini);
        assert_eq!(Provider::from_id(""), Provider::Gemini);
        assert_eq!(Provider::Ollama.id(), "ollama");
        assert_eq!(Provider::OpenAi.id(), "openai");
        assert_eq!(Provider::Gemini.id(), "gemini");
    }

    #[test]
    fn config_from_settings_fills_defaults_and_keeps_overrides() {
        let mut s = AskXarrSettings::default();
        let cfg = LlmConfig::from_settings(&s, "");
        assert_eq!(cfg.provider, Provider::Gemini);
        assert_eq!(cfg.gemini_model, "gemini-2.5-flash");
        assert_eq!(cfg.ollama_url, DEFAULT_OLLAMA_URL);
        assert_eq!(cfg.ollama_model, DEFAULT_OLLAMA_MODEL);
        assert_eq!(cfg.openai_url, DEFAULT_OPENAI_URL);
        assert_eq!(cfg.openai_model, DEFAULT_OPENAI_MODEL);

        s.provider = "ollama".to_string();
        s.ollama_url = " http://192.168.1.5:11434/ ".to_string();
        s.ollama_model = "qwen2.5".to_string();
        s.openai_url = "".to_string();
        s.openai_model = "  ".to_string();
        let cfg = LlmConfig::from_settings(&s, "ignored");
        assert_eq!(cfg.provider, Provider::Ollama);
        assert_eq!(cfg.ollama_url, "http://192.168.1.5:11434/");
        assert_eq!(cfg.ollama_model, "qwen2.5");
        assert_eq!(cfg.openai_url, DEFAULT_OPENAI_URL);
        assert_eq!(cfg.openai_model, DEFAULT_OPENAI_MODEL);
    }

    #[test]
    fn builds_ollama_request_with_system_history_and_prompt() {
        let v = build_ollama_request("llama3.2", "sys", &hist(), "next", true);
        assert_eq!(v["model"], "llama3.2");
        assert_eq!(v["stream"], true);
        let msgs = v["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[0]["content"], "sys");
        assert_eq!(msgs[1]["role"], "user");
        assert_eq!(msgs[2]["role"], "assistant");
        assert_eq!(msgs[2]["content"], "hello");
        assert_eq!(msgs[3]["role"], "user");
        assert_eq!(msgs[3]["content"], "next");
    }

    #[test]
    fn builds_openai_request_and_skips_empty_system() {
        let v = build_openai_request("gpt-4o-mini", "", &[], "hi", false);
        assert_eq!(v["model"], "gpt-4o-mini");
        assert_eq!(v["stream"], false);
        let msgs = v["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], "hi");
    }

    #[test]
    fn parses_ollama_and_openai_full_responses() {
        let ok = json!({"message":{"role":"assistant","content":" hello "}});
        assert_eq!(parse_ollama_response(&ok).unwrap(), "hello");
        let err = json!({"error":"model not found"});
        assert_eq!(parse_ollama_response(&err).unwrap_err(), "model not found");
        assert!(parse_ollama_response(&json!({"message":{"content":" "}})).is_err());

        let ok = json!({"choices":[{"message":{"content":"world"}}]});
        assert_eq!(parse_openai_response(&ok).unwrap(), "world");
        let err = json!({"error":{"message":"bad key"}});
        assert_eq!(parse_openai_response(&err).unwrap_err(), "bad key");
        assert!(parse_openai_response(&json!({"choices":[]})).is_err());
    }

    #[test]
    fn parses_openai_sse_lines() {
        let line = r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#;
        let ev = parse_openai_sse_line(line).unwrap();
        assert_eq!(ev.delta.as_deref(), Some("Hel"));
        assert!(!ev.done);
        let ev = parse_openai_sse_line(r#"data:{"choices":[{"delta":{"content":"lo"}}]}"#).unwrap();
        assert_eq!(ev.delta.as_deref(), Some("lo"));
        assert!(!ev.done);
        let ev = parse_openai_sse_line("data: [DONE]").unwrap();
        assert_eq!(ev.delta, None);
        assert!(ev.done);
        assert_eq!(
            parse_openai_sse_line(": keep-alive").unwrap(),
            StreamEvent::default()
        );
        assert_eq!(
            parse_openai_sse_line("event: message").unwrap(),
            StreamEvent::default()
        );
        assert_eq!(
            parse_openai_sse_line(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#).unwrap(),
            StreamEvent::default()
        );
        assert_eq!(
            parse_openai_sse_line(r#"data: {"error":{"message":"rate limited"}}"#).unwrap_err(),
            "rate limited"
        );
        assert!(parse_openai_sse_line("data: {not json").is_err());
    }

    #[test]
    fn parses_ollama_ndjson_lines() {
        let line = r#"{"message":{"role":"assistant","content":"Hi"},"done":false}"#;
        let ev = parse_ollama_ndjson_line(line).unwrap();
        assert_eq!(ev.delta.as_deref(), Some("Hi"));
        assert!(!ev.done);
        let ev = parse_ollama_ndjson_line(r#"{"message":{"content":""},"done":true}"#).unwrap();
        assert_eq!(ev.delta, None);
        assert!(ev.done);
        let ev = parse_ollama_ndjson_line(r#"{"message":{"content":"end"},"done":true}"#).unwrap();
        assert_eq!(ev.delta.as_deref(), Some("end"));
        assert!(ev.done);
        assert_eq!(
            parse_ollama_ndjson_line(r#"{"error":"boom"}"#).unwrap_err(),
            "boom"
        );
        assert!(parse_ollama_ndjson_line("{oops").is_err());
        assert_eq!(
            parse_ollama_ndjson_line("  ").unwrap(),
            StreamEvent::default()
        );
    }

    #[test]
    fn take_lines_handles_split_chunks_crlf_and_blanks() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"data: {\"a\":1}\r\n\r\ndata: {\"b\"");
        assert_eq!(take_lines(&mut buf), vec!["data: {\"a\":1}"]);
        buf.extend_from_slice(b":2}\n");
        assert_eq!(take_lines(&mut buf), vec!["data: {\"b\":2}"]);
        assert!(buf.is_empty());
    }

    #[test]
    fn joins_urls_without_double_slashes() {
        assert_eq!(
            join_url("http://localhost:11434/", "/api/chat"),
            "http://localhost:11434/api/chat"
        );
        assert_eq!(
            join_url("http://localhost:1234/v1", "chat/completions"),
            "http://localhost:1234/v1/chat/completions"
        );
    }

    #[tokio::test]
    async fn gemini_without_key_errors_before_network() {
        let cfg = LlmConfig::default();
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let err = complete(&cfg, "sys", &[], "hi", None, &mut emit)
            .await
            .unwrap_err();
        assert_eq!(err, NO_GEMINI_KEY_MSG);
        assert!(deltas.is_empty());
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, Value) {
        use tokio::io::AsyncReadExt;
        let mut raw = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end;
        loop {
            let n = stream.read(&mut tmp).await.unwrap();
            assert!(n > 0, "client closed before headers");
            raw.extend_from_slice(&tmp[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
        let len: usize = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while raw.len() < header_end + len {
            let n = stream.read(&mut tmp).await.unwrap();
            assert!(n > 0, "client closed before body");
            raw.extend_from_slice(&tmp[..n]);
        }
        let body =
            serde_json::from_slice(&raw[header_end..header_end + len]).unwrap_or(Value::Null);
        (head, body)
    }

    async fn write_http_response(
        stream: &mut tokio::net::TcpStream,
        status: &str,
        content_type: &str,
        body: &str,
    ) {
        use tokio::io::AsyncWriteExt;
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(body.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
    }

    #[tokio::test]
    async fn ollama_streams_ndjson_deltas_and_returns_full_text() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (head, body) = read_http_request(&mut stream).await;
            assert!(head.starts_with("POST /api/chat "));
            assert_eq!(body["stream"], true);
            assert_eq!(body["model"], "llama3.2");
            let ndjson = concat!(
                "{\"message\":{\"content\":\"Hel\"},\"done\":false}\n",
                "{\"message\":{\"content\":\"lo\"},\"done\":false}\n",
                "{\"message\":{\"content\":\"\"},\"done\":true}\n"
            );
            write_http_response(&mut stream, "200 OK", "application/x-ndjson", ndjson).await;
        });
        let cfg = LlmConfig {
            provider: Provider::Ollama,
            ollama_url: format!("http://{addr}"),
            ..LlmConfig::default()
        };
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let text = complete(&cfg, "sys", &[], "hi", None, &mut emit)
            .await
            .unwrap();
        assert_eq!(text, "Hello");
        assert_eq!(deltas, vec!["Hel", "lo"]);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn openai_streams_sse_deltas_and_sends_optional_bearer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (head, body) = read_http_request(&mut stream).await;
            assert!(head.starts_with("POST /v1/chat/completions "));
            assert!(head
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-test"));
            assert_eq!(body["stream"], true);
            assert_eq!(body["model"], "local-model");
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hi \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"there\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            write_http_response(&mut stream, "200 OK", "text/event-stream", sse).await;
        });
        let cfg = LlmConfig {
            provider: Provider::OpenAi,
            openai_url: format!("http://{addr}/v1"),
            openai_model: "local-model".to_string(),
            ..LlmConfig::default()
        };
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let text = complete(&cfg, "sys", &[], "hi", Some("sk-test"), &mut emit)
            .await
            .unwrap();
        assert_eq!(text, "Hi there");
        assert_eq!(deltas, vec!["Hi ", "there"]);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn failed_stream_falls_back_to_full_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (_, body) = read_http_request(&mut stream).await;
            assert_eq!(body["stream"], true);
            write_http_response(
                &mut stream,
                "404 Not Found",
                "application/json",
                r#"{"error":"stream unsupported"}"#,
            )
            .await;
            drop(stream);

            let (mut stream, _) = listener.accept().await.unwrap();
            let (_, body) = read_http_request(&mut stream).await;
            assert_eq!(body["stream"], false);
            write_http_response(
                &mut stream,
                "200 OK",
                "application/json",
                r#"{"message":{"role":"assistant","content":"full reply"}}"#,
            )
            .await;
        });
        let cfg = LlmConfig {
            provider: Provider::Ollama,
            ollama_url: format!("http://{addr}"),
            ..LlmConfig::default()
        };
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let text = complete(&cfg, "sys", &[], "hi", None, &mut emit)
            .await
            .unwrap();
        assert_eq!(text, "full reply");
        assert!(deltas.is_empty());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn truncated_stream_without_done_signal_is_an_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut stream).await;
            let ndjson = "{\"message\":{\"content\":\"partial\"},\"done\":false}\n";
            write_http_response(&mut stream, "200 OK", "application/x-ndjson", ndjson).await;
        });
        let cfg = LlmConfig {
            provider: Provider::Ollama,
            ollama_url: format!("http://{addr}"),
            ..LlmConfig::default()
        };
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let err = complete(&cfg, "sys", &[], "hi", None, &mut emit)
            .await
            .unwrap_err();
        assert!(err.contains("before completion"), "{err}");
        assert_eq!(deltas, vec!["partial"]);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn truncated_openai_sse_without_done_line_is_an_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut stream).await;
            let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
            write_http_response(&mut stream, "200 OK", "text/event-stream", sse).await;
        });
        let cfg = LlmConfig {
            provider: Provider::OpenAi,
            openai_url: format!("http://{addr}/v1"),
            ..LlmConfig::default()
        };
        let mut deltas = Vec::new();
        let mut emit = |d: String| deltas.push(d);
        let err = complete(&cfg, "sys", &[], "hi", None, &mut emit)
            .await
            .unwrap_err();
        assert!(err.contains("before completion"), "{err}");
        assert_eq!(deltas, vec!["partial"]);
        server.await.unwrap();
    }
}
