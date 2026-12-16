//! Embedded Apple iOS 26 / macOS Tahoe Liquid Glass squircle icon loader and cache.
//!
//! Embeds 21 4x-supersampled (512->128px) transparent RGBA PNG icons via `include_bytes!`
//! and lazily decodes them on demand via Windows Imaging Component (WIC) into premultiplied
//! BGRA8 (`GUID_WICPixelFormat32bppPBGRA`) ready for `UiRenderer::upload_texture_bgra`.

use std::collections::HashMap;
use std::sync::Arc;

/// Dedicated high-bit texture ID namespace (`"IOS\0"` prefix) so embedded iOS icons
/// never collide with app icons, text bitmaps, or SF-Symbol icons in `UiRenderer`.
pub const IOS_ICON_TEX_NAMESPACE: u64 = 0x494F_5300_0000_0000;

/// Expected width and height (in pixels) of every embedded iOS 26 icon PNG.
pub const IOS_ICON_SIZE_PX: u32 = 128;

/// Complete set of 21 embedded Apple iOS 26 / macOS Tahoe glossy squircle icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum IosIconKind {
    Launchpad = 0,
    Spotlight = 1,
    ControlCenter = 2,
    Media = 3,
    Shelf = 4,
    Workspaces = 5,
    AskNeux = 6,
    WeatherSun = 7,
    WeatherPartly = 8,
    WeatherCloud = 9,
    WeatherRain = 10,
    WeatherStorm = 11,
    WeatherSnow = 12,
    Prayer = 13,
    Clipboard = 14,
    SysPulse = 15,
    Games = 16,
    Dev = 17,
    Revenue = 18,
    Social = 19,
    Automations = 20,
}

/// Ordered slice of all 21 `IosIconKind` variants.
pub const ALL_IOS_ICONS: &[IosIconKind] = &[
    IosIconKind::Launchpad,
    IosIconKind::Spotlight,
    IosIconKind::ControlCenter,
    IosIconKind::Media,
    IosIconKind::Shelf,
    IosIconKind::Workspaces,
    IosIconKind::AskNeux,
    IosIconKind::WeatherSun,
    IosIconKind::WeatherPartly,
    IosIconKind::WeatherCloud,
    IosIconKind::WeatherRain,
    IosIconKind::WeatherStorm,
    IosIconKind::WeatherSnow,
    IosIconKind::Prayer,
    IosIconKind::Clipboard,
    IosIconKind::SysPulse,
    IosIconKind::Games,
    IosIconKind::Dev,
    IosIconKind::Revenue,
    IosIconKind::Social,
    IosIconKind::Automations,
];

impl IosIconKind {
    /// Deterministic texture ID in [`IOS_ICON_TEX_NAMESPACE`] for this icon.
    pub const fn tex_id(self) -> u64 {
        IOS_ICON_TEX_NAMESPACE | ((self as u64) + 1)
    }

    /// Embedded raw PNG bytes (`128x128` RGBA transparent squircle).
    pub const fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::Launchpad => include_bytes!("../assets/icons/launchpad.png"),
            Self::Spotlight => include_bytes!("../assets/icons/spotlight.png"),
            Self::ControlCenter => include_bytes!("../assets/icons/control_center.png"),
            Self::Media => include_bytes!("../assets/icons/media.png"),
            Self::Shelf => include_bytes!("../assets/icons/shelf.png"),
            Self::Workspaces => include_bytes!("../assets/icons/workspaces.png"),
            Self::AskNeux => include_bytes!("../assets/icons/ask_neux.png"),
            Self::WeatherSun => include_bytes!("../assets/icons/weather_sun.png"),
            Self::WeatherPartly => include_bytes!("../assets/icons/weather_partly.png"),
            Self::WeatherCloud => include_bytes!("../assets/icons/weather_cloud.png"),
            Self::WeatherRain => include_bytes!("../assets/icons/weather_rain.png"),
            Self::WeatherStorm => include_bytes!("../assets/icons/weather_storm.png"),
            Self::WeatherSnow => include_bytes!("../assets/icons/weather_snow.png"),
            Self::Prayer => include_bytes!("../assets/icons/prayer.png"),
            Self::Clipboard => include_bytes!("../assets/icons/clipboard.png"),
            Self::SysPulse => include_bytes!("../assets/icons/sys_pulse.png"),
            Self::Games => include_bytes!("../assets/icons/games.png"),
            Self::Dev => include_bytes!("../assets/icons/dev.png"),
            Self::Revenue => include_bytes!("../assets/icons/revenue.png"),
            Self::Social => include_bytes!("../assets/icons/social.png"),
            Self::Automations => include_bytes!("../assets/icons/automations.png"),
        }
    }
}

/// Decoded premultiplied BGRA8 bitmap ready for `UiRenderer::upload_texture_bgra`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IosIconBitmap {
    pub tex_id: u64,
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA8 pixels (`width * height * 4` bytes).
    pub pixels_bgra: Vec<u8>,
}

