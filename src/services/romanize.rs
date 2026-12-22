use crate::services::kana_stream::KanaStream;
use crate::services::kanji_table;
use crate::services::lrclib::LyricLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Japanese,
    Korean,
    Latin,
    Other,
}

fn is_hiragana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x309F)
}

fn is_katakana(c: char) -> bool {
    matches!(c as u32, 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

pub(crate) fn is_kana(c: char) -> bool {
    is_hiragana(c) || is_katakana(c)
}

pub(crate) fn is_kanji(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
}

fn is_hangul_syllable(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7A3)
}

fn is_hangul_jamo(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F)
}

fn is_hangul(c: char) -> bool {
    is_hangul_syllable(c) || is_hangul_jamo(c)
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c as u32, 0x00C0..=0x024F)
}

pub fn detect_script(text: &str) -> Script {
    let mut ja_kana = 0usize;
    let mut ja_kanji = 0usize;
    let mut ko = 0usize;
    let mut latin = 0usize;
    for c in text.chars() {
        if is_hiragana(c) || is_katakana(c) {
            ja_kana += 1;
        } else if is_kanji(c) {
            ja_kanji += 1;
        } else if is_hangul(c) {
            ko += 1;
        } else if is_latin(c) {
            latin += 1;
        }
    }
    if ko > 0 && ja_kana == 0 && ja_kanji == 0 {
        return Script::Korean;
    }
    if (ja_kana > 0 || ja_kanji > 0) && ko == 0 {
        return Script::Japanese;
    }
    if ko > 0 && (ja_kana > 0 || ja_kanji > 0) {
        if ja_kana > 0 {
            return Script::Japanese;
        }
        return if ko >= ja_kanji {
            Script::Korean
        } else {
            Script::Japanese
        };
    }
    if latin > 0 {
        Script::Latin
    } else {
        Script::Other
    }
}

const HALFWIDTH_KATAKANA: [char; 56] = [
    'ヲ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ッ', 'ー', 'ア', 'イ', 'ウ', 'エ', 'オ',
    'カ', 'キ', 'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ', 'チ', 'ツ', 'テ', 'ト', 'ナ',
    'ニ', 'ヌ', 'ネ', 'ノ', 'ハ', 'ヒ', 'フ', 'ヘ', 'ホ', 'マ', 'ミ', 'ム', 'メ', 'モ', 'ヤ', 'ユ',
    'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ', 'ワ', 'ン',
];

fn halfwidth_katakana_to_full(c: char) -> Option<char> {
    let code = c as u32;
    if (0xFF66..=0xFF9D).contains(&code) {
        HALFWIDTH_KATAKANA.get((code - 0xFF66) as usize).copied()
    } else {
        None
    }
}

fn combine_dakuten(base: char, mark: char) -> Option<char> {
    let is_dakuten = matches!(mark, '\u{3099}' | '\u{FF9E}');
    let is_handakuten = matches!(mark, '\u{309A}' | '\u{FF9F}');
    if is_dakuten {
        let out = match base {
            'か' => 'が',
            'き' => 'ぎ',
            'く' => 'ぐ',
            'け' => 'げ',
            'こ' => 'ご',
            'さ' => 'ざ',
            'し' => 'じ',
            'す' => 'ず',
            'せ' => 'ぜ',
            'そ' => 'ぞ',
            'た' => 'だ',
            'ち' => 'ぢ',
            'つ' => 'づ',
            'て' => 'で',
            'と' => 'ど',
            'は' => 'ば',
            'ひ' => 'び',
            'ふ' => 'ぶ',
            'へ' => 'べ',
            'ほ' => 'ぼ',
            'う' => 'ゔ',
            'カ' => 'ガ',
            'キ' => 'ギ',
            'ク' => 'グ',
            'ケ' => 'ゲ',
            'コ' => 'ゴ',
            'サ' => 'ザ',
            'シ' => 'ジ',
            'ス' => 'ズ',
            'セ' => 'ゼ',
            'ソ' => 'ゾ',
            'タ' => 'ダ',
            'チ' => 'ヂ',
            'ツ' => 'ヅ',
            'テ' => 'デ',
            'ト' => 'ド',
            'ハ' => 'バ',
            'ヒ' => 'ビ',
            'フ' => 'ブ',
            'ヘ' => 'ベ',
            'ホ' => 'ボ',
            'ウ' => 'ヴ',
            'ワ' => 'ヷ',
            'ヰ' => 'ヸ',
            'ヱ' => 'ヹ',
            'ヲ' => 'ヺ',
            _ => return None,
        };
        Some(out)
    } else if is_handakuten {
        let out = match base {
            'は' => 'ぱ',
            'ひ' => 'ぴ',
            'ふ' => 'ぷ',
            'へ' => 'ぺ',
            'ほ' => 'ぽ',
            'ハ' => 'パ',
            'ヒ' => 'ピ',
            'フ' => 'プ',
            'ヘ' => 'ペ',
            'ホ' => 'ポ',
            _ => return None,
        };
        Some(out)
    } else {
        None
    }
}

fn hangul_l_index(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x1100..=0x1112).contains(&code) {
        Some((code - 0x1100) as usize)
    } else {
        None
    }
}

fn hangul_v_index(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x1161..=0x1175).contains(&code) {
        Some((code - 0x1161) as usize)
    } else {
        None
    }
}

