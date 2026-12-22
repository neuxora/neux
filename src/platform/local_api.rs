//! G7 Local API: line-delimited JSON over the named pipe `\\.\pipe\neux` (default off).
//! Pure parsing lives in `parse_line`; the Win32 server is a single thread serving one client at a time.

use serde::Deserialize;

use crate::platform::events::{AppEvent, EventBus};
use crate::platform::system_hud::PopupEventPayload;
use crate::services::activities::{
    normalize_settings_section, normalize_timer_label, parse_page_target, validate_timer_seconds,
    ActState, ActivityMsg, PageTarget,
};

/// Longest accepted request line (bytes, excluding the newline).
pub const MAX_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiMsg {
    Activity(ActivityMsg),
    Notify { title: String, body: String },
    Timer { seconds: u64, label: Option<String> },
    Page(PageTarget),
    Settings { section: String },
    Ping,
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
    Timer {
        seconds: i64,
        #[serde(default)]
        label: Option<String>,
    },
    Page {
        #[serde(default)]
        direction: Option<String>,
        #[serde(default)]
        name: Option<String>,
    },
    Settings {
        #[serde(default)]
        section: Option<String>,
    },
    Ping,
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
        Raw::Timer { seconds, label } => {
            let seconds = validate_timer_seconds(seconds)?;
            let label = normalize_timer_label(label)?;
            Ok(ApiMsg::Timer { seconds, label })
        }
        Raw::Page { direction, name } => {
            Ok(ApiMsg::Page(parse_page_target(direction, name)?))
        }
        Raw::Settings { section } => {
            let section = match section {
                Some(s) => normalize_settings_section(&s)?,
                None => "General".to_string(),
            };
            Ok(ApiMsg::Settings { section })
        }
        Raw::Ping => Ok(ApiMsg::Ping),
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
        Ok(ApiMsg::Timer { seconds, label }) => {
            bus.emit(AppEvent::StartTimer { label, seconds });
            "ok\n".into()
        }
        Ok(ApiMsg::Page(PageTarget::Next)) => {
            bus.emit(AppEvent::PageNav { direction: "next".to_string() });
            "ok\n".into()
        }
        Ok(ApiMsg::Page(PageTarget::Prev)) => {
            bus.emit(AppEvent::PageNav { direction: "prev".to_string() });
            "ok\n".into()
        }
        Ok(ApiMsg::Page(PageTarget::Named(name))) => {
            bus.emit(AppEvent::PageNavTo { name });
            "ok\n".into()
        }
        Ok(ApiMsg::Settings { section }) => {
            bus.emit(AppEvent::OpenSettingsAtSection(section));
            "ok\n".into()
        }
        Ok(ApiMsg::Ping) => {
            format!("{{\"ok\":true,\"version\":\"{}\"}}\n", env!("CARGO_PKG_VERSION"))
        }
        Err(e) => format!("error: {}\n", e.replace('\n', " ")),
    }
}

