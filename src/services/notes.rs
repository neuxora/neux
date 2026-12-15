//! Quick scratchpad notes persisted atomically to `%APPDATA%\XarrIsland\data\notes.json`.
//!
//! Keeps at most `MAX_NOTES` (12) notes ordered newest-first.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::services::store::{app_data_dir, write_json_atomic};

pub const MAX_NOTES: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NoteItem {
    pub id: String,
    pub text: String,
    pub updated_ms: u64,
}

pub struct NotesStore {
    path: Option<PathBuf>,
    items: Vec<NoteItem>,
    seq: u64,
}

impl Default for NotesStore {
    fn default() -> Self {
        Self {
            path: None,
            items: Vec::new(),
            seq: 0,
        }
    }
}

impl NotesStore {
    /// Load notes from `%APPDATA%\XarrIsland\data\notes.json`.
    pub fn load() -> Self {
        Self::load_at(app_data_dir().join("data").join("notes.json"))
    }

    /// Load notes from an explicit file path (useful for isolated tests).
    pub fn load_at(path: PathBuf) -> Self {
        let mut items: Vec<NoteItem> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if items.len() > MAX_NOTES {
            items.truncate(MAX_NOTES);
        }
        Self {
            path: Some(path),
            items,
            seq: 0,
        }
    }

    pub fn items(&self) -> &[NoteItem] {
        &self.items
    }

    /// Trim and prepend a new note (capped at 12 notes, newest first).
    /// Returns `Some(id)` on success or `None` if the trimmed text is empty.
    pub fn add(&mut self, text: String) -> Option<String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let updated_ms = now_ms();
        self.seq = self.seq.wrapping_add(1);
        let id = format!("note-{updated_ms}-{}", self.seq);
        self.items.insert(
            0,
            NoteItem {
                id: id.clone(),
                text: trimmed.to_string(),
                updated_ms,
            },
        );
        if self.items.len() > MAX_NOTES {
            self.items.truncate(MAX_NOTES);
        }
        self.save();
        Some(id)
    }

    /// Remove a note by its `id`. Returns `true` if a note was removed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        let removed = self.items.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    /// Atomically persist current notes to disk.
    pub fn save(&self) {
        if let Some(ref path) = self.path {
            let _ = write_json_atomic(path, &self.items);
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_trims_orders_newest_first_and_rejects_blank() {
        let mut store = NotesStore::default();
        assert!(store.add("   \t\n ".to_string()).is_none());
        assert!(store.items().is_empty());

        let id1 = store.add("  first note  ".to_string()).expect("first");
        let id2 = store.add("second note".to_string()).expect("second");
        assert_ne!(id1, id2);
        assert_eq!(store.items().len(), 2);
        assert_eq!(store.items()[0].text, "second note");
        assert_eq!(store.items()[1].text, "first note");
    }

    #[test]
    fn add_caps_at_twelve_notes() {
        let mut store = NotesStore::default();
        for i in 1..=15 {
            store.add(format!("note {i}")).unwrap();
        }
        assert_eq!(store.items().len(), MAX_NOTES);
        assert_eq!(store.items()[0].text, "note 15");
        assert_eq!(store.items()[MAX_NOTES - 1].text, "note 4");
    }

    #[test]
    fn remove_deletes_matching_id_only() {
        let mut store = NotesStore::default();
        let id1 = store.add("alpha".to_string()).unwrap();
        let id2 = store.add("beta".to_string()).unwrap();

        assert!(!store.remove("nonexistent"));
        assert!(store.remove(&id1));
        assert!(!store.remove(&id1));
        assert_eq!(store.items().len(), 1);
        assert_eq!(store.items()[0].id, id2);
    }

    #[test]
    fn json_roundtrip_persists_atomically() {
        let tmp = std::env::temp_dir().join(format!(
            "xarrisland_notes_test_{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);

        let mut store = NotesStore::load_at(tmp.clone());
        let id1 = store.add("buy coffee".to_string()).unwrap();
        let id2 = store.add("ship milestone e".to_string()).unwrap();
        store.save();

        let reloaded = NotesStore::load_at(tmp.clone());
        assert_eq!(reloaded.items().len(), 2);
        assert_eq!(reloaded.items()[0].id, id2);
        assert_eq!(reloaded.items()[0].text, "ship milestone e");
        assert_eq!(reloaded.items()[1].id, id1);
        assert_eq!(reloaded.items()[1].text, "buy coffee");

        let _ = std::fs::remove_file(&tmp);
    }
}