fn hangul_t_index(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x11A8..=0x11C2).contains(&code) {
        Some((code - 0x11A7) as usize)
    } else {
        None
    }
}

pub fn normalize_text(input: &str) -> String {
    let src: Vec<char> = input.chars().collect();
    let mut chars: Vec<char> = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if let Some(l) = hangul_l_index(c) {
            if let Some(&vch) = src.get(i + 1) {
                if let Some(v) = hangul_v_index(vch) {
                    let mut t = 0usize;
                    let mut consumed = 2;
                    if let Some(&tch) = src.get(i + 2) {
                        if let Some(ti) = hangul_t_index(tch) {
                            t = ti;
                            consumed = 3;
                        }
                    }
                    let cp = 0xAC00 + ((l * 21 + v) * 28 + t) as u32;
                    if let Some(sc) = char::from_u32(cp) {
                        chars.push(sc);
                        i += consumed;
                        continue;
                    }
                }
            }
        }
        if let Some(p) = match c {
            '｡' => Some('。'),
            '｢' => Some('「'),
            '｣' => Some('」'),
            '､' => Some('、'),
            '･' => Some('・'),
            _ => None,
        } {
            chars.push(p);
            i += 1;
            continue;
        }
        if let Some(full) = halfwidth_katakana_to_full(c) {
            if let Some(&next) = src.get(i + 1) {
                if let Some(combined) = combine_dakuten(full, next) {
                    chars.push(combined);
                    i += 2;
                    continue;
                }
            }
            chars.push(full);
            i += 1;
            continue;
        }
        if matches!(c, '\u{3099}' | '\u{309A}' | '\u{FF9E}' | '\u{FF9F}') {
            if let Some(&prev) = chars.last() {
                if let Some(combined) = combine_dakuten(prev, c) {
                    chars.pop();
                    chars.push(combined);
                    i += 1;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if (0xFF01..=0xFF5E).contains(&(c as u32)) {
            if let Some(ascii) = char::from_u32(c as u32 - 0xFEE0) {
                chars.push(ascii);
                i += 1;
                continue;
            }
        }
        if c == '\u{3000}' {
            chars.push(' ');
            i += 1;
            continue;
        }
        chars.push(c);
        i += 1;
    }
    let s: String = chars.into_iter().collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_key(text: &str) -> String {
    normalize_text(text).to_lowercase()
}

fn kana_char_to_hiragana(c: char) -> char {
    let code = c as u32;
    if (0x30A1..=0x30F6).contains(&code) {
        char::from_u32(code - 0x60).unwrap_or(c)
    } else {
        c
    }
}

fn kana_single_romaji(c: char) -> Option<&'static str> {
    let out = match c {
        'あ' | 'ぁ' => "a",
        'い' | 'ぃ' => "i",
        'う' | 'ぅ' => "u",
        'え' | 'ぇ' => "e",
        'お' | 'ぉ' => "o",
        'か' | 'ゕ' => "ka",
        'き' => "ki",
        'く' => "ku",
        'け' | 'ゖ' => "ke",
        'こ' => "ko",
        'が' => "ga",
        'ぎ' => "gi",
        'ぐ' => "gu",
        'げ' => "ge",
        'ご' => "go",
        'さ' => "sa",
        'し' => "shi",
        'す' => "su",
        'せ' => "se",
        'そ' => "so",
        'ざ' => "za",
        'じ' => "ji",
        'ず' => "zu",
        'ぜ' => "ze",
        'ぞ' => "zo",
        'た' => "ta",
        'ち' => "chi",
        'つ' => "tsu",
        'て' => "te",
        'と' => "to",
        'だ' => "da",
        'ぢ' => "ji",
        'づ' => "zu",
        'で' => "de",
        'ど' => "do",
        'な' => "na",
        'に' => "ni",
        'ぬ' => "nu",
        'ね' => "ne",
        'の' => "no",
        'は' => "ha",
        'ひ' => "hi",
        'ふ' => "fu",
        'へ' => "he",
        'ほ' => "ho",
        'ば' => "ba",
        'び' => "bi",
        'ぶ' => "bu",
        'べ' => "be",
        'ぼ' => "bo",
        'ぱ' => "pa",
        'ぴ' => "pi",
        'ぷ' => "pu",
        'ぺ' => "pe",
        'ぽ' => "po",
        'ま' => "ma",
        'み' => "mi",
        'む' => "mu",
        'め' => "me",
        'も' => "mo",
        'や' | 'ゃ' => "ya",
        'ゆ' | 'ゅ' => "yu",
        'よ' | 'ょ' => "yo",
        'ら' => "ra",
        'り' => "ri",
        'る' => "ru",
        'れ' => "re",
        'ろ' => "ro",
        'わ' | 'ゎ' => "wa",
        'ゐ' => "wi",
        'ゑ' => "we",
        'を' => "o",
        'ゔ' => "vu",
        _ => return None,
    };
    Some(out)
}

fn kana_digraph_romaji(a: char, b: char) -> Option<&'static str> {
    let out = match (a, b) {
        ('き', 'ゃ') => "kya",
        ('き', 'ゅ') => "kyu",
        ('き', 'ょ') => "kyo",
        ('し', 'ゃ') => "sha",
        ('し', 'ゅ') => "shu",
        ('し', 'ょ') => "sho",
        ('ち', 'ゃ') => "cha",
        ('ち', 'ゅ') => "chu",
        ('ち', 'ょ') => "cho",
        ('に', 'ゃ') => "nya",
        ('に', 'ゅ') => "nyu",
        ('に', 'ょ') => "nyo",
        ('ひ', 'ゃ') => "hya",
        ('ひ', 'ゅ') => "hyu",
        ('ひ', 'ょ') => "hyo",
        ('み', 'ゃ') => "mya",
        ('み', 'ゅ') => "myu",
        ('み', 'ょ') => "myo",
        ('り', 'ゃ') => "rya",
        ('り', 'ゅ') => "ryu",
        ('り', 'ょ') => "ryo",
        ('ぎ', 'ゃ') => "gya",
        ('ぎ', 'ゅ') => "gyu",
        ('ぎ', 'ょ') => "gyo",
        ('じ', 'ゃ') => "ja",
        ('じ', 'ゅ') => "ju",
        ('じ', 'ょ') => "jo",
        ('び', 'ゃ') => "bya",
        ('び', 'ゅ') => "byu",
        ('び', 'ょ') => "byo",
        ('ぴ', 'ゃ') => "pya",
        ('ぴ', 'ゅ') => "pyu",
        ('ぴ', 'ょ') => "pyo",
        ('ぢ', 'ゃ') => "ja",
        ('ぢ', 'ゅ') => "ju",
        ('ぢ', 'ょ') => "jo",
        ('ふ', 'ぁ') => "fa",
        ('ふ', 'ぃ') => "fi",
        ('ふ', 'ぇ') => "fe",
        ('ふ', 'ぉ') => "fo",
        ('て', 'ぃ') => "ti",
        ('で', 'ぃ') => "di",
        ('う', 'ぃ') => "wi",
        ('う', 'ぇ') => "we",
        ('う', 'ぉ') => "wo",
        ('ゔ', 'ぁ') => "va",
        ('ゔ', 'ぃ') => "vi",
        ('ゔ', 'ぇ') => "ve",
        ('ゔ', 'ぉ') => "vo",
        ('し', 'ぇ') => "she",
        ('じ', 'ぇ') => "je",
        ('ち', 'ぇ') => "che",
        ('つ', 'ぁ') => "tsa",
        ('つ', 'ぃ') => "tsi",
        ('つ', 'ぇ') => "tse",
        ('つ', 'ぉ') => "tso",
        ('と', 'ぅ') => "tu",
        ('ど', 'ぅ') => "du",
        ('い', 'ぇ') => "ye",
        ('く', 'ぁ') => "kwa",
        ('く', 'ぃ') => "kwi",
        ('く', 'ぇ') => "kwe",
        ('く', 'ぉ') => "kwo",
        ('ぐ', 'ぁ') => "gwa",
        _ => return None,
    };
    Some(out)
}

pub(crate) fn kana_unit(chars: &[char], idx: usize) -> Option<(String, usize)> {
    let c = kana_char_to_hiragana(*chars.get(idx)?);
    if let Some(&next_raw) = chars.get(idx + 1) {
        let next = kana_char_to_hiragana(next_raw);
        if let Some(digraph) = kana_digraph_romaji(c, next) {
            return Some((digraph.to_string(), 2));
        }
    }
    kana_single_romaji(c).map(|r| (r.to_string(), 1))
}

pub(crate) fn is_vowel_or_y_kana(c: char) -> bool {
    let c = kana_char_to_hiragana(c);
    matches!(
        c,
        'あ' | 'い'
            | 'う'
            | 'え'
            | 'お'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'や'
            | 'ゆ'
            | 'よ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
    )
}

fn last_vowel(s: &str) -> Option<char> {
    s.chars()
        .rev()
        .find(|c| matches!(c, 'a' | 'i' | 'u' | 'e' | 'o'))
}

pub(crate) fn geminate(romaji: &str) -> String {
    if romaji.is_empty() {
        return String::new();
    }
    if let Some(rest) = romaji.strip_prefix("ch") {
        return format!("tch{rest}");
    }
    let mut chars = romaji.chars();
    let first = chars.next().unwrap();
    let rest = chars.as_str();
    if matches!(first, 'a' | 'i' | 'u' | 'e' | 'o') {
        return romaji.to_string();
    }
    let doubled = if first == 'h' { 'p' } else { first };
    format!("{doubled}{doubled}{rest}")
}

pub fn kana_to_romaji(input: &str) -> String {
    let norm = normalize_text(input);
    let chars: Vec<char> = norm.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == 'っ' || c == 'ッ' {
            if let Some((romaji, consumed)) = kana_unit(&chars, i + 1) {
                out.push_str(&geminate(&romaji));
                i += 1 + consumed;
                continue;
            }
            i += 1;
            continue;
        }
        if c == 'ー' {
            if let Some(v) = last_vowel(&out) {
                out.push(v);
            }
            i += 1;
            continue;
        }
        if c == 'ん' || c == 'ン' {
            out.push('n');
            if let Some(&next) = chars.get(i + 1) {
                if is_vowel_or_y_kana(next) {
                    out.push('\'');
                }
            }
            i += 1;
            continue;
        }
        if let Some((romaji, consumed)) = kana_unit(&chars, i) {
            out.push_str(&romaji);
            i += consumed;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

const INITIALS: [&str; 19] = [
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p",
    "h",
];

const MEDIALS: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we",
    "wi", "yu", "eu", "ui", "i",
];

const FINALS: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p",
    "t", "t", "ng", "t", "t", "k", "t", "p", "t",
];

fn decompose_hangul(c: char) -> Option<(usize, usize, usize)> {
    let code = c as u32;
    if (0xAC00..=0xD7A3).contains(&code) {
        let idx = (code - 0xAC00) as usize;
        let l = idx / 588;
        let v = (idx % 588) / 28;
        let t = idx % 28;
        Some((l, v, t))
    } else {
        None
    }
}

fn is_k_final(t: usize) -> bool {
    matches!(t, 1 | 2 | 3 | 9 | 24)
}

fn is_t_final(t: usize) -> bool {
    matches!(t, 7 | 19 | 20 | 22 | 23 | 25)
}

fn is_p_final(t: usize) -> bool {
    matches!(t, 14 | 17 | 18 | 26)
}

fn final_at_end(t: usize) -> &'static str {
    match t {
        1 | 2 | 3 | 9 | 24 => "k",
        4 | 5 | 6 => "n",
        7 | 19 | 20 | 22 | 23 | 25 | 27 => "t",
        8 | 11 | 12 | 13 | 15 => "l",
        10 | 16 => "m",
        14 | 17 | 18 | 26 => "p",
        21 => "ng",
        _ => "",
    }
}

