use crate::services::romanize::{geminate, is_vowel_or_y_kana, kana_unit};

pub(crate) struct KanaStream {
    out: String,
    pending_tsu: bool,
}

impl KanaStream {
    pub(crate) fn new() -> Self {
        Self {
            out: String::new(),
            pending_tsu: false,
        }
    }

    pub(crate) fn feed(&mut self, kana: &str) {
        let chars: Vec<char> = kana.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if c == 'っ' || c == 'ッ' {
                self.pending_tsu = true;
                i += 1;
                continue;
            }
            if c == 'ー' {
                self.pending_tsu = false;
                if let Some(v) = self
                    .out
                    .chars()
                    .rev()
                    .find(|c| matches!(c, 'a' | 'i' | 'u' | 'e' | 'o'))
                {
                    self.out.push(v);
                }
                i += 1;
                continue;
            }
            if c == 'ん' || c == 'ン' {
                self.pending_tsu = false;
                self.out.push('n');
                if let Some(&next) = chars.get(i + 1) {
                    if is_vowel_or_y_kana(next) {
                        self.out.push('\'');
                    }
                }
                i += 1;
                continue;
            }
            if let Some((romaji, consumed)) = kana_unit(&chars, i) {
                let s = if self.pending_tsu {
                    self.pending_tsu = false;
                    geminate(&romaji)
                } else {
                    romaji
                };
                self.out.push_str(&s);
                i += consumed;
                continue;
            }
            self.pending_tsu = false;
            self.out.push(c);
            i += 1;
        }
    }

    pub(crate) fn finish(self) -> String {
        self.out
    }
}
