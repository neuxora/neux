//! Ask Neux logic: intent routing (math / currency / translate / chat), currency query parsing,
//! text wrapping and the background jobs (currency, LLM providers). No UI code here.

#[path = "llm.rs"]
pub mod llm;

use crate::platform::events::{AppEvent, EventBus};
use crate::services::gemini::{self, Turn};
use self::llm::{LlmConfig, Provider};
use crate::services::{currency, dpapi, math, store, translate};

/// What the typed text means.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    Empty,
    Math(f64),
    Currency { amount: f64, from: String, to: String },
    Translate(String),
    Chat(String),
}

/// Route the input. Translate mode wins over everything; then currency, math, else chat.
pub fn route(input: &str, translate_mode: bool) -> Intent {
    let t = input.trim();
    if t.is_empty() {
        return Intent::Empty;
    }
    if translate_mode {
        return Intent::Translate(t.to_string());
    }
    if let Some((amount, from, to)) = parse_currency_query(t) {
        return Intent::Currency { amount, from, to };
    }
    if looks_like_math(t) {
        if let Ok(v) = math::evaluate_expression(t) {
            return Intent::Math(v);
        }
    }
    Intent::Chat(t.to_string())
}

/// True when only math characters are present, with at least one digit and one operator.
fn looks_like_math(s: &str) -> bool {
    let s = s.trim_end_matches('=');
    s.chars().any(|c| c.is_ascii_digit())
        && s.chars().any(|c| "+-*/%^×÷".contains(c))
        && s.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "+-*/%^×÷().=".contains(c))
}

/// A currency query ending in `=` is sent without waiting for Enter (Nusa-style `100 usd to idr =`).
pub fn wants_auto_send(input: &str) -> bool {
    input.trim_end().ends_with('=') && matches!(route(input, false), Intent::Currency { .. })
}

const SYMBOLS: [(&str, &str); 7] = [
    ("rp", "IDR"),
    ("$", "USD"),
    ("€", "EUR"),
    ("£", "GBP"),
    ("¥", "JPY"),
    ("₹", "INR"),
    ("₩", "KRW"),
];

fn parse_amount(s: &str) -> Option<f64> {
    let t: String = s.chars().filter(|c| *c != ',' && !c.is_whitespace()).collect();
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_code(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some((_, c)) = SYMBOLS.iter().find(|(sym, _)| *sym == s) {
        return Some(c.to_string());
    }
    (s.chars().count() == 3 && s.chars().all(char::is_alphabetic)).then(|| s.to_uppercase())
}

pub fn parse_amount_code(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    if let Some((sym, code)) = SYMBOLS.iter().find(|(sym, _)| s.starts_with(sym)) {
        if let Some(a) = parse_amount(&s[sym.len()..]) {
            return Some((a, code.to_string()));
        }
    }
    let first_alpha = s.find(char::is_alphabetic)?;
    if first_alpha == 0 {
        let end = s.find(|c: char| !c.is_alphabetic()).unwrap_or(s.len());
        let code = parse_code(&s[..end])?;
        return Some((parse_amount(&s[end..])?, code));
    }
    let (a, c) = s.split_at(first_alpha);
    Some((parse_amount(a)?, parse_code(c)?))
}

/// Parse `100 usd to idr`, `$5 in eur`, `usd 20 -> jpy`, `1,000 eur ke idr =`, ...
pub fn parse_currency_query(input: &str) -> Option<(f64, String, String)> {
    let lower = input.trim().trim_end_matches('=').trim().to_lowercase();
    const SEPS: [&str; 6] = ["->", "=>", " into ", " to ", " in ", " ke "];
    let (i, len) = SEPS
        .iter()
        .filter_map(|sep| lower.find(sep).map(|i| (i, sep.len())))
        .min_by_key(|&(i, _)| i)?;
    let (amount, from) = parse_amount_code(&lower[..i])?;
    let to = parse_code(&lower[i + len..])?;
    Some((amount, from, to))
}

/// `1234567.891` -> `1,234,567.89`; `84.0` -> `84`; small values keep up to 6 decimals.
pub fn fmt_number(v: f64) -> String {
    let (decimals, grouped) = if v.abs() >= 1000.0 { (2, true) } else { (6, false) };
    let mut s = format!("{v:.decimals$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if !grouped {
        return s;
    }
    let (sign, rest) = s.strip_prefix('-').map_or(("", s.as_str()), |r| ("-", r));
    let (int, frac) = rest.split_once('.').map_or((rest, ""), |(i, f)| (i, f));
    let mut out = String::new();
    for (n, ch) in int.chars().enumerate() {
        if n > 0 && (int.len() - n) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if frac.is_empty() {
        format!("{sign}{out}")
    } else {
        format!("{sign}{out}.{frac}")
    }
}

/// Greedy word wrap using `measure` (pixel width of a string). Honors `\n`, breaks overlong words.
pub fn wrap_lines(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if measure(&cand) <= max_w {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            // Word alone too wide: split it by chars.
            for ch in word.chars() {
                let mut next = cur.clone();
                next.push(ch);
                if measure(&next) > max_w && !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    cur.push(ch);
                } else {
                    cur = next;
                }
            }
        }
        lines.push(cur);
    }
    lines
}