/// Lazy WIC decoder and in-memory cache for embedded iOS 26 / macOS Tahoe icons.
#[derive(Debug, Default)]
pub struct IosIconCache {
    cache: HashMap<IosIconKind, Arc<IosIconBitmap>>,
}

impl IosIconCache {
    /// Create a new empty icon cache (zero upfront decoding cost).
    pub fn new() -> Self {
        Self {
            cache: HashMap::with_capacity(ALL_IOS_ICONS.len()),
        }
    }

    /// Return the decoded premultiplied BGRA8 bitmap for `kind`, lazily decoding
    /// its embedded PNG via WIC on first request and caching the `Arc<IosIconBitmap>`.
    pub fn get(&mut self, kind: IosIconKind) -> Option<Arc<IosIconBitmap>> {
        if let Some(existing) = self.cache.get(&kind) {
            return Some(Arc::clone(existing));
        }

        let (width, height, pixels_bgra) = platform::decode_png_premultiplied_bgra(kind.png_bytes())?;
        let bitmap = Arc::new(IosIconBitmap {
            tex_id: kind.tex_id(),
            width,
            height,
            pixels_bgra,
        });
        self.cache.insert(kind, Arc::clone(&bitmap));
        Some(bitmap)
    }

    /// Number of icons currently decoded and cached.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Returns `true` if no icons have been decoded yet.
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Evict all cached bitmaps.
    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICStream,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };

    /// Decode an in-memory PNG slice into `(width, height, premultiplied_bgra8)` via WIC.
    pub fn decode_png_premultiplied_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        unsafe {
            // Ensure COM is initialized on the calling thread; ignore RPC_E_CHANGED_MODE
            // if the thread is already initialized as STA (e.g. Win32 UI thread).
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let stream: IWICStream = factory.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;

            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;

            let converter = factory.CreateFormatConverter().ok()?;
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

            let mut width = 0u32;
            let mut height = 0u32;
            converter.GetSize(&mut width, &mut height).ok()?;
            if width == 0 || height == 0 {
                return None;
            }

            let stride = width.checked_mul(4)?;
            let byte_len = (stride as usize).checked_mul(height as usize)?;
            let mut pixels = vec![0u8; byte_len];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut pixels)
                .ok()?;

            Some((width, height, pixels))
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn decode_png_premultiplied_bgra(_bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_ios_icons_decode_to_128x128_premultiplied_bgra() {
        const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
        assert_eq!(ALL_IOS_ICONS.len(), 21);

        let mut cache = IosIconCache::new();
        assert!(cache.is_empty());

        let mut seen_tex_ids = HashSet::with_capacity(ALL_IOS_ICONS.len());
        for &kind in ALL_IOS_ICONS {
            assert!(
                kind.png_bytes().starts_with(PNG_SIG),
                "{kind:?} embedded bytes missing PNG header"
            );

            let bmp = cache
                .get(kind)
                .unwrap_or_else(|| panic!("WIC failed to decode {kind:?}"));
            assert_eq!(bmp.width, IOS_ICON_SIZE_PX, "{kind:?} width");
            assert_eq!(bmp.height, IOS_ICON_SIZE_PX, "{kind:?} height");
            assert_eq!(
                bmp.pixels_bgra.len(),
                (IOS_ICON_SIZE_PX * IOS_ICON_SIZE_PX * 4) as usize,
                "{kind:?} buffer size"
            );
            assert_eq!(
                bmp.tex_id & 0xFFFF_FF00_0000_0000,
                IOS_ICON_TEX_NAMESPACE,
                "{kind:?} tex_id namespace"
            );
            assert!(
                seen_tex_ids.insert(bmp.tex_id),
                "duplicate tex_id for {kind:?}"
            );

            // Verify premultiplied BGRA8 invariant on every pixel.
            for px in bmp.pixels_bgra.chunks_exact(4) {
                let a = px[3];
                assert!(
                    px[0] <= a && px[1] <= a && px[2] <= a,
                    "{kind:?} pixel {px:?} violates premultiplied BGRA invariant"
                );
            }

            // Corner (0, 0) must be transparent (6px squircle margin); center must be opaque.
            assert_eq!(bmp.pixels_bgra[3], 0, "{kind:?} top-left corner not transparent");
            let center_idx = (((IOS_ICON_SIZE_PX / 2) * IOS_ICON_SIZE_PX + (IOS_ICON_SIZE_PX / 2))
                * 4) as usize;
            assert!(
                bmp.pixels_bgra[center_idx + 3] >= 200,
                "{kind:?} center alpha too low: {}",
                bmp.pixels_bgra[center_idx + 3]
            );

            // Second lookup must return the exact cached Arc.
            let cached = cache.get(kind).expect("cached lookup succeeds");
            assert!(Arc::ptr_eq(&bmp, &cached));
        }

        assert_eq!(cache.len(), 21);
    }
}
