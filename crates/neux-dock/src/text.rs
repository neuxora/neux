//! DirectWrite + Direct2D/WIC premultiplied BGRA text rasterizer and LRU cache for Neux Dock.
//!
//! Unified font stack matching `src/render/fonts.rs`:
//! - `FontPreference::Geist` (default): Bundled in-memory Geist static TTFs (SIL OFL 1.1, zero disk writes)
//! - `FontPreference::SfProAuto`: Locally installed Apple SF Pro, falling back to bundled Geist
//! - `FontPreference::SegoeUi`: Windows system `Segoe UI Variable` / `Segoe UI`

use std::collections::HashMap;
use std::sync::Arc;

pub const SF_PRO_TEXT: &str = "SF Pro Text";
pub const SF_PRO_DISPLAY: &str = "SF Pro Display";
pub const SF_PRO_ROUNDED: &str = "SF Pro Rounded";
pub const GEIST_FAMILY: &str = "Geist";
pub const JAKARTA_FAMILY: &str = "Plus Jakarta Sans";
pub const SEGOE_VAR_TEXT: &str = "Segoe UI Variable Text";
pub const SEGOE_VAR_DISPLAY: &str = "Segoe UI Variable Display";
pub const SEGOE_UI: &str = "Segoe UI";

/// Default maximum number of cached rasterized text bitmaps before LRU eviction.
pub const DEFAULT_TEXT_CACHE_CAPACITY: usize = 256;

/// Dedicated high-bit texture ID namespace so text textures never collide with
/// app icons or SF-Symbol icon textures in `UiRenderer`.
const TEXT_TEX_NAMESPACE: u64 = 0x5445_5854_0000_0000;

/// Bundled static Geist weights (SIL OFL 1.1): Regular 400, Medium 500, SemiBold 600, Bold 700.
#[cfg(windows)]
const GEIST_REGULAR_TTF: &[u8] = include_bytes!("../../../assets/fonts/Geist-Regular.ttf");
#[cfg(windows)]
const GEIST_MEDIUM_TTF: &[u8] = include_bytes!("../../../assets/fonts/Geist-Medium.ttf");
#[cfg(windows)]
const GEIST_SEMIBOLD_TTF: &[u8] = include_bytes!("../../../assets/fonts/Geist-SemiBold.ttf");
#[cfg(windows)]
const GEIST_BOLD_TTF: &[u8] = include_bytes!("../../../assets/fonts/Geist-Bold.ttf");

/// Bundled static Plus Jakarta Sans weights (SIL OFL 1.1): Regular 400, Medium 500, SemiBold 600, Bold 700.
#[cfg(windows)]
const JAKARTA_REGULAR_TTF: &[u8] = include_bytes!("../../../assets/fonts/PlusJakartaSans-Regular.ttf");
#[cfg(windows)]
const JAKARTA_MEDIUM_TTF: &[u8] = include_bytes!("../../../assets/fonts/PlusJakartaSans-Medium.ttf");
#[cfg(windows)]
const JAKARTA_SEMIBOLD_TTF: &[u8] = include_bytes!("../../../assets/fonts/PlusJakartaSans-SemiBold.ttf");
#[cfg(windows)]
const JAKARTA_BOLD_TTF: &[u8] = include_bytes!("../../../assets/fonts/PlusJakartaSans-Bold.ttf");

#[cfg(windows)]
const BUNDLED_FONT_WEIGHTS: [&[u8]; 8] = [
    GEIST_REGULAR_TTF,
    GEIST_MEDIUM_TTF,
    GEIST_SEMIBOLD_TTF,
    GEIST_BOLD_TTF,
    JAKARTA_REGULAR_TTF,
    JAKARTA_MEDIUM_TTF,
    JAKARTA_SEMIBOLD_TTF,
    JAKARTA_BOLD_TTF,
];

/// User-selectable font preference matching `appearance.fontFamily`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontPreference {
    /// Default: bundled Geist static TTFs so every Windows machine renders identically.
    #[default]
    Geist,
    /// Bundled Plus Jakarta Sans static TTFs.
    PlusJakartaSans,
    /// Use locally installed Apple SF Pro if available, otherwise bundled Geist.
    SfProAuto,
    /// Windows system Segoe UI Variable / Segoe UI.
    SegoeUi,
}

impl FontPreference {
    pub fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "jakarta" | "plus_jakarta_sans" => Self::PlusJakartaSans,
            "sf_pro" => Self::SfProAuto,
            "segoe" => Self::SegoeUi,
            _ => Self::Geist,
        }
    }

    const fn hash_tag(self) -> u8 {
        match self {
            Self::Geist => 0,
            Self::PlusJakartaSans => 1,
            Self::SfProAuto => 2,
            Self::SegoeUi => 3,
        }
    }
}

/// Which font tier was resolved for the Dock text rasterizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSource {
    BundledGeist,
    BundledJakarta,
    SfPro,
    SystemFallback,
}

/// Supported Apple HIG font weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontWeight {
    #[default]
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl FontWeight {
    pub const fn dwrite_weight(self) -> i32 {
        match self {
            Self::Regular => 400,
            Self::Medium => 500,
            Self::SemiBold => 600,
            Self::Bold => 700,
        }
    }
}