/// Chat prompt: OCR/context text (if any) followed by the question.
pub fn compose_prompt(context: Option<&str>, question: &str) -> String {
    match context {
        Some(c) if !c.trim().is_empty() => {
            let q = if question.trim().is_empty() { "Explain this text." } else { question };
            format!("Context text:\n\"\"\"\n{c}\n\"\"\"\n\n{q}")
        }
        _ => question.to_string(),
    }
}

/// Background work requested by the UI.
#[derive(Debug, Clone)]
pub enum Job {
    Currency { amount: f64, from: String, to: String },
    Chat { history: Vec<Turn>, prompt: String },
    Translate { text: String, from: String, to: String },
}

pub const NO_KEY_MSG: &str = "Set your Gemini key in Settings";

/// Run `job` on the tokio runtime and report streamed `AppEvent::AskChunk { id, .. }` deltas
/// plus the final `AppEvent::AskReply { id, .. }` on the bus.
pub fn spawn_job(rt: &tokio::runtime::Runtime, bus: EventBus, id: u64, job: Job, model: String) {
    rt.spawn(async move {
        let cfg = LlmConfig::from_settings(&store::load_ask_settings(), &model);
        let mut on_delta = |delta: String| {
            bus.emit(AppEvent::AskChunk { id, delta });
        };
        let result = run_job(job, &cfg, &mut on_delta).await;
        bus.emit(AppEvent::AskReply { id, result });
    });
}

async fn run_job(
    job: Job,
    cfg: &LlmConfig,
    on_delta: &mut (dyn FnMut(String) + Send),
) -> Result<String, String> {
    if let Job::Currency { amount, from, to } = &job {
        let r = currency::convert_currency(*amount, from, to).await?;
        return Ok(format!(
            "{} {} = {} {}",
            fmt_number(r.amount),
            r.from,
            fmt_number(r.result),
            r.to
        ));
    }
    let (system, history, prompt) = match job {
        Job::Chat { history, prompt } => {
            let now = chrono::Local::now().format("%A, %Y-%m-%d %H:%M").to_string();
            (gemini::chat_system(&now), history, prompt)
        }
        Job::Translate { text, from, to } => (
            translate::SYSTEM.to_string(),
            Vec::new(),
            translate::build_prompt(&text, &from, &to),
        ),
        Job::Currency { .. } => unreachable!(),
    };
    let key = match cfg.provider {
        Provider::Gemini => Some(dpapi::load_ai_key()?.ok_or_else(|| NO_KEY_MSG.to_string())?),
        Provider::OpenAi => dpapi::load_openai_key()?,
        Provider::Ollama => None,
    };
    llm::complete(cfg, &system, &history, &prompt, key.as_deref(), on_delta).await
}

/// G6: `10m`, `90s`, `1h30m`, `1h 30m`, optional leading `timer`, optional trailing label.
/// Rejects 0, > 24 h and anything that does not start with a duration.
pub fn parse_timer(input: &str) -> Option<(std::time::Duration, Option<String>)> {
    let lower = input.trim().to_lowercase();
    let mut toks = lower.split_whitespace().peekable();
    if toks.peek() == Some(&"timer") {
        toks.next();
    }
    let mut secs = 0u64;
    let mut any = false;
    while let Some(t) = toks.peek() {
        let Some(s) = duration_token(t) else { break };
        secs = secs.checked_add(s)?;
        any = true;
        toks.next();
    }
    if !any || secs == 0 || secs > 24 * 3600 {
        return None;
    }
    let label = toks.collect::<Vec<_>>().join(" ");
    Some((std::time::Duration::from_secs(secs), Some(label).filter(|l| !l.is_empty())))
}

