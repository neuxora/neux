//! G3 Downloads as Live Activities: watches the Downloads folder for browser temp files
//! (`.crdownload` / `.part` / `.partial` / `.download`) and turns them into activities.

use std::collections::HashSet;
use std::path::Path;

use crate::platform::events::{AppEvent, EventBus};
use crate::services::activities::{ActAction, ActState, ActivityMsg};

const TEMP_EXTS: [&str; 4] = [".crdownload", ".part", ".partial", ".download"];

/// A file-name change in the watched folder (names are relative to it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEvent {
    Added(String),
    Removed(String),
    Renamed { old: String, new: String },
}

/// `video.mp4.crdownload` -> `Some("video.mp4")`; non-temp names -> `None`.
pub fn final_name(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    TEMP_EXTS
        .iter()
        .find(|e| lower.ends_with(*e))
        .map(|e| name[..name.len() - e.len()].to_string())
        .filter(|s| !s.is_empty())
}

fn msg(id: &str, label: &str, state: ActState, action: Option<ActAction>) -> ActivityMsg {
    ActivityMsg { id: id.to_string(), label: label.to_string(), value: None, state, clear: false, action }
}

fn id_of(final_name: &str) -> String {
    format!("dl:{final_name}")
}

/// Map one folder event to activity messages. `tracked` holds the ids of downloads in flight;
/// `final_exists` tells whether a final file is present (temp deleted because it was finalised).
pub fn map_event(
    ev: &FileEvent,
    dir: &Path,
    tracked: &mut HashSet<String>,
    final_exists: &dyn Fn(&str) -> bool,
) -> Vec<ActivityMsg> {
    let done = |name: &str| Some(ActAction::OpenPath(dir.join(name)));
    match ev {
        FileEvent::Added(n) => match final_name(n) {
            Some(f) => {
                tracked.insert(id_of(&f));
                vec![msg(&id_of(&f), &f, ActState::Running, None)]
            }
            // Final file appears: finishes a tracked download (temp already gone).
            None if tracked.remove(&id_of(n)) => vec![msg(&id_of(n), n, ActState::Done, done(n))],
            None => vec![],
        },
        FileEvent::Removed(n) => match final_name(n) {
            Some(f) if tracked.remove(&id_of(&f)) => {
                if final_exists(&f) {
                    vec![msg(&id_of(&f), &f, ActState::Done, done(&f))]
                } else {
                    vec![msg(&id_of(&f), &f, ActState::Failed, None)]
                }
            }
            _ => vec![],
        },
        FileEvent::Renamed { old, new } => {
            let Some(of) = final_name(old) else {
                return map_event(&FileEvent::Added(new.clone()), dir, tracked, final_exists);
            };
            if !tracked.remove(&id_of(&of)) {
                return map_event(&FileEvent::Added(new.clone()), dir, tracked, final_exists);
            }
            match final_name(new) {
                // Temp -> temp (browser picked the real name): move the activity.
                Some(nf) => {
                    tracked.insert(id_of(&nf));
                    let mut out = Vec::new();
                    if nf != of {
                        out.push(ActivityMsg { clear: true, ..msg(&id_of(&of), "", ActState::Running, None) });
                    }
                    out.push(msg(&id_of(&nf), &nf, ActState::Running, None));
                    out
                }
                // Temp -> final: done (label may differ if the browser de-duplicated the name).
                None => vec![msg(&id_of(&of), new, ActState::Done, done(new))],
            }
        }
    }
}

/// Spawn the watcher thread (no-op off Windows).
pub fn spawn(bus: EventBus) {
    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("neux-downloads".to_string())
            .spawn(move || watch(bus))
            .ok();
    }
    #[cfg(not(windows))]
    let _ = bus;
}

