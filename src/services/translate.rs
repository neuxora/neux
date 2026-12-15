//! Translate mode helpers for Ask Xarr: language table and prompt (translation runs through Gemini).

/// The 25 supported languages (`code`, display name). Source may additionally be `auto`.
pub const LANGS: [(&str, &str); 25] = [
    ("en", "English"),
    ("id", "Indonesian"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("pl", "Polish"),
    ("tr", "Turkish"),
    ("ar", "Arabic"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("bn", "Bengali"),
    ("th", "Thai"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ms", "Malay"),
    ("fil", "Filipino"),
    ("sv", "Swedish"),
    ("el", "Greek"),
];

/// Display name for a language code (`auto` -> "Auto-detect"; unknown codes echo back).
pub fn lang_name(code: &str) -> &str {
    if code == "auto" {
        return "Auto-detect";
    }
    LANGS.iter().find(|(c, _)| *c == code).map_or(code, |(_, n)| n)
}

/// Move `delta` steps through the language list (wrapping). `allow_auto` prepends `auto`.
pub fn step_lang(code: &str, delta: i32, allow_auto: bool) -> String {
    let mut all: Vec<&str> = Vec::with_capacity(26);
    if allow_auto {
        all.push("auto");
    }
    all.extend(LANGS.iter().map(|(c, _)| *c));
    let cur = all.iter().position(|c| *c == code).unwrap_or(0) as i32;
    let n = all.len() as i32;
    all[(cur + delta).rem_euclid(n) as usize].to_string()
}

/// System instruction for the translation call.
pub const SYSTEM: &str =
    "You are a translation engine. Output only the translated text, with no explanations or quotes.";

/// User prompt for translating `text` from `from` (code or `auto`) to `to`.
pub fn build_prompt(text: &str, from: &str, to: &str) -> String {
    let src = if from == "auto" {
        "the detected source language".to_string()
    } else {
        lang_name(from).to_string()
    };
    format!("Translate the following text from {src} to {}:\n\n{text}", lang_name(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_25_languages() {
        assert_eq!(LANGS.len(), 25);
    }

    #[test]
    fn stepping_wraps() {
        assert_eq!(step_lang("en", -1, false), "el");
        assert_eq!(step_lang("el", 1, false), "en");
        assert_eq!(step_lang("auto", 1, true), "en");
        assert_eq!(step_lang("en", -1, true), "auto");
    }

    #[test]
    fn prompt_names_languages() {
        let p = build_prompt("halo", "auto", "en");
        assert!(p.contains("detected source language") && p.contains("English") && p.ends_with("halo"));
        assert!(build_prompt("x", "id", "ja").contains("Indonesian to Japanese"));
    }
}