/// One token made only of `<digits><h|m|s>` groups (e.g. `1h30m`) -> seconds.
fn duration_token(t: &str) -> Option<u64> {
    let (mut total, mut num, mut digits) = (0u64, 0u64, false);
    for c in t.chars() {
        if let Some(d) = c.to_digit(10) {
            num = num.checked_mul(10)?.checked_add(d as u64)?;
            digits = true;
        } else {
            let mul = match c {
                'h' => 3600,
                'm' => 60,
                's' => 1,
                _ => return None,
            };
            if !digits {
                return None;
            }
            total = total.checked_add(num.checked_mul(mul)?)?;
            (num, digits) = (0, false);
        }
    }
    (!digits).then_some(total)
}

/// `stop timer` / `timer stop`.
pub fn is_stop_timer(input: &str) -> bool {
    let l = input.trim().to_lowercase();
    l == "stop timer" || l == "timer stop" || l == "stop timers"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_parse() {
        use std::time::Duration as D;
        assert_eq!(parse_timer("10m"), Some((D::from_secs(600), None)));
        assert_eq!(parse_timer("90s"), Some((D::from_secs(90), None)));
        assert_eq!(parse_timer("1h30m"), Some((D::from_secs(5400), None)));
        assert_eq!(parse_timer("1h 30m"), Some((D::from_secs(5400), None)));
        assert_eq!(parse_timer("10m tea"), Some((D::from_secs(600), Some("tea".into()))));
        assert_eq!(parse_timer("Timer 5m pasta now"), Some((D::from_secs(300), Some("pasta now".into()))));
        for bad in ["", "timer", "0m", "0s", "25h", "5", "tea 10m", "5 apples", "m", "10x", "hello"] {
            assert_eq!(parse_timer(bad), None, "{bad}");
        }
        assert!(parse_timer("24h").is_some());
        assert!(is_stop_timer("Stop timer") && is_stop_timer("timer stop") && !is_stop_timer("timer"));
    }

    #[test]
    fn routes_intents() {
        assert_eq!(route("  ", false), Intent::Empty);
        assert_eq!(route("12 × 7 =", false), Intent::Math(84.0));
        assert_eq!(route("2+2", false), Intent::Math(4.0));
        assert!(matches!(route("100 usd to idr", false), Intent::Currency { .. }));
        assert!(matches!(route("what is rust?", false), Intent::Chat(_)));
        assert!(matches!(route("what is 2+2", false), Intent::Chat(_)));
        assert!(matches!(route("42", false), Intent::Chat(_)));
        assert!(matches!(route("2+2", true), Intent::Translate(_)));
        assert!(matches!(route("1/0", false), Intent::Chat(_)));
    }

    #[test]
    fn parses_currency_queries() {
        let p = |s| parse_currency_query(s);
        assert_eq!(p("100 usd to idr ="), Some((100.0, "USD".into(), "IDR".into())));
        assert_eq!(p("$5 in eur"), Some((5.0, "USD".into(), "EUR".into())));
        assert_eq!(p("usd 20 -> jpy"), Some((20.0, "USD".into(), "JPY".into())));
        assert_eq!(p("1,000 EUR ke idr"), Some((1000.0, "EUR".into(), "IDR".into())));
        assert_eq!(p("Rp 50000 into usd"), Some((50000.0, "IDR".into(), "USD".into())));
        assert_eq!(p("3.5eur => gbp"), Some((3.5, "EUR".into(), "GBP".into())));
        assert_eq!(p("hello to world"), None);
        assert_eq!(p("100 to idr"), None);
        assert_eq!(p("tell me in english"), None);
    }

    #[test]
    fn auto_send_only_for_currency_with_equals() {
        assert!(wants_auto_send("100 usd to idr ="));
        assert!(!wants_auto_send("100 usd to idr"));
        assert!(!wants_auto_send("2+2="));
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(fmt_number(84.0), "84");
        assert_eq!(fmt_number(1_234_567.891), "1,234,567.89");
        assert_eq!(fmt_number(-1500.5), "-1,500.5");
        assert_eq!(fmt_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn wraps_words_newlines_and_long_words() {
        let m = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap_lines("aaa bbb ccc", 7.0, &m), vec!["aaa bbb", "ccc"]);
        assert_eq!(wrap_lines("ab\n\ncd", 10.0, &m), vec!["ab", "", "cd"]);
        assert_eq!(wrap_lines("abcdefgh ij", 3.0, &m), vec!["abc", "def", "gh", "ij"]);
        assert_eq!(wrap_lines("", 5.0, &m), vec![""]);
    }

    #[test]
    fn prompt_includes_context() {
        let p = compose_prompt(Some("some text"), "");
        assert!(p.contains("some text") && p.ends_with("Explain this text."));
        assert_eq!(compose_prompt(None, "hi"), "hi");
    }
}