/// Horizontal text alignment within the rasterized bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Styling parameters for rasterizing a single line of Dock or Popup text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// Font size in target/physical pixels.
    pub font_size: f32,
    pub weight: FontWeight,
    pub align: TextAlign,
    /// Straight RGBA color in `0.0..=1.0`.
    pub color_rgba: [f32; 4],
    /// Maximum layout width in pixels.
    pub max_width: f32,
    /// Maximum layout height in pixels.
    pub max_height: f32,
    /// Enable OpenType tabular numerals (`tnum`) for jitter-free Dock Clock / counters.
    pub tabular_figures: bool,
    /// Prefer rounded font family (`SF Pro Rounded` when available).
    pub rounded: bool,
    /// Enable character-level ellipsis (`...`) trimming when text exceeds `max_width`.
    pub ellipsis: bool,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: 13.0,
            weight: FontWeight::Medium,
            align: TextAlign::Left,
            color_rgba: [1.0, 1.0, 1.0, 0.96],
            max_width: 512.0,
            max_height: 64.0,
            tabular_figures: false,
            rounded: false,
            ellipsis: true,
        }
    }
}

impl TextStyle {
    pub fn new(font_size: f32) -> Self {
        Self {
            font_size: font_size.clamp(6.0, 256.0),
            ..Self::default()
        }
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub fn color(mut self, rgba: [f32; 4]) -> Self {
        self.color_rgba = rgba;
        self
    }

    pub fn max_size(mut self, width: f32, height: f32) -> Self {
        self.max_width = width.clamp(8.0, 2048.0);
        self.max_height = height.clamp(8.0, 512.0);
        self
    }

    pub fn tabular(mut self, enabled: bool) -> Self {
        self.tabular_figures = enabled;
        self
    }

    pub fn rounded(mut self, enabled: bool) -> Self {
        self.rounded = enabled;
        self
    }

    pub fn ellipsis(mut self, enabled: bool) -> Self {
        self.ellipsis = enabled;
        self
    }
}

/// Premultiplied BGRA8 rasterized text bitmap ready for `UiRenderer::upload_texture_bgra`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBitmap {
    pub tex_id: u64,
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA8 pixels (`width * height * 4` bytes).
    pub pixels_bgra: Vec<u8>,
}

/// Pure, platform-independent font selection plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontPlan {
    pub source: FontSource,
    pub family_text: String,
    pub family_display: String,
    pub family_rounded: String,
}

impl FontPlan {
    pub fn family_for_size(&self, size: f32, rounded: bool) -> &str {
        if rounded {
            &self.family_rounded
        } else if size >= 20.0 {
            &self.family_display
        } else {
            &self.family_text
        }
    }
}

/// Resolve the active font family names according to `pref` and available system/bundled fonts.
pub fn select_font_plan_with_pref(
    pref: FontPreference,
    has_sf_text: bool,
    has_sf_display: bool,
    has_sf_rounded: bool,
    bundled_geist_family: Option<&str>,
    bundled_jakarta_family: Option<&str>,
    has_segoe_var_text: bool,
    has_segoe_var_display: bool,
) -> FontPlan {
    if pref == FontPreference::PlusJakartaSans {
        if let Some(jakarta_family) = bundled_jakarta_family.filter(|s| !s.trim().is_empty()) {
            let fam = jakarta_family.to_string();
            return FontPlan {
                source: FontSource::BundledJakarta,
                family_text: fam.clone(),
                family_display: fam.clone(),
                family_rounded: fam,
            };
        }
    }

    if pref == FontPreference::SfProAuto && (has_sf_text || has_sf_display || has_sf_rounded) {
        let family_text = if has_sf_text {
            SF_PRO_TEXT
        } else if has_sf_display {
            SF_PRO_DISPLAY
        } else {
            SF_PRO_ROUNDED
        };
        let family_display = if has_sf_display {
            SF_PRO_DISPLAY
        } else if has_sf_text {
            SF_PRO_TEXT
        } else {
            SF_PRO_ROUNDED
        };
        let family_rounded = if has_sf_rounded {
            SF_PRO_ROUNDED
        } else {
            family_display
        };
        return FontPlan {
            source: FontSource::SfPro,
            family_text: family_text.to_string(),
            family_display: family_display.to_string(),
            family_rounded: family_rounded.to_string(),
        };
    }

    if matches!(
        pref,
        FontPreference::Geist | FontPreference::PlusJakartaSans | FontPreference::SfProAuto
    ) {
        if let Some(geist_family) = bundled_geist_family.filter(|s| !s.trim().is_empty()) {
            let fam = geist_family.to_string();
            return FontPlan {
                source: FontSource::BundledGeist,
                family_text: fam.clone(),
                family_display: fam.clone(),
                family_rounded: fam,
            };
        }
    }

    let family_text = if has_segoe_var_text {
        SEGOE_VAR_TEXT
    } else {
        SEGOE_UI
    };
    let family_display = if has_segoe_var_display {
        SEGOE_VAR_DISPLAY
    } else {
        SEGOE_UI
    };
    FontPlan {
        source: FontSource::SystemFallback,
        family_text: family_text.to_string(),
        family_display: family_display.to_string(),
        family_rounded: family_text.to_string(),
    }
}

/// Resolve the active font family names for the default `FontPreference::Geist` preference.
pub fn select_font_plan(
    has_sf_text: bool,
    has_sf_display: bool,
    has_sf_rounded: bool,
    bundled_geist_family: Option<&str>,
    has_segoe_var_text: bool,
    has_segoe_var_display: bool,
) -> FontPlan {
    select_font_plan_with_pref(
        FontPreference::Geist,
        has_sf_text,
        has_sf_display,
        has_sf_rounded,
        bundled_geist_family,
        None,
        has_segoe_var_text,
        has_segoe_var_display,
    )
}

