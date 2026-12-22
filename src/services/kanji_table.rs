use std::cmp::Ordering;
use std::io::{Cursor, Read};
use std::sync::OnceLock;

use crate::services::romanize::{is_kana, is_kanji};

const DEFAULT_COST: u16 = 9000;
const TABLE_ZIP: &[u8] = include_bytes!("kanji_table.zip");

pub(crate) struct Table {
    blob: String,
    offsets: Vec<u32>,
    first: Vec<(char, u32, u32)>,
    max_chars: usize,
}

static TABLE: OnceLock<Option<Table>> = OnceLock::new();

pub(crate) fn table() -> Option<&'static Table> {
    TABLE.get_or_init(load).as_ref()
}

fn load() -> Option<Table> {
    let mut archive = zip::ZipArchive::new(Cursor::new(TABLE_ZIP)).ok()?;
    let mut file = archive.by_index(0).ok()?;
    let mut blob = String::new();
    file.read_to_string(&mut blob).ok()?;
    Table::parse(blob)
}

impl Table {
    fn parse(blob: String) -> Option<Self> {
        let mut offsets = Vec::with_capacity(140_000);
        let mut first: Vec<(char, u32, u32)> = Vec::new();
        let mut max_chars = 0usize;
        let bytes = blob.as_bytes();
        let mut start = 0usize;
        let mut idx = 0u32;
        while start < bytes.len() {
            let end = bytes[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |p| start + p);
            let offset = u32::try_from(start).ok()?;
            offsets.push(offset);
            let line = &blob[start..end];
            if let Some((surf, _)) = line.split_once('\t') {
                if let Some(ch) = surf.chars().next() {
                    let clen = surf.chars().count();
                    if clen > max_chars {
                        max_chars = clen;
                    }
                    match first.last_mut() {
                        Some(last) if last.0 == ch => last.2 = idx + 1,
                        _ => first.push((ch, idx, idx + 1)),
                    }
                }
            }
            idx += 1;
            start = end + 1;
        }
        if offsets.is_empty() || first.is_empty() {
            return None;
        }
        Some(Self {
            blob,
            offsets,
            first,
            max_chars,
        })
    }

    fn line(&self, idx: usize) -> (&str, &str, u16) {
        let Some(&start) = self.offsets.get(idx) else {
            return ("", "", DEFAULT_COST);
        };
        let end = self
            .offsets
            .get(idx + 1)
            .map_or(self.blob.len(), |&v| v as usize);
        let line = self
            .blob
            .get(start as usize..end)
            .unwrap_or("")
            .trim_end_matches('\n');
        let mut parts = line.split('\t');
        let surf = parts.next().unwrap_or("");
        let reading = parts.next().unwrap_or("");
        let cost = parts
            .next()
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(DEFAULT_COST);
        (surf, reading, cost)
    }

    fn range(&self, ch: char) -> Option<(usize, usize)> {
        let i = self.first.binary_search_by_key(&ch, |e| e.0).ok()?;
        let entry = self.first.get(i)?;
        Some((entry.1 as usize, entry.2 as usize))
    }

    fn cmp_surface(&self, idx: usize, prefix: &[char]) -> Ordering {
        let surf = self.line(idx).0;
        let mut sc = surf.chars();
        for &pc in prefix {
            match sc.next() {
                Some(c) => match c.cmp(&pc) {
                    Ordering::Equal => continue,
                    o => return o,
                },
                None => return Ordering::Less,
            }
        }
        match sc.next() {
            Some(_) => Ordering::Greater,
            None => Ordering::Equal,
        }
    }

    fn find_exact(&self, lo: usize, hi: usize, prefix: &[char]) -> Option<usize> {
        let (mut lo, mut hi) = (lo, hi);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.cmp_surface(mid, prefix) {
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
                Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    /// All dictionary entries matching a prefix of `chars`, as (char_len, reading, cost).
    pub(crate) fn matches(&self, chars: &[char], prev_is_kana: bool) -> Vec<(usize, &str, u16)> {
        let mut out = Vec::new();
        let Some(&first) = chars.first() else {
            return out;
        };
        let Some((lo, hi)) = self.range(first) else {
            return out;
        };
        let max_len = chars.len().min(self.max_chars);
        for len in 1..=max_len {
            if let Some(idx) = self.find_exact(lo, hi, &chars[..len]) {
                let (surf, reading, cost) = self.line(idx);
                if prev_is_kana {
                    if let Some(c0) = surf.chars().next() {
                        let kana_prefixed = is_kana(c0) && surf.chars().any(is_kanji);
                        if kana_prefixed && !matches!(c0, 'お' | 'ご' | '御') {
                            continue;
                        }
                    }
                }
                out.push((len, reading, cost));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_empty_or_malformed_tables() {
        assert!(Table::parse(String::new()).is_none());
        assert!(Table::parse("no tabs here\n".to_string()).is_none());
    }

    #[test]
    fn embedded_table_loads_and_finds_known_entries() {
        let t = table().expect("embedded kanji table should load");
        let chars: Vec<char> = "夜に駆ける".chars().collect();
        let matches = t.matches(&chars, false);
        assert!(matches
            .iter()
            .any(|(len, reading, _)| *len == 1 && *reading == "よる"));
        let chars: Vec<char> = "日本語".chars().collect();
        let matches = t.matches(&chars, false);
        assert!(matches
            .iter()
            .any(|(len, reading, _)| *len == 3 && *reading == "にほんご"));
    }
}