#[cfg(windows)]
fn watch(bus: EventBus) {
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_REMOVED,
        FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_INFORMATION,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    let _ = GENERIC_READ;
    let Ok(pw) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }) else { return };
    let dir_str = unsafe { pw.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(pw.0 as *const _)) };
    if dir_str.is_empty() {
        return;
    }
    let dir = std::path::PathBuf::from(&dir_str);
    let wdir: Vec<u16> = dir_str.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateFileW(
            windows::core::PCWSTR(wdir.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    };
    let Ok(handle) = handle else { return };

    let mut tracked: HashSet<String> = HashSet::new();
    let mut buf = vec![0u32; 16 * 1024]; // 64 KiB, DWORD aligned
    let mut pending_old: Option<String> = None;
    loop {
        let mut returned = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 4) as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME,
                Some(&mut returned),
                None,
                None,
            )
        };
        if ok.is_err() {
            break;
        }
        if returned == 0 {
            continue; // buffer overflow: events lost, keep watching
        }
        let mut events = Vec::new();
        let base = buf.as_ptr() as *const u8;
        let mut off = 0usize;
        loop {
            let info = unsafe { &*(base.add(off) as *const FILE_NOTIFY_INFORMATION) };
            let n = info.FileNameLength as usize / 2;
            let name = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), n) };
            let name = String::from_utf16_lossy(name);
            match info.Action {
                a if a == FILE_ACTION_ADDED => events.push(FileEvent::Added(name)),
                a if a == FILE_ACTION_REMOVED => events.push(FileEvent::Removed(name)),
                a if a == FILE_ACTION_RENAMED_OLD_NAME => pending_old = Some(name),
                a if a == FILE_ACTION_RENAMED_NEW_NAME => match pending_old.take() {
                    Some(old) => events.push(FileEvent::Renamed { old, new: name }),
                    None => events.push(FileEvent::Added(name)),
                },
                _ => {}
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            off += info.NextEntryOffset as usize;
        }
        let exists = |f: &str| dir.join(f).exists();
        for ev in &events {
            for m in map_event(ev, &dir, &mut tracked, &exists) {
                bus.emit(AppEvent::Activity(m));
            }
        }
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(evs: &[FileEvent], exists: bool) -> Vec<ActivityMsg> {
        let mut t = HashSet::new();
        let dir = Path::new("C:\\dl");
        evs.iter().flat_map(|e| map_event(e, dir, &mut t, &|_| exists)).collect()
    }

    #[test]
    fn strips_temp_extensions() {
        assert_eq!(final_name("a.zip.crdownload").as_deref(), Some("a.zip"));
        assert_eq!(final_name("a.ISO.PART").as_deref(), Some("a.ISO"));
        assert_eq!(final_name("a.partial").as_deref(), Some("a"));
        assert_eq!(final_name("a.download").as_deref(), Some("a"));
        assert_eq!(final_name("a.zip"), None);
        assert_eq!(final_name(".part"), None);
    }

    #[test]
    fn temp_added_is_running_spinner() {
        let m = run(&[FileEvent::Added("a.zip.crdownload".into())], false);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].id.as_str(), m[0].label.as_str(), m[0].state, m[0].value), ("dl:a.zip", "a.zip", ActState::Running, None));
        assert!(run(&[FileEvent::Added("plain.txt".into())], false).is_empty());
    }

    #[test]
    fn rename_to_final_is_done_with_open_action() {
        let m = run(
            &[
                FileEvent::Added("a.zip.crdownload".into()),
                FileEvent::Renamed { old: "a.zip.crdownload".into(), new: "a.zip".into() },
            ],
            true,
        );
        assert_eq!(m[1].state, ActState::Done);
        assert_eq!(m[1].id, "dl:a.zip");
        assert_eq!(m[1].action, Some(ActAction::OpenPath(Path::new("C:\\dl").join("a.zip"))));
    }

    #[test]
    fn dedup_rename_keeps_id_and_shows_new_name() {
        let m = run(
            &[
                FileEvent::Added("a.zip.crdownload".into()),
                FileEvent::Renamed { old: "a.zip.crdownload".into(), new: "a (1).zip".into() },
            ],
            true,
        );
        assert_eq!((m[1].id.as_str(), m[1].label.as_str(), m[1].state), ("dl:a.zip", "a (1).zip", ActState::Done));
    }

    #[test]
    fn delete_without_final_fails_with_final_done() {
        let evs = [FileEvent::Added("a.part".into()), FileEvent::Removed("a.part".into())];
        assert_eq!(run(&evs, false)[1].state, ActState::Failed);
        assert_eq!(run(&evs, true)[1].state, ActState::Done);
        // Untracked removal is ignored.
        assert!(run(&[FileEvent::Removed("x.part".into())], false).is_empty());
    }

    #[test]
    fn final_appearing_finishes_tracked_download() {
        let m = run(&[FileEvent::Added("a.zip.part".into()), FileEvent::Added("a.zip".into())], true);
        assert_eq!(m[1].state, ActState::Done);
    }

    #[test]
    fn temp_to_temp_moves_activity() {
        let m = run(
            &[
                FileEvent::Added("Unconfirmed 1.crdownload".into()),
                FileEvent::Renamed { old: "Unconfirmed 1.crdownload".into(), new: "a.zip.crdownload".into() },
            ],
            false,
        );
        assert!(m[1].clear && m[1].id == "dl:Unconfirmed 1");
        assert_eq!((m[2].id.as_str(), m[2].state), ("dl:a.zip", ActState::Running));
    }
}
