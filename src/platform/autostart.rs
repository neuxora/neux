//! Pure Win32 Registry autostart (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Neux`).

#[cfg(windows)]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "Neux";
#[cfg(windows)]
const LEGACY_VALUE_NAME: &str = "XarrIsland";

/// Query whether Neux is currently registered to start with Windows.
pub fn is_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        };

        let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(std::iter::once(0)).collect();
        let name: Vec<u16> = VALUE_NAME.encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
            .is_err()
            {
                return false;
            }
            let mut data_size = 0u32;
            let exists = RegQueryValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                None,
                None,
                None,
                Some(&mut data_size),
            )
            .is_ok()
                && data_size > 2;
            let _ = RegCloseKey(hkey);
            exists
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Enable or disable Neux startup in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
/// Also cleans up the legacy `"XarrIsland"` registry value if present.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_SET_VALUE, REG_SZ,
        };

        let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(std::iter::once(0)).collect();
        let name: Vec<u16> = VALUE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let legacy_name: Vec<u16> = LEGACY_VALUE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let mut hkey = HKEY::default();
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
            .ok()
            .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;

            // Always remove the legacy XarrIsland Run entry when toggling autostart.
            let _ = RegDeleteValueW(hkey, PCWSTR(legacy_name.as_ptr()));

            let res = if enabled {
                let exe = std::env::current_exe()
                    .map_err(|e| format!("current_exe failed: {e}"))?;
                let quoted = format!("\"{}\"", exe.to_string_lossy());
                let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes))
                    .ok()
                    .map_err(|e| format!("RegSetValueExW failed: {e}"))
            } else {
                // Ignore ERROR_FILE_NOT_FOUND when deleting a non-existent value.
                let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
                Ok(())
            };

            let _ = RegCloseKey(hkey);
            res
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
    }
}
