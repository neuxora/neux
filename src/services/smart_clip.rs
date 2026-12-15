//! Smart clipboard: classify freshly copied text into one actionable suggestion (currency amount,
//! math expression, URL, text with a time). Reuses the Ask Xarr parsers; no UI code here.

use crate::services::ask::{self, fmt_number, Intent};

/// What the copied text can become.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipSuggestion {
    /// Needs a rate lookup (background job); answer arrives later.
    Currency { amount: f64, from: String, to: String },
    Math { expr: String, result: f64 },
    Url(String),
    /// Task text ready for the To-do parser (`Call @14:30`).
    Todo(String),
}

impl ClipSuggestion {
    /// Left-hand text of the pill; `None` while a currency rate is still loading.
    pub fn answer(&self) -> Option<String> {
        match self {
            Self::Currency { .. } => None,
            Self::Math { expr, result } => Some(format!("{expr} = {}", fmt_number(*result))),
            Self::Url(u) => Some(u.clone()),
            Self::Todo(t) => Some(t.clone()),
        }
    }

    /// Label of the single action chip.
    pub fn chip(&self) -> &'static str {
        match self {
            Self::Currency { .. } | Self::Math { .. } => "Copy",
            Self::Url(_) => "Open",
            Self::Todo(_) => "Add",
        }
    }
}

const MAX_LEN: usize = 200;
/// Codes accepted for the bare `100 usd` / `25 eur` form (explicit `to` forms accept any code).
const KNOWN_CODES: [&str; 14] = [
    "USD", "EUR", "GBP", "JPY", "IDR", "CNY", "AUD", "CAD", "CHF", "SGD", "MYR", "INR", "KRW", "THB",
];

pub fn classify_clip(text: &str) -> Option<ClipSuggestion> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > MAX_LEN {
        return None;
    }
    if is_url(t) {
        return Some(ClipSuggestion::Url(t.to_string()));
    }
    if let Some(c) = classify_currency(t) {
        return Some(c);
    }
    if let Some(m) = classify_math(t) {
        return Some(m);
    }
    classify_todo(t)
}

fn is_url(t: &str) -> bool {
    if t.chars().any(char::is_whitespace) {
        return false;
    }
    let l = t.to_ascii_lowercase();
    let rest = l
        .strip_prefix("https://")
        .or_else(|| l.strip_prefix("http://"))
        .or_else(|| l.strip_prefix("www."));
    rest.is_some_and(|r| r.contains('.') || l.starts_with("http"))
        && rest.is_some_and(|r| !r.is_empty())
}

/// `Rp 50.000` / `50.000 idr`: dots that group exactly three digits are thousands separators.
fn strip_idr_dots(s: &str) -> String {
    let l = s.to_lowercase();
    if !(l.contains("rp") || l.contains("idr")) {
        return l;
    }
    let c: Vec<char> = l.chars().collect();
    let mut out = String::new();
    for (i, &ch) in c.iter().enumerate() {
        let grouped = ch == '.'
            && i > 0
            && c[i - 1].is_ascii_digit()
            && c.get(i + 1..i + 4).is_some_and(|g| g.iter().all(char::is_ascii_digit))
            && !c.get(i + 4).is_some_and(char::is_ascii_digit);
        if !grouped {
            out.push(ch);
        }
    }
    out
}

fn classify_currency(t: &str) -> Option<ClipSuggestion> {
    let norm = strip_idr_dots(t);
    if let Some((amount, from, to)) = ask::parse_currency_query(&norm) {
        return Some(ClipSuggestion::Currency { amount, from, to });
    }
    let (amount, from) = ask::parse_amount_code(&norm)?;
    let is_symbol = !norm.trim_start().starts_with(|c: char| c.is_alphabetic()) && !norm.trim_end().ends_with(|c: char| c.is_alphabetic());
    if !is_symbol && !KNOWN_CODES.contains(&from.as_str()) {
        return None;
    }
    let to = if from == "IDR" { "USD" } else { "IDR" };
    (from != to).then(|| ClipSuggestion::Currency { amount, from, to: to.into() })
}

fn classify_math(t: &str) -> Option<ClipSuggestion> {
    let Intent::Math(result) = ask::route(t, false) else {
        return None;
    };
    let expr = t.trim_end_matches('=').trim();
    let body = expr.trim_start_matches('-');
    // A bare negative number is not an expression; dates / phone numbers / ranges (`2024-01-05`,
    // `1/2/2024`) have no spaces and only `-` or `/` operators.
    let has_op = body.chars().any(|c| "+-*/%^×÷".contains(c));
    let date_like = !expr.chars().any(char::is_whitespace)
        && !expr.chars().any(|c| "+*%^×÷()".contains(c));
    (has_op && !date_like && result.is_finite()).then(|| ClipSuggestion::Math { expr: expr.to_string(), result })
}

/// `14:30` / `@14:30` (optionally `@13:00-14:15`) as a whole word -> (word index, has '@').
fn find_time(words: &[&str]) -> Option<(usize, bool)> {
    words.iter().enumerate().find_map(|(i, w)| {
        let at = w.starts_with('@');
        let w = w.trim_start_matches('@').trim_end_matches([',', '.', ';', ')']);
        let w = if at { w.split('-').next().unwrap_or(w) } else { w };
        let (h, m) = w.split_once(':')?;
        let ok = (1..=2).contains(&h.len())
            && m.len() == 2
            && h.bytes().all(|b| b.is_ascii_digit())
            && m.bytes().all(|b| b.is_ascii_digit())
            && h.parse::<u32>().ok()? < 24
            && m.parse::<u32>().ok()? < 60;
        ok.then_some((i, at))
    })
}