fn resolve_final(
    t: usize,
    next: Option<(usize, usize, usize)>,
) -> (&'static str, Option<&'static str>) {
    if t == 0 {
        return ("", None);
    }
    let Some((next_l, next_v, _)) = next else {
        return (final_at_end(t), None);
    };

    if (next_l == 11 || next_l == 18) && next_v == 20 {
        if t == 7 {
            return ("", Some("j"));
        }
        if t == 25 {
            return ("", Some("ch"));
        }
    }

    if next_l == 18 {
        if is_k_final(t) {
            return ("", Some("k"));
        }
        if is_t_final(t) {
            return ("", Some("t"));
        }
        if is_p_final(t) {
            return ("", Some("p"));
        }
        return match t {
            4 | 5 | 6 => ("n", None),
            8 | 15 => ("l", None),
            10 | 16 => ("m", None),
            21 => ("ng", None),
            _ => ("", None),
        };
    }

    if next_l == 2 || next_l == 6 {
        if is_k_final(t) {
            return ("ng", None);
        }
        if is_t_final(t) {
            return ("n", None);
        }
        if is_p_final(t) {
            return ("m", None);
        }
        return match t {
            4 | 5 | 6 => ("n", None),
            8 => {
                if next_l == 2 {
                    ("l", Some("l"))
                } else {
                    ("l", None)
                }
            }
            15 => {
                if next_l == 2 {
                    ("l", Some("l"))
                } else {
                    ("l", None)
                }
            }
            10 | 16 => ("m", None),
            21 => ("ng", None),
            27 => {
                if next_l == 2 {
                    ("n", None)
                } else {
                    ("m", None)
                }
            }
            _ => (final_at_end(t), None),
        };
    }

    if next_l == 5 {
        if t == 4 || t == 6 || t == 15 {
            return ("l", Some("l"));
        }
        if t == 8 {
            return ("l", Some("l"));
        }
        if is_k_final(t) {
            return ("ng", Some("n"));
        }
        if is_p_final(t) {
            return ("m", Some("n"));
        }
        if is_t_final(t) || t == 5 {
            return ("n", Some("n"));
        }
        if t == 10 || t == 16 {
            return ("m", Some("n"));
        }
        if t == 21 {
            return ("ng", Some("n"));
        }
        return (final_at_end(t), None);
    }

    if next_l == 11 {
        if t == 3 {
            return ("k", Some("s"));
        }
        if t == 5 {
            return ("n", Some("j"));
        }
        if t == 6 {
            return ("", Some("n"));
        }
        if t == 9 {
            return ("l", Some("g"));
        }
        if t == 10 {
            return ("l", Some("m"));
        }
        if t == 11 {
            return ("l", Some("b"));
        }
        if t == 12 {
            return ("l", Some("s"));
        }
        if t == 13 {
            return ("l", Some("t"));
        }
        if t == 14 {
            return ("l", Some("p"));
        }
        if t == 15 {
            return ("", Some("r"));
        }
        if t == 18 {
            return ("p", Some("s"));
        }
        return match t {
            1 => ("", Some("g")),
            2 => ("", Some("kk")),
            4 => ("", Some("n")),
            7 => ("", Some("d")),
            8 => ("", Some("r")),
            16 => ("", Some("m")),
            17 => ("", Some("b")),
            19 => ("", Some("s")),
            20 => ("", Some("ss")),
            21 => ("ng", None),
            22 => ("", Some("j")),
            23 => ("", Some("ch")),
            24 => ("", Some("k")),
            25 => ("", Some("t")),
            26 => ("", Some("p")),
            27 => ("", None),
            _ => (final_at_end(t), None),
        };
    }

    (final_at_end(t), None)
}

