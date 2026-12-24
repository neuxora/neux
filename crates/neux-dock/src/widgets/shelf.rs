//! macOS File Shelf Stack + Pinned Folder Stack peek popup widget.
//!
//! - Drag files onto the File Shelf Stack pill to hold them temporarily with a count badge,
//!   open them, remove them, or drag them out to another app.
//! - Pinned Folder Stacks read directory entries on click (like macOS Dock Folder Stacks)
//!   and present a fast peek popover sorted by directories/name/modified time.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// A file or folder currently parked on the File Shelf Stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub path: PathBuf,
    pub display_name: String,
    pub size_bytes: u64,
    pub is_dir: bool,
}

impl ShelfItem {
    pub fn from_path(path: PathBuf) -> Self {
        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let (size_bytes, is_dir) = fs::metadata(&path)
            .map(|m| (m.len(), m.is_dir()))
            .unwrap_or((0, false));
        Self {
            path,
            display_name,
            size_bytes,
            is_dir,
        }
    }
}

/// Sort order for Pinned Folder Stack peek popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FolderSortMode {
    #[default]
    NameDirsFirst,
    ModifiedNewest,
}

/// A single entry read from a pinned folder stack directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_unix: u64,
}

/// A macOS-style pinned folder stack whose directory entries are read on click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedFolderStack {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub max_entries: usize,
    pub sort_mode: FolderSortMode,
    pub cached_entries: Vec<FolderEntry>,
}

impl PinnedFolderStack {
    pub fn new(id: impl Into<String>, label: impl Into<String>, path: PathBuf) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            path,
            max_entries: 24,
            sort_mode: FolderSortMode::NameDirsFirst,
            cached_entries: Vec::new(),
        }
    }

    /// Read directory entries from disk and refresh `cached_entries`.
    pub fn refresh_entries(&mut self) -> std::io::Result<usize> {
        let entries = list_folder_entries(&self.path, self.sort_mode, self.max_entries)?;
        let count = entries.len();
        self.cached_entries = entries;
        Ok(count)
    }
}

/// Read and sort entries inside `dir` up to `max_entries`.
pub fn list_folder_entries(
    dir: &Path,
    sort_mode: FolderSortMode,
    max_entries: usize,
) -> std::io::Result<Vec<FolderEntry>> {
    let mut entries = Vec::new();
    for entry_res in fs::read_dir(dir)? {
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified_unix = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        entries.push(FolderEntry {
            name,
            path,
            is_dir,
            size_bytes,
            modified_unix,
        });
    }

    match sort_mode {
        FolderSortMode::NameDirsFirst => {
            entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
        }
        FolderSortMode::ModifiedNewest => {
            entries.sort_by(|a, b| {
                b.modified_unix
                    .cmp(&a.modified_unix)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
        }
    }

    entries.truncate(max_entries);
    Ok(entries)
}

/// File Shelf Stack & Pinned Folder Stack widget.
pub struct ShelfWidget {
    pub items: Vec<ShelfItem>,
    pub folder_stacks: Vec<PinnedFolderStack>,
    pub active_folder_id: Option<String>,
    pub drag_hover_pulse: f32,
}

impl Default for ShelfWidget {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            folder_stacks: Vec::new(),
            active_folder_id: None,
            drag_hover_pulse: 0.0,
        }
    }
}

impl ShelfWidget {
    /// Add dropped files to the shelf, ignoring duplicates. Returns count of newly added files.
    pub fn add_files(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            if self.items.iter().any(|item| item.path == path) {
                continue;
            }
            self.items.push(ShelfItem::from_path(path));
            added += 1;
        }
        if added > 0 {
            self.drag_hover_pulse = 1.0;
        }
        added
    }

    /// Remove an item by path string.
    pub fn remove_by_path(&mut self, path_str: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.path.to_string_lossy() != path_str);
        self.items.len() < before
    }

    /// Pin a directory as a macOS Dock Folder Stack.
    pub fn pin_folder(&mut self, stack: PinnedFolderStack) {
        if let Some(existing) = self.folder_stacks.iter_mut().find(|s| s.id == stack.id) {
            *existing = stack;
        } else {
            self.folder_stacks.push(stack);
        }
    }

    /// Refresh all pinned folder stacks (or the active one) on click.
    pub fn refresh_active_folder(&mut self) {
        if let Some(active_id) = self.active_folder_id.clone() {
            if let Some(stack) = self.folder_stacks.iter_mut().find(|s| s.id == active_id) {
                let _ = stack.refresh_entries();
            }
        } else {
            for stack in &mut self.folder_stacks {
                let _ = stack.refresh_entries();
            }
        }
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }
}

