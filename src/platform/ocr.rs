use serde::{Deserialize, Serialize};
use crate::platform::events::{AppEvent, EventBus};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartOcrResult {
    pub text: String,
    pub ok: bool,
    pub copied_to_clipboard: bool,
    pub char_count: usize,
    pub error: Option<String>,
}

/// Launch Windows Snipping overlay (`ms-screenclip:`), wait for clipboard bitmap update
/// (bounded timeout, non-blocking async task), run offline WinRT OCR, copy result to
/// clipboard, and emit `AppEvent::OcrResult`.
pub async fn run_smart_ocr_capture(bus: EventBus) -> Result<SmartOcrResult, String> {
    let result = tokio::task::spawn_blocking(run_smart_ocr_blocking)
        .await
        .map_err(|e| format!("ocr task join failed: {e}"))?;

    bus.emit(AppEvent::OcrResult(result.clone()));
    Ok(result)
}

#[cfg(windows)]
fn run_smart_ocr_blocking() -> SmartOcrResult {
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let initial_seq = unsafe { GetClipboardSequenceNumber() };

    // Launch Windows Snipping overlay (`ms-screenclip:`).
    let uri: Vec<u16> = "ms-screenclip:\0".encode_utf16().collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let launch_res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(uri.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (launch_res.0 as isize) <= 32 {
        return SmartOcrResult {
            text: String::new(),
            ok: false,
            copied_to_clipboard: false,
            char_count: 0,
            error: Some("Failed to launch Windows Screen Snipping (ms-screenclip:)".to_string()),
        };
    }

    // Poll clipboard sequence number for up to 30 seconds for a captured bitmap.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut captured_bgra: Option<(Vec<u8>, i32, i32)> = None;

    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(150));
        let cur_seq = unsafe { GetClipboardSequenceNumber() };
        if cur_seq != initial_seq {
            // Give Snipping Tool a brief moment to finish writing DIB data.
            thread::sleep(Duration::from_millis(100));
            if let Some(img) = read_clipboard_dib_as_bgra() {
                captured_bgra = Some(img);
                break;
            }
        }
    }

    let Some((bgra_bytes, width, height)) = captured_bgra else {
        return SmartOcrResult {
            text: String::new(),
            ok: false,
            copied_to_clipboard: false,
            char_count: 0,
            error: Some("Screen capture timed out or no image was copied.".to_string()),
        };
    };

    ocr_bgra_to_result(&bgra_bytes, width, height)
}

/// Run WinRT OCR on a BGRA bitmap and copy any recognized text to the clipboard.
#[cfg(windows)]
pub fn ocr_bgra_to_result(bgra_bytes: &[u8], width: i32, height: i32) -> SmartOcrResult {
    match run_winrt_ocr(bgra_bytes, width, height) {
        Ok(text) => {
            let trimmed = text.trim().to_string();
            let copied = if !trimmed.is_empty() {
                crate::platform::clipboard::set_clipboard_unicode_text(&trimmed).is_ok()
            } else {
                false
            };
            let char_count = trimmed.chars().count();
            let ok = !trimmed.is_empty();
            let error = if !ok {
                Some("No text recognized in captured region.".to_string())
            } else {
                None
            };
            SmartOcrResult {
                text: trimmed,
                ok,
                copied_to_clipboard: copied,
                char_count,
                error,
            }
        }
        Err(err) => SmartOcrResult {
            text: String::new(),
            ok: false,
            copied_to_clipboard: false,
            char_count: 0,
            error: Some(err),
        },
    }
}