fn jamo_romaji(c: char) -> Option<&'static str> {
    let code = c as u32;
    if (0x1100..=0x1112).contains(&code) {
        let idx = (code - 0x1100) as usize;
        return Some(if idx == 11 { "ng" } else { INITIALS[idx] });
    }
    if (0x1161..=0x1175).contains(&code) {
        return Some(MEDIALS[(code - 0x1161) as usize]);
    }
    if (0x11A8..=0x11C2).contains(&code) {
        return Some(FINALS[(code - 0x11A7) as usize]);
    }
    let out = match c {
        'ㄱ' => "g",
        'ㄲ' => "kk",
        'ㄳ' => "gs",
        'ㄴ' => "n",
        'ㄵ' => "nj",
        'ㄶ' => "nh",
        'ㄷ' => "d",
        'ㄹ' => "r",
        'ㄺ' => "lg",
        'ㄻ' => "lm",
        'ㄼ' => "lb",
        'ㄽ' => "ls",
        'ㄾ' => "lt",
        'ㄿ' => "lp",
        'ㅀ' => "lh",
        'ㅁ' => "m",
        'ㅂ' => "b",
        'ㅄ' => "bs",
        'ㅅ' => "s",
        'ㅆ' => "ss",
        'ㅇ' => "ng",
        'ㅈ' => "j",
        'ㅉ' => "jj",
        'ㅊ' => "ch",
        'ㅋ' => "k",
        'ㅌ' => "t",
        'ㅍ' => "p",
        'ㅎ' => "h",
        'ㅏ' => "a",
        'ㅐ' => "ae",
        'ㅑ' => "ya",
        'ㅒ' => "yae",
        'ㅓ' => "eo",
        'ㅔ' => "e",
        'ㅕ' => "yeo",
        'ㅖ' => "ye",
        'ㅗ' => "o",
        'ㅘ' => "wa",
        'ㅙ' => "wae",
        'ㅚ' => "oe",
        'ㅛ' => "yo",
        'ㅜ' => "u",
        'ㅝ' => "wo",
        'ㅞ' => "we",
        'ㅟ' => "wi",
        'ㅠ' => "yu",
        'ㅡ' => "eu",
        'ㅢ' => "ui",
        'ㅣ' => "i",
        _ => return None,
    };
    Some(out)
}

