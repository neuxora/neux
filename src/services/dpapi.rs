use std::fs;
use std::path::{Path, PathBuf};

use crate::services::store::app_data_dir;

/// Path to the DPAPI-encrypted BYOK AI key file (`%APPDATA%\Neux\ai.key.bin`).
pub fn ai_key_path() -> PathBuf {
    app_data_dir().join("ai.key.bin")
}

/// Path to the DPAPI-encrypted OpenAI-compatible API key file (`%APPDATA%\Neux\ai.openai.key.bin`).
pub fn openai_key_path() -> PathBuf {
    app_data_dir().join("ai.openai.key.bin")
}

/// Encrypt raw bytes using Windows DPAPI (`CryptProtectData`, current-user scope).
#[cfg(windows)]
pub fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if plain.is_empty() {
        return Ok(Vec::new());
    }

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let desc: Vec<u16> = "Neux Gemini API Key\0".encode_utf16().collect();

    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR(desc.as_ptr()),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;

        if out_blob.pbData.is_null() || out_blob.cbData == 0 {
            return Err("CryptProtectData returned empty buffer".to_string());
        }

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encrypted = slice.to_vec();
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut core::ffi::c_void));
        Ok(encrypted)
    }
}

/// Decrypt bytes previously protected by `protect_bytes` (`CryptUnprotectData`).
#[cfg(windows)]
pub fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if cipher.is_empty() {
        return Ok(Vec::new());
    }

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptUnprotectData failed: {e}"))?;

        if out_blob.pbData.is_null() {
            return Err("CryptUnprotectData returned null buffer".to_string());
        }

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let decrypted = slice.to_vec();
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut core::ffi::c_void));
        Ok(decrypted)
    }
}

#[cfg(not(windows))]
pub fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, String> {
    Ok(plain.to_vec())
}

#[cfg(not(windows))]
pub fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, String> {
    Ok(cipher.to_vec())
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
    }
    let tmp = path.with_extension("bin.tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("write tmp key failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)
                .map_err(|e| format!("rename key failed: {e} (orig: {err})"))?;
        } else {
            return Err(format!("rename key failed: {err}"));
        }
    }
    Ok(())
}

/// Save API key encrypted with DPAPI. An empty/whitespace key clears the stored file.
pub fn save_key_at(path: &Path, key: &str) -> Result<bool, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        clear_key_at(path)?;
        return Ok(false);
    }
    let encrypted = protect_bytes(trimmed.as_bytes())?;
    write_bytes_atomic(path, &encrypted)?;
    Ok(true)
}

pub fn load_key_at(path: &Path) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let cipher = fs::read(path).map_err(|e| format!("read key file failed: {e}"))?;
    if cipher.is_empty() {
        return Ok(None);
    }
    let plain = unprotect_bytes(&cipher)?;
    let key = String::from_utf8(plain).map_err(|e| format!("invalid utf8 in key: {e}"))?;
    let trimmed = key.trim().to_string();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed))
    }
}

pub fn has_key_at(path: &Path) -> bool {
    path.exists()
        && fs::metadata(path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
}

pub fn clear_key_at(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_file(path).map_err(|e| format!("remove key file failed: {e}"))?;
    }
    Ok(())
}

pub fn save_ai_key(key: &str) -> Result<bool, String> {
    save_key_at(&ai_key_path(), key)
}

pub fn load_ai_key() -> Result<Option<String>, String> {
    load_key_at(&ai_key_path())
}

pub fn has_ai_key() -> bool {
    has_key_at(&ai_key_path())
}

pub fn clear_ai_key() -> Result<(), String> {
    clear_key_at(&ai_key_path())
}

pub fn save_openai_key(key: &str) -> Result<bool, String> {
    save_key_at(&openai_key_path(), key)
}

pub fn load_openai_key() -> Result<Option<String>, String> {
    load_key_at(&openai_key_path())
}

pub fn has_openai_key() -> bool {
    has_key_at(&openai_key_path())
}

pub fn clear_openai_key() -> Result<(), String> {
    clear_key_at(&openai_key_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_and_not_plaintext() {
        let path = std::env::temp_dir().join(format!(
            "neux_dpapi_test_{}.bin",
            std::process::id()
        ));
        let _ = clear_key_at(&path);

        let secret = "AIzaSyTestSecretKey_Neux_12345";
        assert!(!has_key_at(&path));
        assert!(save_key_at(&path, secret).unwrap());
        assert!(has_key_at(&path));

        // On Windows, verify the file on disk does not contain plaintext.
        #[cfg(windows)]
        {
            let raw = fs::read(&path).unwrap();
            let raw_str = String::from_utf8_lossy(&raw);
            assert!(!raw_str.contains(secret));
        }

        let loaded = load_key_at(&path).unwrap();
        assert_eq!(loaded.as_deref(), Some(secret));

        clear_key_at(&path).unwrap();
        assert!(!has_key_at(&path));
    }

    #[test]
    fn openai_key_file_is_separate_from_gemini_key() {
        let gemini = ai_key_path();
        let openai = openai_key_path();
        assert_eq!(gemini.file_name().unwrap(), "ai.key.bin");
        assert_eq!(openai.file_name().unwrap(), "ai.openai.key.bin");
        assert_ne!(gemini, openai);
    }
}