#[cfg(windows)]
pub fn read_clipboard_dib_as_bgra()-> Option<(Vec<u8>, i32, i32)> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_DIB;

    unsafe {
        if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }

        let result = (|| -> Option<(Vec<u8>, i32, i32)> {
            let handle = GetClipboardData(CF_DIB.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let total_size = GlobalSize(hglobal);
            if total_size < std::mem::size_of::<BITMAPINFOHEADER>() {
                return None;
            }
            let ptr = GlobalLock(hglobal) as *const u8;
            if ptr.is_null() {
                return None;
            }

            let converted = (|| -> Option<(Vec<u8>, i32, i32)> {
                let bytes = std::slice::from_raw_parts(ptr, total_size);
                let header = std::ptr::read_unaligned(bytes.as_ptr() as *const BITMAPINFOHEADER);
                let width = header.biWidth;
                let height_signed = header.biHeight;
                let height = height_signed.abs();
                let bpp = header.biBitCount;

                if width <= 0 || height <= 0 || (bpp != 24 && bpp != 32) {
                    return None;
                }

                let header_size = header.biSize as usize;
                // BI_BITFIELDS (3) in BITMAPINFOHEADER (40 bytes) has 12 extra bytes of color masks.
                let extra_masks = if header.biCompression == 3 && header_size == 40 {
                    12
                } else {
                    0
                };
                let color_table = (header.biClrUsed as usize) * 4;
                let pixel_offset = header_size + extra_masks + color_table;
                if pixel_offset >= bytes.len() {
                    return None;
                }

                let src = &bytes[pixel_offset..];
                let bytes_per_pixel = (bpp / 8) as usize;
                let row_stride = ((width as usize * bytes_per_pixel) + 3) & !3;
                if row_stride * (height as usize) > src.len() {
                    return None;
                }

                let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
                let top_down = height_signed < 0;

                for y in 0..(height as usize) {
                    let src_y = if top_down { y } else { (height as usize) - 1 - y };
                    let src_row = &src[src_y * row_stride..src_y * row_stride + (width as usize) * bytes_per_pixel];
                    let dst_row = &mut bgra[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];

                    if bytes_per_pixel == 4 {
                        for x in 0..(width as usize) {
                            dst_row[x * 4] = src_row[x * 4];
                            dst_row[x * 4 + 1] = src_row[x * 4 + 1];
                            dst_row[x * 4 + 2] = src_row[x * 4 + 2];
                            dst_row[x * 4 + 3] = 255;
                        }
                    } else {
                        for x in 0..(width as usize) {
                            dst_row[x * 4] = src_row[x * 3];
                            dst_row[x * 4 + 1] = src_row[x * 3 + 1];
                            dst_row[x * 4 + 2] = src_row[x * 3 + 2];
                            dst_row[x * 4 + 3] = 255;
                        }
                    }
                }

                Some((bgra, width, height))
            })();

            let _ = GlobalUnlock(hglobal);
            converted
        })();

        let _ = CloseClipboard();
        result
    }
}

#[cfg(windows)]
fn run_winrt_ocr(bgra_bytes: &[u8], width: i32, height: i32) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let writer = DataWriter::new().map_err(|e| format!("DataWriter::new failed: {e}"))?;
    writer
        .WriteBytes(bgra_bytes)
        .map_err(|e| format!("DataWriter::WriteBytes failed: {e}"))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| format!("DataWriter::DetachBuffer failed: {e}"))?;

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width,
        height,
    )
    .map_err(|e| format!("SoftwareBitmap::CreateCopyFromBuffer failed: {e}"))?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("WinRT OcrEngine unavailable: {e}"))?;

    let ocr_result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("OcrEngine::RecognizeAsync failed: {e}"))?
        .get()
        .map_err(|e| format!("OcrEngine::RecognizeAsync wait failed: {e}"))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| format!("OcrResult::Lines failed: {e}"))?;
    let count = lines.Size().unwrap_or(0);
    let mut out_lines = Vec::with_capacity(count as usize);
    for idx in 0..count {
        if let Ok(line) = lines.GetAt(idx) {
            if let Ok(text) = line.Text() {
                out_lines.push(text.to_string());
            }
        }
    }

    if out_lines.is_empty() {
        let fallback = ocr_result.Text().map(|t| t.to_string()).unwrap_or_default();
        Ok(fallback)
    } else {
        Ok(out_lines.join("\n"))
    }
}

#[cfg(not(windows))]
fn run_smart_ocr_blocking() -> SmartOcrResult {
    SmartOcrResult {
        text: String::new(),
        ok: false,
        copied_to_clipboard: false,
        char_count: 0,
        error: Some("Smart OCR is only supported on Windows.".to_string()),
    }
}