enum HangulToken {
    Syllable(usize, usize, usize),
    Other(char),
}

pub fn hangul_to_romanization(input: &str) -> String {
    let norm = normalize_text(input);
    let tokens: Vec<HangulToken> = norm
        .chars()
        .map(|c| match decompose_hangul(c) {
            Some((l, v, t)) => HangulToken::Syllable(l, v, t),
            None => HangulToken::Other(c),
        })
        .collect();
    let mut out = String::new();
    let mut pending_init: Option<&'static str> = None;
    for i in 0..tokens.len() {
        match tokens[i] {
            HangulToken::Syllable(l, v, t) => {
                let next = match tokens.get(i + 1) {
                    Some(HangulToken::Syllable(nl, nv, nt)) => Some((*nl, *nv, *nt)),
                    _ => None,
                };
                let init_str = pending_init.take().unwrap_or(INITIALS[l]);
                let (fin_str, next_init) = resolve_final(t, next);
                out.push_str(init_str);
                out.push_str(MEDIALS[v]);
                out.push_str(fin_str);
                pending_init = next_init;
            }
            HangulToken::Other(c) => {
                pending_init = None;
                if let Some(r) = jamo_romaji(c) {
                    out.push_str(r);
                } else {
                    out.push(c);
                }
            }
        }
    }
    out
}

const KANA_UNKNOWN_COST: u32 = 4000;
const KANJI_UNKNOWN_COST: u32 = 20000;

pub fn romanize_japanese(text: &str) -> String {
    let norm = normalize_text(text);
    if !norm.chars().any(is_kanji) {
        return kana_to_romaji(text);
    }
    let Some(table) = kanji_table::table() else {
        return kana_to_romaji(text);
    };
    romanize_with_table(&norm, table)
}

fn romanize_with_table(norm: &str, table: &kanji_table::Table) -> String {
    let chars: Vec<char> = norm.chars().collect();
    let n = chars.len();
    let mut best = vec![u32::MAX; n + 1];
    let mut choice: Vec<(usize, Option<&str>)> = vec![(1, None); n];
    best[n] = 0;
    for i in (0..n).rev() {
        let prev_is_kana = i > 0 && is_kana(chars[i - 1]);
        let unk = if is_kana(chars[i]) {
            KANA_UNKNOWN_COST
        } else if is_kanji(chars[i]) {
            KANJI_UNKNOWN_COST
        } else {
            0
        };
        let mut best_cost = unk.saturating_add(best[i + 1]);
        let mut best_choice: (usize, Option<&str>) = (1, None);
        for (len, reading, cost) in table.matches(&chars[i..], prev_is_kana) {
            let Some(next) = best.get(i + len) else {
                continue;
            };
            let candidate = u32::from(cost).saturating_add(*next);
            if candidate < best_cost {
                best_cost = candidate;
                best_choice = (len, Some(reading));
            }
        }
        best[i] = best_cost;
        choice[i] = best_choice;
    }
    let mut stream = KanaStream::new();
    let mut i = 0usize;
    while i < n {
        match choice[i].1 {
            Some(reading) => {
                stream.feed(reading);
                i += choice[i].0;
            }
            None => {
                let start = i;
                i += 1;
                while i < n && choice[i].1.is_none() {
                    i += 1;
                }
                let run: String = chars[start..i].iter().collect();
                stream.feed(&run);
            }
        }
    }
    stream.finish()
}