fn classify_todo(t: &str) -> Option<ClipSuggestion> {
    if t.contains('\n') {
        return None;
    }
    let mut words: Vec<String> = t.split_whitespace().map(str::to_string).collect();
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let (i, at) = find_time(&refs)?;
    if words.len() < 2 {
        return None; // a bare time has no title
    }
    if !at {
        words[i] = format!("@{}", words[i].trim_end_matches([',', '.', ';', ')']));
    }
    Some(ClipSuggestion::Todo(words.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cur(a: f64, f: &str, t: &str) -> Option<ClipSuggestion> {
        Some(ClipSuggestion::Currency { amount: a, from: f.into(), to: t.into() })
    }

    #[test]
    fn plain_text_and_numbers_are_none() {
        for s in ["", "   ", "hello world", "42", "3.14", "1,000", "-5", "lorem ipsum dolor", "a@b.com", "10 min"] {
            assert_eq!(classify_clip(s), None, "{s:?}");
        }
        assert_eq!(classify_clip(&"x ".repeat(200)), None);
    }

    #[test]
    fn urls() {
        assert_eq!(classify_clip("https://example.com/a?b=1"), Some(ClipSuggestion::Url("https://example.com/a?b=1".into())));
        assert_eq!(classify_clip("  www.rust-lang.org "), Some(ClipSuggestion::Url("www.rust-lang.org".into())));
        assert_eq!(classify_clip("http://localhost:3000"), Some(ClipSuggestion::Url("http://localhost:3000".into())));
        assert_eq!(classify_clip("see https://example.com now"), None);
        assert_eq!(classify_clip("https://"), None);
        assert_eq!(classify_clip("www."), None);
    }

    #[test]
    fn currency_explicit_and_bare() {
        assert_eq!(classify_clip("100 usd to idr"), cur(100.0, "USD", "IDR"));
        assert_eq!(classify_clip("100 usd"), cur(100.0, "USD", "IDR"));
        assert_eq!(classify_clip("$25"), cur(25.0, "USD", "IDR"));
        assert_eq!(classify_clip("€10"), cur(10.0, "EUR", "IDR"));
        assert_eq!(classify_clip("Rp 50.000"), cur(50000.0, "IDR", "USD"));
        assert_eq!(classify_clip("50.000 IDR"), cur(50000.0, "IDR", "USD"));
        assert_eq!(classify_clip("Rp 1.500.000"), cur(1_500_000.0, "IDR", "USD"));
        assert_eq!(classify_clip("5 eur in jpy"), cur(5.0, "EUR", "JPY"));
        assert_eq!(classify_clip("1,000 eur"), cur(1000.0, "EUR", "IDR"));
    }

    #[test]
    fn currency_rejects_unknown_codes() {
        assert_eq!(classify_clip("5 cat"), None);
        assert_eq!(classify_clip("12 apples"), None);
    }

    #[test]
    fn math() {
        assert_eq!(classify_clip("2+2"), Some(ClipSuggestion::Math { expr: "2+2".into(), result: 4.0 }));
        assert_eq!(classify_clip("12 * 3 ="), Some(ClipSuggestion::Math { expr: "12 * 3".into(), result: 36.0 }));
        assert_eq!(classify_clip("10 - 4"), Some(ClipSuggestion::Math { expr: "10 - 4".into(), result: 6.0 }));
        assert_eq!(classify_clip("(1+2)*3").unwrap().answer().unwrap(), "(1+2)*3 = 9");
        // dates, phone numbers, ranges, bare negatives
        for s in ["2024-01-05", "555-1234", "1/2/2024", "-5", "5-"] {
            assert_eq!(classify_clip(s), None, "{s:?}");
        }
    }

    #[test]
    fn todo_from_time() {
        assert_eq!(classify_clip("Call mom 14:30"), Some(ClipSuggestion::Todo("Call mom @14:30".into())));
        assert_eq!(classify_clip("Call mom @14:30"), Some(ClipSuggestion::Todo("Call mom @14:30".into())));
        assert_eq!(classify_clip("standup at 9:00, bring notes"), Some(ClipSuggestion::Todo("standup at @9:00 bring notes".into())));
        assert_eq!(classify_clip("Gym @13:00-14:15"), Some(ClipSuggestion::Todo("Gym @13:00-14:15".into())));
    }

    #[test]
    fn todo_rejects_bad_times_and_bare_times() {
        for s in ["14:30", "@14:30", "Hi 25:00", "ratio 3:99", "meet 1:5", "line one\nat 14:30"] {
            assert_eq!(classify_clip(s), None, "{s:?}");
        }
    }

    #[test]
    fn answer_and_chip() {
        let c = classify_clip("100 usd").unwrap();
        assert_eq!((c.answer(), c.chip()), (None, "Copy"));
        let u = classify_clip("https://a.io").unwrap();
        assert_eq!((u.answer().as_deref(), u.chip()), (Some("https://a.io"), "Open"));
        assert_eq!(classify_clip("Call 14:30").unwrap().chip(), "Add");
    }
}
