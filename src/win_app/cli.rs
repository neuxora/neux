use super::*;

fn send_copy_data(tag: usize, json: &[u8]) -> Result<(), String> {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_COPYDATA};
    unsafe {
        let hwnd = FindWindowW(w!("NeuxOverlayWindow"), None)
            .map_err(|_| "Neux is not running".to_string())?;
        let cds = COPYDATASTRUCT {
            dwData: tag,
            cbData: json.len() as u32,
            lpData: json.as_ptr() as *mut _,
        };
        SendMessageW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize));
    }
    Ok(())
}

/// CLI client: deliver an activity update to the running overlay window.
pub fn send_activity(m: crate::services::activities::ActivityMsg) -> Result<(), String> {
    let json = serde_json::to_vec(&m).map_err(|e| e.to_string())?;
    send_copy_data(crate::services::activities::COPYDATA_TAG, &json)
}

/// CLI client: deliver a parsed command to the running overlay window.
pub fn send_cli_command(cmd: crate::services::activities::CliCommand) -> Result<(), String> {
    match cmd {
        crate::services::activities::CliCommand::Activity(m) => send_activity(m),
        other => {
            let payload = other
                .to_payload()
                .ok_or_else(|| "unsupported command".to_string())?;
            let json = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
            send_copy_data(crate::services::activities::COPYDATA_CMD_TAG, &json)
        }
    }
}