/// Compute a deterministic, collision-resistant texture ID for `(text, style, pref)`.
pub fn content_hash_with_pref(text: &str, style: &TextStyle, pref: FontPreference) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *hash ^= b as u64;
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };

    mix(&mut h, &[pref.hash_tag()]);
    mix(&mut h, text.as_bytes());
    mix(&mut h, &[0xFF]);
    let size_q = (style.font_size.clamp(6.0, 256.0) * 4.0).round() as u32;
    mix(&mut h, &size_q.to_le_bytes());
    mix(&mut h, &(style.weight.dwrite_weight() as u16).to_le_bytes());
    let align_byte = match style.align {
        TextAlign::Left => 0u8,
        TextAlign::Center => 1u8,
        TextAlign::Right => 2u8,
    };
    mix(&mut h, &[align_byte]);
    for c in style.color_rgba {
        let q = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        mix(&mut h, &[q]);
    }
    let max_w_q = style.max_width.clamp(8.0, 2048.0).round() as u32;
    let max_h_q = style.max_height.clamp(8.0, 512.0).round() as u32;
    mix(&mut h, &max_w_q.to_le_bytes());
    mix(&mut h, &max_h_q.to_le_bytes());
    let flags = (style.tabular_figures as u8)
        | ((style.rounded as u8) << 1)
        | ((style.ellipsis as u8) << 2);
    mix(&mut h, &[flags]);

    TEXT_TEX_NAMESPACE | ((h ^ (h >> 32)) & 0x0000_0000_FFFF_FFFF)
}

/// Compute a deterministic, collision-resistant texture ID for `(text, style)`.
pub fn content_hash(text: &str, style: &TextStyle) -> u64 {
    content_hash_with_pref(text, style, FontPreference::Geist)
}

struct CacheEntry {
    bitmap: Arc<TextBitmap>,
    last_used: u64,
}

/// DirectWrite + Direct2D WIC text rasterizer with bounded LRU cache.
///
/// Steady-state frames hit the in-memory LRU cache with zero DirectWrite/WIC/D2D allocations.
pub struct TextRasterizer {
    backend: platform::TextBackend,
    preference: FontPreference,
    cache: HashMap<u64, CacheEntry>,
    max_entries: usize,
    tick: u64,
}

impl TextRasterizer {
    /// Create a new `TextRasterizer` with the default 256-entry LRU cache and `FontPreference::Geist`.
    pub fn new() -> Result<Self, String> {
        Self::with_capacity(DEFAULT_TEXT_CACHE_CAPACITY)
    }

    /// Create a new `TextRasterizer` with a custom LRU cache capacity.
    pub fn with_capacity(max_entries: usize) -> Result<Self, String> {
        let preference = FontPreference::default();
        let backend = platform::TextBackend::new(preference)?;
        Ok(Self {
            backend,
            preference,
            cache: HashMap::new(),
            max_entries: max_entries.max(16),
            tick: 0,
        })
    }

    /// Active font preference.
    pub fn font_preference(&self) -> FontPreference {
        self.preference
    }

    /// Switch font preference live. Clears the LRU text bitmap cache and returns `true`
    /// if the preference changed.
    pub fn set_font_preference(&mut self, pref: FontPreference) -> bool {
        if self.preference == pref {
            return false;
        }
        self.preference = pref;
        self.backend.set_preference(pref);
        self.cache.clear();
        true
    }

    /// Which font tier (`BundledGeist`, `SfPro`, or `SystemFallback`) is active.
    pub fn font_source(&self) -> FontSource {
        self.backend.font_source()
    }

