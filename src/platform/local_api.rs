//! G7 Local API: line-delimited JSON over the named pipe `\\.\pipe\xarrisland` (default off).
//! Pure parsing lives in `parse_line`; the Win32 server is a single thread serving one client at a time.

use serde::Deserialize;

use crate::platform::events::{AppEvent, EventBus};
use crate::platform::system_hud::PopupEventPayload;
use crate::services::activities::{ActState, ActivityMsg};

/// Longest accepted request line (bytes, excluding the newline).
pub const MAX_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiMsg {
    Activity(ActivityMsg),
    Notify { title: String, body: String },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Raw {
    Activity {
        id: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        value: Option<u8>,
        #[serde(default)]
        done: bool,
        #[serde(default)]
        fail: bool,
        #[serde(default)]
        clear: bool,
    },
    Notify {
        title: String,
        #[serde(default)]
        body: String,
    },
}

pub fn parse_line(line: &str) -> Result<ApiMsg, String> {
    match serde_json::from_str::<Raw>(line.trim()).map_err(|e| format!("invalid json: {e}"))? {
        Raw::Activity { id, label, value, done, fail, clear } => {
            if id.is_empty() {
                return Err("id is required".into());
            }
            if value.is_some_and(|v| v > 100) {
                return Err("value must be 0-100".into());
            }
            let state = if fail {
                ActState::Failed
            } else if done {
                ActState::Done
            } else {
                ActState::Running
            };
            Ok(ApiMsg::Activity(ActivityMsg { id, label, value, state, clear, action: None }))
        }
        Raw::Notify { title, body } => {
            if title.trim().is_empty() {
                return Err("title is required".into());
            }
            Ok(ApiMsg::Notify { title, body })
        }
    }
}

/// Parse + dispatch one line; returns the reply to write back.
fn handle_line(bus: &EventBus, line: &str) -> String {
    match parse_line(line) {
        Ok(ApiMsg::Activity(m)) => {
            bus.emit(AppEvent::Activity(m));
            "ok\n".into()
        }
        Ok(ApiMsg::Notify { title, body }) => {
            bus.emit(AppEvent::Popup(PopupEventPayload {
                kind: "notify".to_string(),
                title,
                subtitle: body,
                level: None,
                state: "info".to_string(),
            }));
            "ok\n".into()
        }
        Err(e) => format!("error: {}\n", e.replace('\n', " ")),
    }
}

pub fn spawn(bus: EventBus) {
    #[cfg(windows)]
    {
        std::thread::Builder::new().name("xarr-local-api".to_string()).spawn(move || serve(bus)).ok();
    }
    #[cfg(not(windows))]
    let _ = bus;
}

#[cfg(windows)]
fn serve(bus: EventBus) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    // Owner-only DACL (OW = owner rights = the user that runs XarrIsland); nobody else, no remote.
    let mut sd = PSECURITY_DESCRIPTOR::default();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:P(A;;GA;;;OW)"), SDDL_REVISION_1, &mut sd, None)
    }
    .is_err()
    {
        return;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    let name = w!(r"\\.\pipe\xarrisland");
    let mut first = true;
    loop {
        let flags = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { Default::default() };
        let pipe = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.0),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                Some(&sa),
            )
        };
        if pipe.is_invalid() {
            // First instance already owned by someone else (or failed): do not serve.
            if first {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        first = false;
        // ERROR_PIPE_CONNECTED (client raced us) is also an Err; reading will just proceed.
        let _ = unsafe { ConnectNamedPipe(pipe, None) };
        let reply = |s: &str| {
            let mut n = 0u32;
            let _ = unsafe { WriteFile(pipe, Some(s.as_bytes()), Some(&mut n), None) };
        };
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 1024];
        'client: loop {
            let mut n = 0u32;
            if unsafe { ReadFile(pipe, Some(&mut chunk), Some(&mut n), None) }.is_err() || n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n as usize]);
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                if line.len() - 1 > MAX_LINE {
                    reply("error: line too long\n");
                    break 'client;
                }
                reply(&handle_line(&bus, &String::from_utf8_lossy(&line)));
            }
            if buf.len() > MAX_LINE {
                reply("error: line too long\n");
                break;
            }
        }
        unsafe {
            let _ = DisconnectNamedPipe(pipe);
            let _ = CloseHandle(pipe);
        }
    }
    unsafe {
        let _ = LocalFree(HLOCAL(sd.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_maps_like_cli() {
        let m = parse_line(r#"{"type":"activity","id":"b","label":"Build","value":40}"#).unwrap();
        assert_eq!(
            m,
            ApiMsg::Activity(ActivityMsg { id: "b".into(), label: "Build".into(), value: Some(40), state: ActState::Running, clear: false, action: None })
        );
        let ApiMsg::Activity(f) = parse_line(r#"{"type":"activity","id":"b","done":true,"fail":true,"clear":true}"#).unwrap() else { panic!() };
        assert_eq!((f.state, f.clear), (ActState::Failed, true));
        let ApiMsg::Activity(d) = parse_line(r#"{"type":"activity","id":"b","done":true}"#).unwrap() else { panic!() };
        assert_eq!(d.state, ActState::Done);
    }

    #[test]
    fn notify_and_errors() {
        assert_eq!(
            parse_line(r#"{"type":"notify","title":"Hi","body":"there"}"#).unwrap(),
            ApiMsg::Notify { title: "Hi".into(), body: "there".into() }
        );
        assert!(parse_line(r#"{"type":"notify","title":" "}"#).is_err());
        assert!(parse_line(r#"{"type":"activity","id":""}"#).is_err());
        assert!(parse_line(r#"{"type":"activity","id":"a","value":101}"#).is_err());
        assert!(parse_line(r#"{"type":"nope"}"#).is_err());
        assert!(parse_line("not json").is_err());
    }
}
