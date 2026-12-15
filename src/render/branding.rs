//! Embedded Neux branding assets (`neux.ico` and `neux-icon.png`) and Win32 / Direct2D loaders.

/// 256x256 transparent squircle Neux logo PNG (rendered in the Settings Identity Header Card).
pub const NEUX_ICON_PNG: &[u8] = include_bytes!("../../assets/branding/neux-icon.png");

/// Multi-size (16/32/48/256) PNG-compressed Neux ICO (used for tray icon and window icons).
pub const NEUX_ICO: &[u8] = include_bytes!("../../assets/branding/neux.ico");

/// Parse a Windows `.ico` buffer and return the raw image payload (PNG or DIB) whose dimension
/// best matches `target_size` (prefers exact match, then smallest entry >= `target_size`, then largest).
pub fn select_ico_entry(ico: &[u8], target_size: u16) -> Option<&[u8]> {
    if ico.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return None;
    }
    let dir_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if ico.len() < dir_end {
        return None;
    }

    let mut best: Option<(u16, &[u8])> = None;
    for i in 0..count {
        let off = 6 + i * 16;
        let w = match ico[off] {
            0 => 256u16,
            v => v as u16,
        };
        let bytes_in_res =
            u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]]) as usize;
        let img_offset =
            u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]]) as usize;
        let end = img_offset.checked_add(bytes_in_res)?;
        if bytes_in_res == 0 || end > ico.len() {
            continue;
        }
        let slice = &ico[img_offset..end];
        let take = match best {
            None => true,
            Some((bw, _)) => {
                let cur_ge = w >= target_size;
                let best_ge = bw >= target_size;
                match (cur_ge, best_ge) {
                    (true, false) => true,
                    (false, true) => false,
                    (true, true) => w < bw,
                    (false, false) => w > bw,
                }
            }
        };
        if take {
            best = Some((w, slice));
        }
    }
    best.map(|(_, s)| s)
}

/// Create a Win32 `HICON` from the embedded `neux.ico` at `size_px` (e.g. 16 for tray/small, 32 for window).
/// Falls back to `LoadIconW(IDI_APPLICATION)` if creation fails.
#[cfg(windows)]
pub fn load_app_icon(size_px: i32) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, LoadIconW, IDI_APPLICATION, LR_DEFAULTCOLOR,
    };

    let target = size_px.clamp(16, 256) as u16;
    if let Some(entry) = select_ico_entry(NEUX_ICO, target) {
        if let Ok(hicon) = unsafe {
            CreateIconFromResourceEx(
                entry,
                true,
                0x0003_0000,
                size_px,
                size_px,
                LR_DEFAULTCOLOR,
            )
        } {
            if !hicon.is_invalid() {
                return hicon;
            }
        }
    }
    unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
}

/// Decode the embedded `neux-icon.png` into a GPU `ID2D1Bitmap` via WIC.
#[cfg(windows)]
pub fn decode_neux_logo_d2d(
    ctx: &windows::Win32::Graphics::Direct2D::ID2D1DeviceContext,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap> {
    use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

    unsafe {
        let wic: IWICImagingFactory2 =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(NEUX_ICON_PNG).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        ctx.CreateBitmapFromWicBitmap(&converter, None)
            .ok()
            .map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ico_has_valid_png_entries() {
        const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
        for size in [16u16, 32, 48, 256] {
            let entry = select_ico_entry(NEUX_ICO, size)
                .unwrap_or_else(|| panic!("missing ICO entry for {size}px"));
            assert!(
                entry.starts_with(PNG_SIG),
                "ICO entry for {size}px should be PNG-compressed"
            );
        }
        assert!(NEUX_ICON_PNG.starts_with(PNG_SIG));
    }
}