    /// Number of currently cached text bitmaps.
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Clear all cached text bitmaps.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Measure the logical pixel dimensions `(width, height)` of `text` with `style`.
    pub fn measure(&mut self, text: &str, style: &TextStyle) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let tex_id = content_hash_with_pref(text, style, self.preference);
        if let Some(entry) = self.cache.get_mut(&tex_id) {
            self.tick = self.tick.wrapping_add(1);
            entry.last_used = self.tick;
            return (entry.bitmap.width as f32, entry.bitmap.height as f32);
        }
        self.backend.measure(text, style)
    }

    /// Whether [`Self::rasterize`] would return at once.
    pub fn is_cached(&self, text: &str, style: &TextStyle) -> bool {
        self.cache.contains_key(&content_hash_with_pref(text, style, self.preference))
    }

    /// Rasterize `text` with `style` into a cached premultiplied BGRA8 `TextBitmap`.
    ///
    /// Returns `None` for empty strings or if rasterization fails.
    pub fn rasterize(&mut self, text: &str, style: &TextStyle) -> Option<Arc<TextBitmap>> {
        if text.is_empty() {
            return None;
        }
        let tex_id = content_hash_with_pref(text, style, self.preference);
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;

        if let Some(entry) = self.cache.get_mut(&tex_id) {
            entry.last_used = now;
            return Some(Arc::clone(&entry.bitmap));
        }

        let bitmap = Arc::new(self.backend.rasterize(tex_id, text, style)?);
        self.evict_if_needed();
        self.cache.insert(
            tex_id,
            CacheEntry {
                bitmap: Arc::clone(&bitmap),
                last_used: now,
            },
        );
        Some(bitmap)
    }

    fn evict_if_needed(&mut self) {
        while self.cache.len() >= self.max_entries {
            let oldest_key = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(&k, _)| k);
            if let Some(k) = oldest_key {
                self.cache.remove(&k);
            } else {
                break;
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
        D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
        D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_LINE_JOIN_ROUND,
        D2D1_STROKE_STYLE_PROPERTIES,
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1_RENDER_TARGET_USAGE_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFactory5, IDWriteFontCollection,
        IDWriteFontCollection1, IDWriteInMemoryFontFileLoader, IDWriteTextFormat,
        IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE,
        DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL,
        DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_HIT_TEST_METRICS,
        DWRITE_LINE_METRICS, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
        DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };

    /// Strokes of a symbol drawn as an icon, in ems around its centre.
    fn symbol_strokes(c: char) -> Option<&'static [&'static [(f32, f32)]]> {
        Some(match c {
            '‹' => &[&[(0.11, -0.23), (-0.12, 0.0), (0.11, 0.23)]],
            '›' => &[&[(-0.11, -0.23), (0.12, 0.0), (-0.11, 0.23)]],
            '⌃' => &[&[(-0.23, 0.11), (0.0, -0.12), (0.23, 0.11)]],
            '×' => &[&[(-0.19, -0.19), (0.19, 0.19)], &[(0.19, -0.19), (-0.19, 0.19)]],
            '↑' => &[&[(0.0, 0.34), (0.0, -0.34)], &[(-0.25, -0.09), (0.0, -0.34), (0.25, -0.09)]],
            '↓' => &[&[(0.0, -0.34), (0.0, 0.34)], &[(-0.25, 0.09), (0.0, 0.34), (0.25, 0.09)]],
            '←' => &[&[(0.36, 0.0), (-0.36, 0.0)], &[(-0.11, -0.25), (-0.36, 0.0), (-0.11, 0.25)]],
            '→' => &[&[(-0.36, 0.0), (0.36, 0.0)], &[(0.11, -0.25), (0.36, 0.0), (0.11, 0.25)]],
            _ => return None,
        })
    }

    pub struct TextBackend {
        wic_factory: IWICImagingFactory,
        d2d_factory: ID2D1Factory,
        dwrite_factory: IDWriteFactory,
        plan: FontPlan,
        use_bundled_collection: bool,
        bundled_collection: Option<IDWriteFontCollection>,
        bundled_geist_family: Option<String>,
        bundled_jakarta_family: Option<String>,
        _loader: Option<IDWriteInMemoryFontFileLoader>,
    }

    impl TextBackend {
        pub fn new(pref: FontPreference) -> Result<Self, String> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let wic_factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("WIC factory creation failed: {e}"))?;
                let d2d_factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                        .map_err(|e| format!("D2D1 factory creation failed: {e}"))?;
                let dwrite_factory: IDWriteFactory =
                    DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                        .map_err(|e| format!("DirectWrite factory creation failed: {e}"))?;

                let (bundled_collection, loader, bundled_geist_family, bundled_jakarta_family) =
                    match load_bundled_fonts(&dwrite_factory) {
                        Ok((coll1, loader, geist_fam, jakarta_fam)) => {
                            match coll1.cast::<IDWriteFontCollection>() {
                                Ok(coll) => (Some(coll), Some(loader), geist_fam, jakarta_fam),
                                Err(_) => (None, None, None, None),
                            }
                        }
                        Err(_) => (None, None, None, None),
                    };

                let plan = resolve_fonts(
                    &dwrite_factory,
                    pref,
                    bundled_geist_family.as_deref(),
                    bundled_jakarta_family.as_deref(),
                );
                let use_bundled_collection = matches!(
                    plan.source,
                    FontSource::BundledGeist | FontSource::BundledJakarta
                );

                Ok(Self {
                    wic_factory,
                    d2d_factory,
                    dwrite_factory,
                    plan,
                    use_bundled_collection,
                    bundled_collection,
                    bundled_geist_family,
                    bundled_jakarta_family,
                    _loader: loader,
                })
            }
        }

        pub fn set_preference(&mut self, pref: FontPreference) {
            self.plan = resolve_fonts(
                &self.dwrite_factory,
                pref,
                self.bundled_geist_family.as_deref(),
                self.bundled_jakarta_family.as_deref(),
            );
            self.use_bundled_collection = matches!(
                self.plan.source,
                FontSource::BundledGeist | FontSource::BundledJakarta
            );
        }

        pub fn font_source(&self) -> FontSource {
            self.plan.source
        }

        fn create_layout(&self, text: &str, style: &TextStyle) -> Option<IDWriteTextLayout> {
            let font_size = style.font_size.clamp(6.0, 256.0);
            let max_w = style.max_width.clamp(8.0, 2048.0);
            let max_h = style.max_height.clamp(8.0, 512.0);
            let family = self.plan.family_for_size(font_size, style.rounded);
            let family_w = HSTRING::from(family);
            let locale_w = HSTRING::from("en-us");
            let utf16: Vec<u16> = text.encode_utf16().collect();

            let dwrite_align = match style.align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            };

            unsafe {
                let active_collection = if self.use_bundled_collection {
                    self.bundled_collection.as_ref()
                } else {
                    None
                };
                let format: IDWriteTextFormat = self
                    .dwrite_factory
                    .CreateTextFormat(
                        PCWSTR(family_w.as_ptr()),
                        active_collection,
                        DWRITE_FONT_WEIGHT(style.weight.dwrite_weight()),
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        font_size,
                        PCWSTR(locale_w.as_ptr()),
                    )
                    .ok()?;

                let _ = format.SetTextAlignment(dwrite_align);
                let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                if style.ellipsis {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    if let Ok(sign) = self.dwrite_factory.CreateEllipsisTrimmingSign(&format) {
                        let _ = format.SetTrimming(&trimming, &sign);
                    }
                }

                let layout = self
                    .dwrite_factory
                    .CreateTextLayout(&utf16, &format, max_w, max_h)
                    .ok()?;

                if style.tabular_figures {
                    if let Ok(typo) = self.dwrite_factory.CreateTypography() {
                        let feat = DWRITE_FONT_FEATURE {
                            nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                            parameter: 1,
                        };
                        if typo.AddFontFeature(feat).is_ok() {
                            let _ = layout.SetTypography(
                                &typo,
                                DWRITE_TEXT_RANGE {
                                    startPosition: 0,
                                    length: utf16.len() as u32,
                                },
                            );
                        }
                    }
                }

                Some(layout)
            }
        }

        pub fn measure(&self, text: &str, style: &TextStyle) -> (f32, f32) {
            let Some(layout) = self.create_layout(text, style) else {
                return (0.0, 0.0);
            };
            unsafe {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_err() {
                    return (0.0, 0.0);
                }
                let pad = 4.0f32;
                let w = (metrics.widthIncludingTrailingWhitespace.ceil() + pad)
                    .min(style.max_width.clamp(8.0, 2048.0))
                    .max(1.0);
                let h = (metrics.height.ceil() + pad)
                    .min(style.max_height.clamp(8.0, 512.0))
                    .max(1.0);
                (w, h)
            }
        }

        /// Draw the arrows, chevrons and crosses in `text` as icons, and hide their font glyphs.
        unsafe fn draw_symbols(
            &self,
            rt: &ID2D1RenderTarget,
            layout: &IDWriteTextLayout,
            text: &str,
            style: &TextStyle,
            brush: &ID2D1SolidColorBrush,
            dx: f32,
        ) -> Option<()> {
            if !text.chars().any(|c| symbol_strokes(c).is_some()) {
                return None;
            }
            let hidden = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None).ok()?;
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let round = self.d2d_factory.CreateStrokeStyle(&round, None).ok()?;
            let mut line = [DWRITE_LINE_METRICS::default()];
            layout.GetLineMetrics(Some(&mut line), &mut 0).ok()?;
            let em = style.font_size.clamp(6.0, 256.0);
            let bold = style.weight.dwrite_weight() >= 600;
            let alone = text.trim().chars().count() == 1;

            let mut pos = 0u32;
            for c in text.chars() {
                let len = c.len_utf16() as u32;
                let at = pos;
                pos += len;
                let Some(strokes) = symbol_strokes(c) else { continue };
                let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
                layout.HitTestTextPosition(at, false, &mut x, &mut y, &mut m).ok()?;
                if m.isTrimmed.as_bool() {
                    continue;
                }
                let cx = dx + m.left + m.width * 0.5;
                // On its own a symbol is centred in its box, beside text on the capitals.
                let cy = if alone {
                    m.top + m.height * 0.5
                } else {
                    m.top + line[0].baseline - em * 0.36
                };
                let pt = |p: (f32, f32)| D2D_POINT_2F { x: cx + p.0 * em, y: cy + p.1 * em };
                let geo = self.d2d_factory.CreatePathGeometry().ok()?;
                let sink = geo.Open().ok()?;
                for stroke in strokes {
                    sink.BeginFigure(pt(stroke[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                    for p in &stroke[1..] {
                        sink.AddLine(pt(*p));
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                sink.Close().ok()?;
                let range = DWRITE_TEXT_RANGE { startPosition: at, length: len };
                layout.SetDrawingEffect(&hidden, range).ok()?;
                rt.DrawGeometry(&geo, brush, em * if bold { 0.13 } else { 0.105 }, &round);
            }
            Some(())
        }

        pub fn rasterize(&self, tex_id: u64, text: &str, style: &TextStyle) -> Option<TextBitmap> {
            let layout = self.create_layout(text, style)?;
            let max_w = style.max_width.clamp(8.0, 2048.0);
            let max_h = style.max_height.clamp(8.0, 512.0);

            unsafe {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics).ok()?;
                let pad_x = 2.0f32;
                let pad_y = 2.0f32;

                let (bmp_w, bmp_h, draw_x) = match style.align {
                    TextAlign::Left => {
                        let w = (metrics.widthIncludingTrailingWhitespace.ceil() + pad_x * 2.0)
                            .clamp(1.0, max_w.ceil()) as u32;
                        let h = (metrics.height.ceil() + pad_y * 2.0)
                            .clamp(1.0, max_h.ceil()) as u32;
                        let _ = layout.SetMaxWidth((w as f32 - pad_x * 2.0).max(1.0));
                        let _ = layout.SetMaxHeight(h as f32);
                        (w, h, pad_x)
                    }
                    TextAlign::Center | TextAlign::Right => {
                        let w = (metrics.widthIncludingTrailingWhitespace.ceil() + pad_x * 2.0)
                            .clamp(1.0, max_w.ceil()) as u32;
                        // Respect explicit container width when centering/right-aligning in a bounded box.
                        let target_w = if max_w <= 512.0 {
                            (max_w.ceil() as u32).max(w)
                        } else {
                            w
                        };
                        let h = (metrics.height.ceil() + pad_y * 2.0)
                            .clamp(1.0, max_h.ceil()) as u32;
                        let _ = layout.SetMaxWidth(target_w as f32);
                        let _ = layout.SetMaxHeight(h as f32);
                        (target_w, h, 0.0)
                    }
                };

                let wic_bmp = self
                    .wic_factory
                    .CreateBitmap(
                        bmp_w,
                        bmp_h,
                        &GUID_WICPixelFormat32bppPBGRA,
                        WICBitmapCacheOnLoad,
                    )
                    .ok()?;

                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: Default::default(),
                };

                let rt = self
                    .d2d_factory
                    .CreateWicBitmapRenderTarget(&wic_bmp, &rt_props)
                    .ok()?;

                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

                let color = D2D1_COLOR_F {
                    r: style.color_rgba[0].clamp(0.0, 1.0),
                    g: style.color_rgba[1].clamp(0.0, 1.0),
                    b: style.color_rgba[2].clamp(0.0, 1.0),
                    a: style.color_rgba[3].clamp(0.0, 1.0),
                };
                let brush = rt.CreateSolidColorBrush(&color, None).ok()?;

                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                self.draw_symbols(&rt, &layout, text, style, &brush, draw_x);
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: draw_x, y: 0.0 },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
                rt.EndDraw(None, None).ok()?;

                let stride = bmp_w.checked_mul(4)?;
                let mut pixels_bgra = vec![0u8; (stride as usize) * (bmp_h as usize)];
                wic_bmp
                    .CopyPixels(std::ptr::null(), stride, &mut pixels_bgra)
                    .ok()?;

                Some(TextBitmap {
                    tex_id,
                    width: bmp_w,
                    height: bmp_h,
                    pixels_bgra,
                })
            }
        }
    }

    fn system_family_exists(factory: &IDWriteFactory, name: &str) -> bool {
        unsafe {
            let mut coll: Option<IDWriteFontCollection> = None;
            if factory.GetSystemFontCollection(&mut coll, false).is_err() {
                return false;
            }
            let Some(coll) = coll else { return false };
            let wide = HSTRING::from(name);
            let (mut idx, mut exists) = (0u32, BOOL(0));
            coll.FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists)
                .is_ok()
                && exists.as_bool()
        }
    }

    fn load_bundled_fonts(
        factory: &IDWriteFactory,
    ) -> Result<
        (
            IDWriteFontCollection1,
            IDWriteInMemoryFontFileLoader,
            Option<String>,
            Option<String>,
        ),
        String,
    > {
        unsafe {
            let factory5: IDWriteFactory5 = factory
                .cast()
                .map_err(|e| format!("cast IDWriteFactory5 failed: {e}"))?;
            let loader = factory5
                .CreateInMemoryFontFileLoader()
                .map_err(|e| format!("CreateInMemoryFontFileLoader failed: {e}"))?;
            factory5
                .RegisterFontFileLoader(&loader)
                .map_err(|e| format!("RegisterFontFileLoader failed: {e}"))?;

            let builder = factory5
                .CreateFontSetBuilder()
                .map_err(|e| format!("CreateFontSetBuilder failed: {e}"))?;

            for bytes in BUNDLED_FONT_WEIGHTS {
                let font_file = loader
                    .CreateInMemoryFontFileReference(
                        factory,
                        bytes.as_ptr() as *const core::ffi::c_void,
                        bytes.len() as u32,
                        None,
                    )
                    .map_err(|e| format!("CreateInMemoryFontFileReference failed: {e}"))?;
                builder
                    .AddFontFile(&font_file)
                    .map_err(|e| format!("AddFontFile failed: {e}"))?;
            }

            let font_set = builder
                .CreateFontSet()
                .map_err(|e| format!("CreateFontSet failed: {e}"))?;
            let collection1 = factory5
                .CreateFontCollectionFromFontSet(&font_set)
                .map_err(|e| format!("CreateFontCollectionFromFontSet failed: {e}"))?;

            let names = all_family_names(&collection1);
            let geist_family = names
                .iter()
                .find(|n| n.to_ascii_lowercase().contains("geist"))
                .cloned()
                .or_else(|| Some(GEIST_FAMILY.to_string()));
            let jakarta_family = names
                .iter()
                .find(|n| n.to_ascii_lowercase().contains("jakarta"))
                .cloned()
                .or_else(|| Some(JAKARTA_FAMILY.to_string()));
            Ok((collection1, loader, geist_family, jakarta_family))
        }
    }

    fn all_family_names(collection: &IDWriteFontCollection1) -> Vec<String> {
        let mut out = Vec::new();
        unsafe {
            let count = collection.GetFontFamilyCount();
            for i in 0..count {
                let Ok(family) = collection.GetFontFamily(i) else {
                    continue;
                };
                let Ok(names) = family.GetFamilyNames() else {
                    continue;
                };
                let Ok(len) = names.GetStringLength(0) else {
                    continue;
                };
                let mut buf = vec![0u16; len as usize + 1];
                if names.GetString(0, &mut buf).is_ok() {
                    let trimmed = buf.split(|&c| c == 0).next().unwrap_or(&[]);
                    let s = String::from_utf16_lossy(trimmed);
                    if !s.is_empty() {
                        out.push(s);
                    }
                }
            }
        }
        out
    }

    fn resolve_fonts(
        factory: &IDWriteFactory,
        pref: FontPreference,
        bundled_geist_family: Option<&str>,
        bundled_jakarta_family: Option<&str>,
    ) -> FontPlan {
        let (has_sf_text, has_sf_display, has_sf_rounded) = if pref == FontPreference::SfProAuto {
            (
                system_family_exists(factory, SF_PRO_TEXT),
                system_family_exists(factory, SF_PRO_DISPLAY),
                system_family_exists(factory, SF_PRO_ROUNDED),
            )
        } else {
            (false, false, false)
        };
        let has_segoe_var_text = system_family_exists(factory, SEGOE_VAR_TEXT);
        let has_segoe_var_display = system_family_exists(factory, SEGOE_VAR_DISPLAY);
        select_font_plan_with_pref(
            pref,
            has_sf_text,
            has_sf_display,
            has_sf_rounded,
            bundled_geist_family,
            bundled_jakarta_family,
            has_segoe_var_text,
            has_segoe_var_display,
        )
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub struct TextBackend;

    impl TextBackend {
        pub fn new(_pref: FontPreference) -> Result<Self, String> {
            Ok(Self)
        }

        pub fn set_preference(&mut self, _pref: FontPreference) {}

        pub fn font_source(&self) -> FontSource {
            FontSource::SystemFallback
        }

        pub fn measure(&self, text: &str, style: &TextStyle) -> (f32, f32) {
            let w = (text.chars().count() as f32 * style.font_size * 0.55)
                .clamp(1.0, style.max_width.clamp(8.0, 2048.0));
            let h = (style.font_size * 1.25).clamp(1.0, style.max_height.clamp(8.0, 512.0));
            (w, h)
        }

        pub fn rasterize(&self, tex_id: u64, text: &str, style: &TextStyle) -> Option<TextBitmap> {
            let (wf, hf) = self.measure(text, style);
            let width = wf.ceil() as u32;
            let height = hf.ceil() as u32;
            let mut pixels_bgra = vec![0u8; (width as usize) * (height as usize) * 4];
            let a = (style.color_rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8;
            let af = a as f32 / 255.0;
            let b = (style.color_rgba[2].clamp(0.0, 1.0) * 255.0 * af).round() as u8;
            let g = (style.color_rgba[1].clamp(0.0, 1.0) * 255.0 * af).round() as u8;
            let r = (style.color_rgba[0].clamp(0.0, 1.0) * 255.0 * af).round() as u8;
            for px in pixels_bgra.chunks_exact_mut(4) {
                px[0] = b;
                px[1] = g;
                px[2] = r;
                px[3] = a;
            }
            Some(TextBitmap {
                tex_id,
                width,
                height,
                pixels_bgra,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_plan_respects_geist_default_jakarta_sf_pro_auto_and_segoe_preferences() {
        // Default Geist preference always picks bundled Geist even if SF Pro is installed.
        let geist_default = select_font_plan_with_pref(
            FontPreference::Geist,
            true,
            true,
            true,
            Some(GEIST_FAMILY),
            Some(JAKARTA_FAMILY),
            true,
            true,
        );
        assert_eq!(geist_default.source, FontSource::BundledGeist);
        assert_eq!(geist_default.family_for_size(14.0, false), GEIST_FAMILY);

        // PlusJakartaSans picks bundled Plus Jakarta Sans.
        let jakarta = select_font_plan_with_pref(
            FontPreference::PlusJakartaSans,
            true,
            true,
            true,
            Some(GEIST_FAMILY),
            Some(JAKARTA_FAMILY),
            true,
            true,
        );
        assert_eq!(jakarta.source, FontSource::BundledJakarta);
        assert_eq!(jakarta.family_for_size(14.0, false), JAKARTA_FAMILY);

        // SfProAuto prefers SF Pro when installed, else falls back to bundled Geist.
        let sf = select_font_plan_with_pref(
            FontPreference::SfProAuto,
            true,
            true,
            true,
            Some(GEIST_FAMILY),
            Some(JAKARTA_FAMILY),
            true,
            true,
        );
        assert_eq!(sf.source, FontSource::SfPro);
        assert_eq!(sf.family_for_size(14.0, false), SF_PRO_TEXT);
        assert_eq!(sf.family_for_size(24.0, false), SF_PRO_DISPLAY);
        assert_eq!(sf.family_for_size(16.0, true), SF_PRO_ROUNDED);

        let sf_fallback = select_font_plan_with_pref(
            FontPreference::SfProAuto,
            false,
            false,
            false,
            Some(GEIST_FAMILY),
            Some(JAKARTA_FAMILY),
            true,
            true,
        );
        assert_eq!(sf_fallback.source, FontSource::BundledGeist);
        assert_eq!(sf_fallback.family_for_size(14.0, false), GEIST_FAMILY);

        // SegoeUi forces Windows system Segoe UI Variable / Segoe UI.
        let segoe = select_font_plan_with_pref(
            FontPreference::SegoeUi,
            true,
            true,
            true,
            Some(GEIST_FAMILY),
            Some(JAKARTA_FAMILY),
            true,
            true,
        );
        assert_eq!(segoe.source, FontSource::SystemFallback);
        assert_eq!(segoe.family_for_size(14.0, false), SEGOE_VAR_TEXT);
        assert_eq!(segoe.family_for_size(24.0, false), SEGOE_VAR_DISPLAY);

        assert_eq!(FontPreference::from_setting("geist"), FontPreference::Geist);
        assert_eq!(
            FontPreference::from_setting("jakarta"),
            FontPreference::PlusJakartaSans
        );
        assert_eq!(
            FontPreference::from_setting("plus_jakarta_sans"),
            FontPreference::PlusJakartaSans
        );
        assert_eq!(FontPreference::from_setting("sf_pro"), FontPreference::SfProAuto);
        assert_eq!(FontPreference::from_setting("segoe"), FontPreference::SegoeUi);
        assert_eq!(FontPreference::from_setting("unknown"), FontPreference::Geist);
    }

    #[test]
    fn set_font_preference_switches_source_and_clears_cache() {
        let mut r = TextRasterizer::new().expect("TextRasterizer init");
        #[cfg(windows)]
        assert_eq!(r.font_source(), FontSource::BundledGeist);
        assert_eq!(r.font_preference(), FontPreference::Geist);

        let _ = r.rasterize("Neux", &TextStyle::new(14.0));
        assert!(r.cache_len() >= 1);

        assert!(!r.set_font_preference(FontPreference::Geist));
        assert!(r.set_font_preference(FontPreference::PlusJakartaSans));
        assert_eq!(r.cache_len(), 0);
        #[cfg(windows)]
        assert_eq!(r.font_source(), FontSource::BundledJakarta);
        let j_bmp = r
            .rasterize("Neux Jakarta", &TextStyle::new(14.0))
            .expect("jakarta bitmap");
        assert!(j_bmp.pixels_bgra.chunks_exact(4).any(|px| px[3] > 0));

        assert!(r.set_font_preference(FontPreference::SegoeUi));
        assert_eq!(r.cache_len(), 0);
        assert_eq!(r.font_source(), FontSource::SystemFallback);

        assert!(r.set_font_preference(FontPreference::Geist));
        #[cfg(windows)]
        assert_eq!(r.font_source(), FontSource::BundledGeist);
    }

    #[test]
    fn content_hash_distinguishes_text_and_style() {
        let s1 = TextStyle::new(14.0).weight(FontWeight::SemiBold);
        let s2 = TextStyle::new(14.0).weight(FontWeight::Bold);
        let s3 = TextStyle::new(14.0).weight(FontWeight::SemiBold).tabular(true);

        assert_ne!(content_hash("17:05", &s1), content_hash("17:06", &s1));
        assert_ne!(content_hash("17:05", &s1), content_hash("17:05", &s2));
        assert_ne!(content_hash("17:05", &s1), content_hash("17:05", &s3));
        assert_eq!(content_hash("17:05", &s1), content_hash("17:05", &s1));
    }

    #[test]
    fn rasterizer_renders_non_empty_alpha_and_caches_with_lru() {
        let mut r = TextRasterizer::with_capacity(16).expect("TextRasterizer init");

        let clock_style = TextStyle::new(15.0)
            .weight(FontWeight::SemiBold)
            .tabular(true)
            .color([1.0, 1.0, 1.0, 1.0])
            .max_size(120.0, 32.0);

        let bmp1 = r.rasterize("17:05", &clock_style).expect("clock bitmap");
        assert!(bmp1.width > 0 && bmp1.height > 0);
        assert_eq!(bmp1.pixels_bgra.len(), (bmp1.width * bmp1.height * 4) as usize);
        let non_zero_alpha = bmp1
            .pixels_bgra
            .chunks_exact(4)
            .filter(|px| px[3] > 0)
            .count();
        assert!(non_zero_alpha > 10, "expected rendered glyph alpha pixels");

        // Second call hits cache and returns the exact same Arc allocation.
        let bmp2 = r.rasterize("17:05", &clock_style).expect("cached bitmap");
        assert!(Arc::ptr_eq(&bmp1, &bmp2));

        // Verify LRU eviction bounds memory to capacity.
        for i in 0..24 {
            let _ = r.rasterize(&format!("Label {i}"), &TextStyle::new(13.0));
        }
        assert_eq!(r.cache_len(), 16);
    }

    #[test]
    fn a_lone_chevron_is_drawn_centred_in_its_button() {
        let mut r = TextRasterizer::new().expect("TextRasterizer init");
        let style = TextStyle::new(16.0).align(TextAlign::Center).max_size(40.0, 40.0);
        for c in ["‹", "›"] {
            let bmp = r.rasterize(c, &style).expect("chevron bitmap");
            let ink: Vec<(u32, u32)> = (0..bmp.width * bmp.height)
                .filter(|i| bmp.pixels_bgra[*i as usize * 4 + 3] > 40)
                .map(|i| (i % bmp.width, i / bmp.width))
                .collect();
            let mid = |v: Vec<u32>| (v.iter().min().unwrap() + v.iter().max().unwrap() + 1) as f32 * 0.5;
            let x = mid(ink.iter().map(|p| p.0).collect());
            let y = mid(ink.iter().map(|p| p.1).collect());
            assert!((x - bmp.width as f32 * 0.5).abs() <= 1.5, "{c} x {x} of {}", bmp.width);
            assert!((y - bmp.height as f32 * 0.5).abs() <= 1.5, "{c} y {y} of {}", bmp.height);
        }
    }

    #[test]
    fn rasterizer_handles_ellipsis_and_alignment() {
        let mut r = TextRasterizer::new().expect("TextRasterizer init");
        let style = TextStyle::new(14.0)
            .align(TextAlign::Center)
            .max_size(80.0, 28.0)
            .ellipsis(true);
        let bmp = r
            .rasterize("A Very Long Media Track Title That Should Trim", &style)
            .expect("trimmed bitmap");
        assert!(bmp.width <= 80);
        assert!(bmp.height <= 28);
        assert!(bmp.pixels_bgra.chunks_exact(4).any(|px| px[3] > 0));
    }
}