impl DockWidget for ShelfWidget {
    fn id(&self) -> &'static str {
        "shelf"
    }

    fn label(&self) -> &'static str {
        "File Shelf"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        let base = (bar_height * 1.18).clamp(56.0, 74.0);
        if self.items.is_empty() {
            base
        } else {
            base + 12.0
        }
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.file_shelf
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        if self.drag_hover_pulse > 0.005 {
            self.drag_hover_pulse = (self.drag_hover_pulse - dt_secs * 2.4).max(0.0);
            return true;
        }
        self.drag_hover_pulse = 0.0;
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = [0.38, 0.72, 1.0, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "File Shelf & Stacks");
        model.subtitle = Some(format!(
            "{} staged · {} pinned folders",
            self.items.len(),
            self.folder_stacks.len()
        ));
        model.width_logical = 340.0;

        let shelf_items: Vec<PopupItem> = if self.items.is_empty() {
            vec![PopupItem::new(
                "empty_shelf",
                "Drop files onto the Shelf pill",
                WidgetAction::SelectItem("empty_shelf".into()),
            )]
        } else {
            self.items
                .iter()
                .map(|item| {
                    let path_str = item.path.to_string_lossy().into_owned();
                    let mut row = PopupItem::new(
                        path_str.clone(),
                        item.display_name.clone(),
                        WidgetAction::SelectItem(path_str.clone()),
                    );
                    row.subtitle = Some(if item.is_dir {
                        "Folder".to_string()
                    } else {
                        format_bytes(item.size_bytes)
                    });
                    row.secondary_action = Some(PopupButton::new(
                        "Remove",
                        WidgetAction::RemoveItem(path_str),
                    ));
                    row
                })
                .collect()
        };

        let mut sections = vec![PopupSection::new(Some("Staged Files"), shelf_items)];

        for stack in &self.folder_stacks {
            let entries: Vec<PopupItem> = stack
                .cached_entries
                .iter()
                .map(|entry| {
                    let path_str = entry.path.to_string_lossy().into_owned();
                    let mut row = PopupItem::new(
                        path_str.clone(),
                        entry.name.clone(),
                        WidgetAction::SelectItem(path_str),
                    );
                    row.badge = Some(if entry.is_dir { "Folder" } else { "File" }.to_string());
                    row.subtitle = if entry.is_dir {
                        None
                    } else {
                        Some(format_bytes(entry.size_bytes))
                    };
                    row
                })
                .collect();
            sections.push(PopupSection::new(Some(stack.label.clone()), entries));
        }

        model.sections = sections;
        if !self.items.is_empty() {
            model.footer_actions.push(PopupButton::new(
                "Clear Shelf",
                WidgetAction::Trigger("clear_all".to_string()),
            ));
        }
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => {
                self.refresh_active_folder();
                WidgetCommand::OpenPopup(self.id())
            }
            WidgetAction::DropFiles(paths) => {
                let added = self.add_files(paths.clone());
                if added > 0 {
                    WidgetCommand::Redraw
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::SelectItem(path_str) => {
                if path_str == "empty_shelf" {
                    if let Ok(profile) = std::env::var("USERPROFILE") {
                        return WidgetCommand::OpenPath(PathBuf::from(profile).join("Downloads"));
                    }
                    return WidgetCommand::ClosePopup;
                }
                WidgetCommand::OpenPath(PathBuf::from(path_str))
            }
            WidgetAction::RemoveItem(path_str) => {
                if self.remove_by_path(path_str) {
                    WidgetCommand::Redraw
                } else {
                    WidgetCommand::None
                }
            }
            WidgetAction::Trigger(cmd) if cmd == "clear_all" => {
                self.items.clear();
                WidgetCommand::Redraw
            }
            WidgetAction::Trigger(cmd) if cmd.starts_with("peek_folder:") => {
                let folder_id = cmd.trim_start_matches("peek_folder:").to_string();
                self.active_folder_id = Some(folder_id);
                self.refresh_active_folder();
                WidgetCommand::OpenPopup(self.id())
            }
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(paths) = &data.shelf_paths {
            self.items = paths.iter().cloned().map(ShelfItem::from_path).collect();
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(format!("{}", self.items.len()))
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_shelf_adds_deduplicates_and_removes() {
        let mut shelf = ShelfWidget::default();
        let added = shelf.add_files(vec![
            PathBuf::from("C:/tmp/a.txt"),
            PathBuf::from("C:/tmp/b.png"),
            PathBuf::from("C:/tmp/a.txt"),
        ]);
        assert_eq!(added, 2);
        assert_eq!(shelf.count(), 2);

        let cmd = shelf.handle_action(&WidgetAction::RemoveItem("C:/tmp/a.txt".into()));
        assert_eq!(cmd, WidgetCommand::Redraw);
        assert_eq!(shelf.count(), 1);
    }

    #[test]
    fn pinned_folder_stack_reads_and_sorts_directory_entries() {
        let root = std::env::temp_dir().join(format!(
            "neux_dock_folder_stack_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("alpha_dir")).expect("create subdir");
        fs::write(root.join("zeta.txt"), b"hello").expect("write zeta");
        fs::write(root.join("beta.md"), b"world!").expect("write beta");
        fs::write(root.join(".hidden"), b"skip").expect("write hidden");

        let mut stack = PinnedFolderStack::new("downloads", "Downloads", root.clone());
        let count = stack.refresh_entries().expect("refresh entries");
        assert_eq!(count, 3);
        assert_eq!(stack.cached_entries[0].name, "alpha_dir");
        assert!(stack.cached_entries[0].is_dir);
        assert_eq!(stack.cached_entries[1].name, "beta.md");
        assert_eq!(stack.cached_entries[2].name, "zeta.txt");

        let _ = fs::remove_dir_all(&root);
    }
}