pub fn romanize_line(text: &str, ja_on: bool, ko_on: bool) -> Option<String> {
    let original = text.trim();
    if original.is_empty() {
        return None;
    }
    let script = detect_script(original);
    let normalized = normalize_text(original);
    let romaji = match script {
        Script::Japanese if ja_on => romanize_japanese(&normalized),
        Script::Korean if ko_on => hangul_to_romanization(&normalized),
        _ => return None,
    };
    let romaji = romaji.trim().to_string();
    if romaji.is_empty() || romaji == original || romaji == normalized {
        None
    } else {
        Some(romaji)
    }
}

pub fn romanize_lines(lines: &[LyricLine], ja_on: bool, ko_on: bool) -> Vec<Option<String>> {
    lines
        .iter()
        .map(|l| romanize_line(&l.text, ja_on, ko_on))
        .collect()
}

pub fn display_pair<'a>(
    original: &'a str,
    romaji: Option<&'a str>,
    mode: &str,
    order: &str,
    ja_on: bool,
    ko_on: bool,
) -> (&'a str, Option<&'a str>) {
    let Some(romaji) = romaji.filter(|r| !r.trim().is_empty() && *r != original) else {
        return (original, None);
    };
    let enabled = match detect_script(original) {
        Script::Japanese => ja_on,
        Script::Korean => ko_on,
        Script::Latin | Script::Other => false,
    };
    if !enabled {
        return (original, None);
    }
    match mode {
        "original" => (original, None),
        "romaji" => (romaji, None),
        _ => {
            if order == "romajiTop" {
                (romaji, Some(original))
            } else {
                (original, Some(romaji))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ll(t: u64, s: &str) -> LyricLine {
        LyricLine {
            time_ms: t,
            text: s.to_string(),
        }
    }

    #[test]
    fn detects_japanese_korean_latin_and_other() {
        assert_eq!(detect_script("夜に駆ける"), Script::Japanese);
        assert_eq!(detect_script("カタカナ"), Script::Japanese);
        assert_eq!(detect_script("日本語"), Script::Japanese);
        assert_eq!(detect_script("안녕하세요"), Script::Korean);
        assert_eq!(detect_script("ㅋㅋㅋ"), Script::Korean);
        assert_eq!(detect_script("Hello world"), Script::Latin);
        assert_eq!(detect_script("12345 !!!"), Script::Other);
        assert_eq!(detect_script("Hello こんにちは"), Script::Japanese);
        assert_eq!(detect_script("Hello 안녕"), Script::Korean);
    }

    #[test]
    fn normalizes_hangul_jamo_halfwidth_katakana_fullwidth_ascii_and_spaces() {
        assert_eq!(normalize_text("한글"), "한글");
        assert_eq!(normalize_text("안녕"), "안녕");
        assert_eq!(normalize_text("ｶﾀｶﾅ"), "カタカナ");
        assert_eq!(normalize_text("ｶﾞｷﾞｸﾞｹﾞｺﾞ"), "ガギグゲゴ");
        assert_eq!(normalize_text("ﾊﾟﾋﾟﾌﾟﾍﾟﾎﾟ"), "パピプペポ");
        assert_eq!(
            normalize_text("Ｓｏｎｇ　（Ｏｆｆｉｃｉａｌ　Ａｕｄｉｏ）"),
            "Song (Official Audio)"
        );
        assert_eq!(normalize_text("  a   b\tc\n d  "), "a b c d");
        assert_eq!(normalize_text("｡｢｣､･"), "。「」、・");
        assert_eq!(normalize_key("  Ｈｅｌｌｏ   WORLD "), "hello world");
    }

    #[test]
    fn romanizes_hiragana_and_katakana_hepburn() {
        assert_eq!(kana_to_romaji("さくら"), "sakura");
        assert_eq!(kana_to_romaji("こんにちは"), "konnichiha");
        assert_eq!(kana_to_romaji("しんぶん"), "shinbun");
        assert_eq!(kana_to_romaji("がっこう"), "gakkou");
        assert_eq!(kana_to_romaji("きょう"), "kyou");
        assert_eq!(kana_to_romaji("ちょっと"), "chotto");
        assert_eq!(kana_to_romaji("まっちゃ"), "matcha");
        assert_eq!(kana_to_romaji("コーヒー"), "koohii");
        assert_eq!(kana_to_romaji("ラーメン"), "raamen");
        assert_eq!(kana_to_romaji("しんよう"), "shin'you");
        assert_eq!(kana_to_romaji("カタカナ"), "katakana");
        assert_eq!(kana_to_romaji("ｶﾀｶﾅ"), "katakana");
        assert_eq!(kana_to_romaji("日本語"), "日本語");
        assert_eq!(kana_to_romaji("Hello こんにちは"), "Hello konnichiha");
    }

    #[test]
    fn romanizes_hangul_revised_romanization_with_context_rules() {
        assert_eq!(hangul_to_romanization("안녕하세요"), "annyeonghaseyo");
        assert_eq!(hangul_to_romanization("한국어"), "hangugeo");
        assert_eq!(hangul_to_romanization("감사합니다"), "gamsahamnida");
        assert_eq!(hangul_to_romanization("좋아요"), "joayo");
        assert_eq!(hangul_to_romanization("같이"), "gachi");
        assert_eq!(hangul_to_romanization("굳이"), "guji");
        assert_eq!(hangul_to_romanization("신라"), "silla");
        assert_eq!(hangul_to_romanization("설날"), "seollal");
        assert_eq!(hangul_to_romanization("국물"), "gungmul");
        assert_eq!(hangul_to_romanization("합니다"), "hamnida");
        assert_eq!(hangul_to_romanization("떡볶이"), "tteokbokki");
        assert_eq!(hangul_to_romanization("대한민국"), "daehanminguk");
        assert_eq!(hangul_to_romanization("서울"), "seoul");
        assert_eq!(hangul_to_romanization("사랑해"), "saranghae");
        assert_eq!(hangul_to_romanization("행복"), "haengbok");
        assert_eq!(hangul_to_romanization("Hello 안녕"), "Hello annyeong");
        assert_eq!(hangul_to_romanization("Hello, world!"), "Hello, world!");
    }

    #[test]
    fn romanize_line_handles_toggles_latin_and_timestamps() {
        assert_eq!(
            romanize_line("夜に駆ける", true, true).as_deref(),
            Some("yorunikakeru")
        );
        assert_eq!(romanize_line("夜に駆ける", false, true), None);
        assert_eq!(
            romanize_line("안녕하세요", true, true).as_deref(),
            Some("annyeonghaseyo")
        );
        assert_eq!(romanize_line("안녕하세요", true, false), None);
        assert_eq!(romanize_line("Hello world", true, true), None);
        assert_eq!(
            romanize_line("日本語", true, true).as_deref(),
            Some("nihongo")
        );
        assert_eq!(romanize_line("", true, true), None);

        let lines = vec![
            ll(1000, "夜に駆ける"),
            ll(2000, "Hello"),
            ll(3000, "안녕하세요"),
        ];
        let romaji = romanize_lines(&lines, true, true);
        assert_eq!(romaji.len(), lines.len());
        assert_eq!(romaji[0].as_deref(), Some("yorunikakeru"));
        assert_eq!(romaji[1], None);
        assert_eq!(romaji[2].as_deref(), Some("annyeonghaseyo"));
        assert_eq!(lines[0].time_ms, 1000);
        assert_eq!(lines[1].time_ms, 2000);
        assert_eq!(lines[2].time_ms, 3000);
    }

    #[test]
    fn display_pair_respects_mode_order_and_language_toggles() {
        assert_eq!(
            display_pair(
                "夜に駆ける",
                Some("yorunikakeru"),
                "both",
                "originalTop",
                true,
                true
            ),
            ("夜に駆ける", Some("yorunikakeru"))
        );
        assert_eq!(
            display_pair(
                "夜に駆ける",
                Some("yorunikakeru"),
                "both",
                "romajiTop",
                true,
                true
            ),
            ("yorunikakeru", Some("夜に駆ける"))
        );
        assert_eq!(
            display_pair(
                "夜に駆ける",
                Some("yorunikakeru"),
                "romaji",
                "originalTop",
                true,
                true
            ),
            ("yorunikakeru", None)
        );
        assert_eq!(
            display_pair(
                "夜に駆ける",
                Some("yorunikakeru"),
                "original",
                "originalTop",
                true,
                true
            ),
            ("夜に駆ける", None)
        );
        assert_eq!(
            display_pair(
                "夜に駆ける",
                Some("yorunikakeru"),
                "both",
                "originalTop",
                false,
                true
            ),
            ("夜に駆ける", None)
        );
        assert_eq!(
            display_pair(
                "안녕하세요",
                Some("annyeonghaseyo"),
                "both",
                "originalTop",
                true,
                false
            ),
            ("안녕하세요", None)
        );
        assert_eq!(
            display_pair("Hello", None, "both", "originalTop", true, true),
            ("Hello", None)
        );
        assert_eq!(
            display_pair("Hello", Some("Hello"), "romaji", "originalTop", true, true),
            ("Hello", None)
        );
    }

    const CURATED_KANJI_LINES: &[(&str, &str)] = &[
        ("沈むように溶けてゆくように", "shizumuyounitoketeyukuyouni"),
        ("残酷な天使のテーゼ", "zankokunatenshinoteeze"),
        ("夜に駆ける", "yorunikakeru"),
        ("君とのラブストーリー", "kimitonorabusutoorii"),
        ("二人だけの空が広がる夜に", "futaridakenosoragahirogaruyoruni"),
        ("僕らはきっと泣くんだ", "bokurawakittonakunda"),
        ("世界で一番輝く星になる", "sekaideichibankagayakuhoshininaru"),
        ("君の名前を呼んだ", "kiminonamaeoyonda"),
        ("涙がこぼれ落ちていく", "namidagakoboreochiteiku"),
        ("誰にも言えない秘密がある", "darenimoienaihimitsugaaru"),
        ("幸せになりたいと願う", "shiawaseninaritaitonegau"),
        ("東京の街を歩いて", "toukyounomachioaruite"),
        ("心の奥底で叫んでる", "kokoronookusokodesakenderu"),
        ("明日もきっと晴れるはず", "ashitamokittohareruhazu"),
        ("光と影の中で揺れてる", "hikaritokagenonakadeyureteru"),
        ("恋しくて眠れない夜", "koishikutenemurenaiyoru"),
        ("一人で生きていくと決めた", "hitorideikiteikutokimeta"),
        ("夢を見るのは自由だ", "yumeomirunowajiyuuda"),
        ("君の笑顔が忘れられない", "kiminoegaogawasurerarenai"),
        ("今日は君に会える", "kyouwakiminiaeru"),
        ("永遠の誓いを立てた", "eiennochikaiotateta"),
        ("静かな夜に耳を澄ます", "shizukanayorunimimiosumasu"),
        ("時間が止まればいいのに", "jikangatomarebaiinoni"),
        ("新しい朝が来る", "atarashiiasagakuru"),
        ("風が吹くたびに君を思い出す", "kazegafukutabinikimioomoidasu"),
        ("星空の下で誓った約束", "hoshizoranoshitadechikattayakusoku"),
        ("もう一度君に会いたい", "mouichidokiminiaitai"),
        ("さよならだけが人生だ", "sayonaradakegajinseida"),
        ("こんにちは、今日もいい天気だね", "konnichiwa、kyoumoiitenkidane"),
        ("君は一人じゃない", "kimiwahitorijanai"),
        ("ラブストーリーは突然に", "rabusutooriiwatotsuzenni"),
        ("君の知らない物語", "kiminoshiranaimonogatari"),
        ("いつも何度でも", "itsumonandodemo"),
        ("残酷な天使のように少年よ神話になれ", "zankokunatenshinoyounishounenyoshinwaninare"),
        ("騒がしい日々に笑えない君に", "sawagashiihibiniwaraenaikimini"),
        ("明ける夜に飲み干した昨日の姿", "akeruyoruninomihoshitakinounosugata"),
        ("僕らは今日も変わらない", "bokurawakyoumokawaranai"),
        ("「好き」って言って", "「suki」tteitte"),
    ];

    const TRICKY_KANJI_LINES: &[(&str, &str)] = &[
        ("お父さんとお母さんに会いたい", "otousantookaasanniaitai"),
        ("お姫様みたいに綺麗だ", "ohimesamamitainikireida"),
        ("けが人が運ばれていく", "keganingahakobareteiku"),
        ("何度でも君を呼ぶよ", "nandodemokimioyobuyo"),
        ("何でもないよ", "nandemonaiyo"),
        ("何も言えない", "nanimoienai"),
        ("何で泣いてるの", "nandenaiteruno"),
        ("何故君は泣いてるの", "nazekimiwanaiteruno"),
        ("お腹が空いた", "onakagaaita"),
        ("お兄ちゃんとお姉ちゃん", "oniichantooneechan"),
        ("ご飯を食べよう", "gohanotabeyou"),
        ("か弱い少女", "kayowaishoujo"),
        ("さ迷い続ける", "samayoitsuzukeru"),
    ];

    const REAL_LYRIC_LINES: &[(&str, &str)] = &[
        ("いつもどおりのある日の事", "itsumodoorinoaruhinokoto"),
        ("君は突然立ち上がり言った", "kimiwatotsuzentachiagariitta"),
        ("「今夜星を見に行こう」", "「kon'yahoshiominiikou」"),
        ("なんてみんなして言って笑った", "nanteminnashiteittewaratta"),
        ("バカみたいにはしゃいで歩いた", "bakamitainihashaidearuita"),
        ("抱え込んだ孤独や不安に", "kakaekondakodokuyafuanni"),
        ("真っ暗な世界から見上げた", "makkuranasekaikaramiageta"),
        ("夜空は星が降るようで", "yozorawahoshigafuruyoude"),
        ("本当はずっと君の事を", "hontouwazuttokiminokotoo"),
        ("届きはしない", "todokiwashinai"),
        ("運命を照らして", "unmeioterashite"),
        ("言わなかった", "iwanakatta"),
        ("微笑んでるあなた", "hohoenderuanata"),
        ("女神なんてなれないまま 私は生きる", "megaminantenarenaimama watashiwaikiru"),
        ("空睨んでも (Staring into the sky)", "soranirandemo (Staring into the sky)"),
        ("寂しい目をしてたんだ", "sabishiimeoshitetanda"),
        ("どうしたい? 言ってごらん", "doushitai? ittegoran"),
        ("もう嫌だって疲れたんだって", "mouiyadattetsukaretandatte"),
        ("君の知らない 私だけの秘密", "kiminoshiranai watashidakenohimitsu"),
    ];

    #[test]
    fn romanizes_curated_kanji_lines_with_exact_readings() {
        assert_eq!(CURATED_KANJI_LINES.len(), 38);
        for &(input, expected) in CURATED_KANJI_LINES {
            assert_eq!(romanize_japanese(input), expected, "input: {input}");
        }
    }

    #[test]
    fn romanizes_tricky_particles_and_counters_with_exact_readings() {
        assert_eq!(TRICKY_KANJI_LINES.len(), 13);
        for &(input, expected) in TRICKY_KANJI_LINES {
            assert_eq!(romanize_japanese(input), expected, "input: {input}");
        }
    }

    #[test]
    fn romanizes_key_real_lyric_lines_from_lyrics_corpus() {
        for &(input, expected) in REAL_LYRIC_LINES {
            assert_eq!(romanize_japanese(input), expected, "input: {input}");
        }
    }

    #[test]
    fn romanize_japanese_keeps_kana_only_lines_on_existing_converter() {
        assert_eq!(romanize_japanese("さくら"), "sakura");
        assert_eq!(romanize_japanese("こんにちは"), "konnichiha");
        assert_eq!(romanize_japanese("コーヒー"), "koohii");
        assert_eq!(romanize_japanese("Hello こんにちは"), "Hello konnichiha");
    }

}