pub fn spawn(bus: EventBus) {
    #[cfg(windows)]
    {
        std::thread::Builder::new().name("neux-local-api".to_string()).spawn(move || serve(bus)).ok();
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

    // Owner-only DACL (OW = owner rights = the user that runs Neux); nobody else, no remote.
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
    let name = w!(r"\\.\pipe\neux");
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

    fn activity(line: &str) -> ActivityMsg {
        match parse_line(line).unwrap() {
            ApiMsg::Activity(m) => m,
            other => panic!("expected activity, got {other:?}"),
        }
    }

    #[test]
    fn parse_line_rejects_invalid_json_and_wrong_shapes() {
        for bad in [
            "",
            "   ",
            "{",
            "not json",
            "[]",
            "null",
            "42",
            "\"str\"",
            r#"{"id":"a"}"#,
            r#"{"type":"nope"}"#,
            r#"{"type":"activity"}"#,
            r#"{"type":"notify"}"#,
            r#"{"type":"activity","id":"a","value":"50"}"#,
            r#"{"type":"activity","id":"a","value":300}"#,
            r#"{"type":"activity","id":"a","value":-1}"#,
            r#"{"type":"activity","id":"a","done":"yes"}"#,
            r#"{"type":"activity","id":"a"} trailing"#,
        ] {
            let err = parse_line(bad).expect_err(bad);
            assert!(err.starts_with("invalid json:"), "{bad} -> {err}");
        }

        // Unknown extra fields are ignored.
        let m = activity(r#"{"type":"activity","id":"a","extra":1,"nested":{"x":true}}"#);
        assert_eq!(m.id, "a");
        assert_eq!(m.state, ActState::Running);
    }

    #[test]
    fn parse_line_validates_required_id_and_title() {
        assert_eq!(
            parse_line(r#"{"type":"activity","id":""}"#).unwrap_err(),
            "id is required"
        );
        assert_eq!(
            parse_line(r#"{"type":"notify","title":""}"#).unwrap_err(),
            "title is required"
        );
        assert_eq!(
            parse_line(r#"{"type":"notify","title":"   \t  "}"#).unwrap_err(),
            "title is required"
        );
        assert_eq!(
            parse_line(r#"{"type":"notify","title":"\u00a0\u2003"}"#).unwrap_err(),
            "title is required"
        );

        // Missing optional fields fall back to empty defaults.
        let m = activity(r#"{"type":"activity","id":"a"}"#);
        assert_eq!((m.label.as_str(), m.value, m.clear), ("", None, false));
        assert_eq!(
            parse_line(r#"{"type":"notify","title":"Hi"}"#).unwrap(),
            ApiMsg::Notify { title: "Hi".into(), body: String::new() }
        );
    }

    #[test]
    fn parse_line_accepts_whitespace_and_unicode() {
        let padded = "  \t\r\n {\"type\":\"activity\",\"id\":\"a\"} \r\n\t ";
        assert_eq!(activity(padded).id, "a");

        let spaced = "{\n  \"type\" : \"notify\" ,\n  \"title\" : \"Halo\" ,\n  \"body\" : \"Apa kabar?\"\n}";
        assert_eq!(
            parse_line(spaced).unwrap(),
            ApiMsg::Notify { title: "Halo".into(), body: "Apa kabar?".into() }
        );

        let m = activity(
            r#"{"type":"activity","id":"unduh:laporan","label":"Membangun 🚀 — café","value":75}"#,
        );
        assert_eq!(m.id, "unduh:laporan");
        assert_eq!(m.label, "Membangun 🚀 — café");
        assert_eq!(m.value, Some(75));

        assert_eq!(
            parse_line(r#"{"type":"notify","title":"Halo, V 👋","body":"日本語 / العربية"}"#).unwrap(),
            ApiMsg::Notify { title: "Halo, V 👋".into(), body: "日本語 / العربية".into() }
        );
        assert_eq!(
            parse_line(r#"{"type":"notify","title":"Caf\u00e9"}"#).unwrap(),
            ApiMsg::Notify { title: "Café".into(), body: String::new() }
        );
    }

    #[test]
    fn parse_line_value_bounds_and_state_combinations() {
        assert_eq!(activity(r#"{"type":"activity","id":"a","value":0}"#).value, Some(0));
        assert_eq!(activity(r#"{"type":"activity","id":"a","value":100}"#).value, Some(100));
        assert_eq!(activity(r#"{"type":"activity","id":"a","value":null}"#).value, None);
        assert_eq!(
            parse_line(r#"{"type":"activity","id":"a","value":101}"#).unwrap_err(),
            "value must be 0-100"
        );
        assert_eq!(
            parse_line(r#"{"type":"activity","id":"a","value":255}"#).unwrap_err(),
            "value must be 0-100"
        );
        assert!(parse_line(r#"{"type":"activity","id":"a","value":256}"#).is_err());

        let done = activity(r#"{"type":"activity","id":"a","done":true}"#);
        assert_eq!((done.state, done.clear), (ActState::Done, false));
        let fail = activity(r#"{"type":"activity","id":"a","fail":true}"#);
        assert_eq!((fail.state, fail.clear), (ActState::Failed, false));
        let both = activity(r#"{"type":"activity","id":"a","done":true,"fail":true}"#);
        assert_eq!((both.state, both.clear), (ActState::Failed, false));
        let all = activity(r#"{"type":"activity","id":"a","done":true,"fail":true,"clear":true}"#);
        assert_eq!((all.state, all.clear), (ActState::Failed, true));
        let done_clear = activity(r#"{"type":"activity","id":"a","done":true,"clear":true}"#);
        assert_eq!((done_clear.state, done_clear.clear), (ActState::Done, true));
        let fail_clear = activity(r#"{"type":"activity","id":"a","fail":true,"clear":true}"#);
        assert_eq!((fail_clear.state, fail_clear.clear), (ActState::Failed, true));
        let clear_only = activity(r#"{"type":"activity","id":"a","clear":true}"#);
        assert_eq!((clear_only.state, clear_only.clear), (ActState::Running, true));
    }

    #[test]
    fn handle_line_dispatches_and_formats_replies() {
        let bus = EventBus::new();

        let reply = handle_line(&bus, r#"{"type":"activity","id":"job","label":"Build","value":40}"#);
        assert_eq!(reply, "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        match &events[0] {
            AppEvent::Activity(m) => {
                assert_eq!(m.id, "job");
                assert_eq!(m.label, "Build");
                assert_eq!(m.value, Some(40));
                assert_eq!(m.state, ActState::Running);
            }
            other => panic!("expected activity event, got {other:?}"),
        }

        let reply = handle_line(&bus, r#"{"type":"notify","title":"Halo","body":"Dunia"}"#);
        assert_eq!(reply, "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        match &events[0] {
            AppEvent::Popup(p) => {
                assert_eq!(p.kind, "notify");
                assert_eq!(p.title, "Halo");
                assert_eq!(p.subtitle, "Dunia");
                assert_eq!(p.level, None);
                assert_eq!(p.state, "info");
            }
            other => panic!("expected popup event, got {other:?}"),
        }

        assert_eq!(handle_line(&bus, "  {\"type\":\"activity\",\"id\":\"a\"}  "), "ok\n");
        assert_eq!(bus.drain().len(), 1);

        let invalid = handle_line(&bus, "not json");
        assert!(invalid.starts_with("error: invalid json:"), "{invalid}");
        assert!(invalid.ends_with('\n'));
        assert_eq!(handle_line(&bus, r#"{"type":"activity","id":""}"#), "error: id is required\n");
        assert_eq!(handle_line(&bus, r#"{"type":"notify","title":" "}"#), "error: title is required\n");
        assert_eq!(
            handle_line(&bus, r#"{"type":"activity","id":"a","value":101}"#),
            "error: value must be 0-100\n"
        );
        let multi_line_err = handle_line(&bus, "{\n\"type\":\"nope\"\n}");
        assert!(multi_line_err.starts_with("error: "));
        assert!(multi_line_err.ends_with('\n'));
        assert_eq!(multi_line_err.matches('\n').count(), 1);
        assert!(bus.drain().is_empty(), "errors must not emit events");
    }

    #[test]
    fn max_line_boundary_parses_and_dispatches() {
        assert_eq!(MAX_LINE, 4096);

        let head = r#"{"type":"notify","title":"t","body":""#;
        let tail = r#""}"#;
        let pad_len = MAX_LINE - head.len() - tail.len();
        let line = format!("{head}{}{tail}", "a".repeat(pad_len));
        assert_eq!(line.len(), MAX_LINE);

        let bus = EventBus::new();
        assert_eq!(handle_line(&bus, &line), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        match &events[0] {
            AppEvent::Popup(p) => {
                assert_eq!(p.title, "t");
                assert_eq!(p.subtitle.len(), pad_len);
            }
            other => panic!("expected popup event, got {other:?}"),
        }
    }

    #[test]
    fn timer_message_parses_and_validates() {
        use crate::services::activities::MAX_TIMER_LABEL_CHARS;

        assert_eq!(
            parse_line(r#"{"type":"timer","seconds":300,"label":"Tea"}"#).unwrap(),
            ApiMsg::Timer { seconds: 300, label: Some("Tea".into()) }
        );
        assert_eq!(
            parse_line(r#"{"type":"timer","seconds":1}"#).unwrap(),
            ApiMsg::Timer { seconds: 1, label: None }
        );
        assert_eq!(
            parse_line(r#"{"type":"timer","seconds":86400,"label":"  Tea  "}"#).unwrap(),
            ApiMsg::Timer { seconds: 86_400, label: Some("Tea".into()) }
        );
        let max_label = "a".repeat(MAX_TIMER_LABEL_CHARS);
        assert_eq!(
            parse_line(&format!(r#"{{"type":"timer","seconds":60,"label":"{max_label}"}}"#))
                .unwrap(),
            ApiMsg::Timer { seconds: 60, label: Some(max_label) }
        );
        let too_long = "a".repeat(MAX_TIMER_LABEL_CHARS + 1);
        assert_eq!(
            parse_line(&format!(r#"{{"type":"timer","seconds":60,"label":"{too_long}"}}"#))
                .unwrap_err(),
            "label must be at most 80 characters"
        );
        assert_eq!(
            parse_line(r#"{"type":"timer","seconds":60,"label":""}"#).unwrap_err(),
            "label must not be empty"
        );
        assert_eq!(
            parse_line(r#"{"type":"timer","seconds":60,"label":"   "}"#).unwrap_err(),
            "label must not be empty"
        );
        for bad in ["0", "-1", "86401"] {
            assert_eq!(
                parse_line(&format!(r#"{{"type":"timer","seconds":{bad}}}"#)).unwrap_err(),
                "seconds must be 1-86400",
                "{bad}"
            );
        }
        for bad in [
            r#"{"type":"timer"}"#,
            r#"{"type":"timer","seconds":"300"}"#,
            r#"{"type":"timer","seconds":1.5}"#,
            r#"{"type":"timer","seconds":300,"label":123}"#,
        ] {
            let err = parse_line(bad).unwrap_err();
            assert!(err.starts_with("invalid json:"), "{bad} -> {err}");
        }
    }

    #[test]
    fn page_message_parses_and_validates() {
        assert_eq!(
            parse_line(r#"{"type":"page","direction":"next"}"#).unwrap(),
            ApiMsg::Page(PageTarget::Next)
        );
        assert_eq!(
            parse_line(r#"{"type":"page","direction":"prev"}"#).unwrap(),
            ApiMsg::Page(PageTarget::Prev)
        );
        assert_eq!(
            parse_line(r#"{"type":"page","direction":"NEXT"}"#).unwrap(),
            ApiMsg::Page(PageTarget::Next)
        );
        assert_eq!(
            parse_line(r#"{"type":"page","name":"music"}"#).unwrap(),
            ApiMsg::Page(PageTarget::Named("music".into()))
        );
        assert_eq!(
            parse_line(r#"{"type":"page","name":"Music"}"#).unwrap(),
            ApiMsg::Page(PageTarget::Named("music".into()))
        );
        for name in crate::services::store::DEFAULT_PAGE_ORDER {
            assert_eq!(
                parse_line(&format!(r#"{{"type":"page","name":"{name}"}}"#)).unwrap(),
                ApiMsg::Page(PageTarget::Named(name.to_string())),
                "{name}"
            );
        }
        assert_eq!(
            parse_line(r#"{"type":"page","name":"nope"}"#).unwrap_err(),
            "unknown page: nope"
        );
        assert_eq!(
            parse_line(r#"{"type":"page","name":""}"#).unwrap_err(),
            "page name is required"
        );
        assert_eq!(
            parse_line(r#"{"type":"page","direction":"up"}"#).unwrap_err(),
            "direction must be next or prev"
        );
        assert_eq!(
            parse_line(r#"{"type":"page","direction":""}"#).unwrap_err(),
            "direction must be next or prev"
        );
        assert_eq!(
            parse_line(r#"{"type":"page"}"#).unwrap_err(),
            "page requires direction or name"
        );
        assert_eq!(
            parse_line(r#"{"type":"page","direction":"next","name":"music"}"#).unwrap_err(),
            "page accepts either direction or name, not both"
        );
        for bad in [
            r#"{"type":"page","direction":1}"#,
            r#"{"type":"page","name":true}"#,
        ] {
            let err = parse_line(bad).unwrap_err();
            assert!(err.starts_with("invalid json:"), "{bad} -> {err}");
        }
    }

    #[test]
    fn settings_message_parses_and_validates() {
        use crate::services::activities::SETTINGS_SECTIONS;

        assert_eq!(
            parse_line(r#"{"type":"settings"}"#).unwrap(),
            ApiMsg::Settings { section: "General".into() }
        );
        assert_eq!(
            parse_line(r#"{"type":"settings","section":"notch"}"#).unwrap(),
            ApiMsg::Settings { section: "Notch".into() }
        );
        assert_eq!(
            parse_line(r#"{"type":"settings","section":"PRODUCTIVITY"}"#).unwrap(),
            ApiMsg::Settings { section: "Productivity".into() }
        );
        for section in SETTINGS_SECTIONS {
            assert_eq!(
                parse_line(&format!(r#"{{"type":"settings","section":"{section}"}}"#)).unwrap(),
                ApiMsg::Settings { section: section.to_string() },
                "{section}"
            );
        }
        assert_eq!(
            parse_line(r#"{"type":"settings","section":"nope"}"#).unwrap_err(),
            "unknown settings section: nope"
        );
        assert_eq!(
            parse_line(r#"{"type":"settings","section":""}"#).unwrap_err(),
            "section must not be empty"
        );
        assert_eq!(
            parse_line(r#"{"type":"settings","section":"   "}"#).unwrap_err(),
            "section must not be empty"
        );
        let err = parse_line(r#"{"type":"settings","section":123}"#).unwrap_err();
        assert!(err.starts_with("invalid json:"), "{err}");
    }

    #[test]
    fn ping_replies_with_version_without_events() {
        assert_eq!(parse_line(r#"{"type":"ping"}"#).unwrap(), ApiMsg::Ping);
        let bus = EventBus::new();
        let reply = handle_line(&bus, r#"{"type":"ping"}"#);
        assert_eq!(
            reply,
            format!("{{\"ok\":true,\"version\":\"{}\"}}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(reply.ends_with('\n'));
        assert_eq!(reply.matches('\n').count(), 1);
        assert!(bus.drain().is_empty());
    }

    #[test]
    fn handle_line_dispatches_new_messages() {
        let bus = EventBus::new();

        assert_eq!(
            handle_line(&bus, r#"{"type":"timer","seconds":300,"label":"Tea"}"#),
            "ok\n"
        );
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            AppEvent::StartTimer { label: Some(l), seconds: 300 } if l == "Tea"
        ));

        assert_eq!(handle_line(&bus, r#"{"type":"page","direction":"next"}"#), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], AppEvent::PageNav { direction } if direction == "next"));

        assert_eq!(handle_line(&bus, r#"{"type":"page","direction":"prev"}"#), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], AppEvent::PageNav { direction } if direction == "prev"));

        assert_eq!(handle_line(&bus, r#"{"type":"page","name":"Music"}"#), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], AppEvent::PageNavTo { name } if name == "music"));

        assert_eq!(handle_line(&bus, r#"{"type":"settings","section":"notch"}"#), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], AppEvent::OpenSettingsAtSection(s) if s == "Notch"));

        assert_eq!(handle_line(&bus, r#"{"type":"settings"}"#), "ok\n");
        let events = bus.drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], AppEvent::OpenSettingsAtSection(s) if s == "General"));

        for bad in [
            r#"{"type":"timer","seconds":0}"#,
            r#"{"type":"page","name":"nope"}"#,
            r#"{"type":"settings","section":"nope"}"#,
            r#"{"type":"nope"}"#,
        ] {
            let reply = handle_line(&bus, bad);
            assert!(reply.starts_with("error: "), "{bad} -> {reply}");
            assert!(reply.ends_with('\n'));
            assert_eq!(reply.matches('\n').count(), 1);
        }
        assert!(bus.drain().is_empty(), "errors must not emit events");
    }
}
