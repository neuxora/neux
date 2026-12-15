//! Typography resolution: SF Pro auto-detect -> bundled Inter (in-memory DirectWrite) -> Segoe UI fallback.
//!
//! Zero disk writes: bundled Inter static TTF weights are embedded via `include_bytes!` and loaded
//! directly into DirectWrite via `IDWriteFactory5::CreateInMemoryFontFileLoader` + `IDWriteFontSetBuilder1`.

pub const SF_PRO_TEXT: &str = "SF Pro Text";
pub const SF_PRO_DISPLAY: &str = "SF Pro Display";
pub const SF_PRO_ROUNDED: &str = "SF Pro Rounded";
pub const INTER_FAMILY: &str = "Inter";
pub const SEGOE_VAR_TEXT: &str = "Segoe UI Variable Text";
pub const SEGOE_VAR_DISPLAY: &str = "Segoe UI Variable Display";
pub const SEGOE_UI: &str = "Segoe UI";

/// Bundled static Inter weights (SIL OFL 1.1, v4.1): Regular 400, Medium 500, SemiBold 600, Bold 700.
pub const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub const INTER_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
pub const INTER_BOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");

const BUNDLED_INTER_WEIGHTS: [&[u8]; 4] = [
    INTER_REGULAR_TTF,
    INTER_MEDIUM_TTF,
    INTER_SEMIBOLD_TTF,
    INTER_BOLD_TTF,
];

/// Which font tier was selected for the app UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSource {
    /// Locally installed Apple SF Pro family on Windows.
    SfPro,
    /// Bundled static Inter TTFs loaded in-memory via DirectWrite `IDWriteFactory5`.
    BundledInter,
    /// Windows system Segoe UI Variable / Segoe UI fallback.
    SystemFallback,
}

/// Pure, platform-independent font selection result (used by both DirectWrite loader and unit tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontPlan {
    pub source: FontSource,
    pub family_text: String,
    pub family_display: String,
    pub family_rounded: String,
}

impl FontPlan {
    /// Select Display family for >= 20 DIPs, Text family below 20 DIPs (Apple HIG optical sizing).
    pub fn family_for_size(&self, size: f32) -> &str {
        if size >= 20.0 {
            &self.family_display
        } else {
            &self.family_text
        }
    }
}

/// Pure fallback chain:
/// 1. Locally installed SF Pro (`SF Pro Text` / `SF Pro Display` / `SF Pro Rounded`)
/// 2. Bundled in-memory Inter (when `bundled_inter_family` is `Some`)
/// 3. System fallback (`Segoe UI Variable Text` / `Segoe UI Variable Display` / `Segoe UI`)
pub fn select_font_plan(
    has_sf_text: bool,
    has_sf_display: bool,
    has_sf_rounded: bool,
    bundled_inter_family: Option<&str>,
    has_segoe_var_text: bool,
    has_segoe_var_display: bool,
) -> FontPlan {
    if has_sf_text || has_sf_display || has_sf_rounded {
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

    if let Some(inter_family) = bundled_inter_family.filter(|s| !s.trim().is_empty()) {
        let fam = inter_family.to_string();
        return FontPlan {
            source: FontSource::BundledInter,
            family_text: fam.clone(),
            family_display: fam.clone(),
            family_rounded: fam,
        };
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

#[cfg(windows)]
mod win_impl {
    use super::*;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::DirectWrite::{
        IDWriteFactory, IDWriteFactory5, IDWriteFontCollection, IDWriteFontCollection1,
        IDWriteInMemoryFontFileLoader, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL,
        DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT, DWRITE_WORD_WRAPPING_NO_WRAP,
    };

    /// Resolved typography bundle usable by both `NativeCompositor` and `settings_window`.
    #[derive(Clone)]
    pub struct ResolvedFonts {
        pub source: FontSource,
        pub family_text: String,
        pub family_display: String,
        pub family_rounded: String,
        /// Custom in-memory font collection when `source == FontSource::BundledInter`,
        /// or `None` to resolve from the Windows system font collection.
        pub collection: Option<IDWriteFontCollection>,
        /// Keeps the registered in-memory loader alive for the lifetime of the collection.
        _loader: Option<IDWriteInMemoryFontFileLoader>,
    }

    impl ResolvedFonts {
        /// Select Display family for >= 20 DIPs, Text family below 20 DIPs.
        pub fn family_for_size(&self, size: f32) -> &str {
            if size >= 20.0 {
                &self.family_display
            } else {
                &self.family_text
            }
        }

        /// Create a DirectWrite text format using the optically appropriate resolved family and collection.
        pub fn create_text_format(
            &self,
            factory: &IDWriteFactory,
            size: f32,
            weight: u16,
            align: DWRITE_TEXT_ALIGNMENT,
        ) -> Result<IDWriteTextFormat, String> {
            self.create_text_format_with_family(factory, self.family_for_size(size), size, weight, align)
        }

        /// Create a DirectWrite text format with the rounded family (SF Pro Rounded when present).
        pub fn create_rounded_format(
            &self,
            factory: &IDWriteFactory,
            size: f32,
            weight: u16,
            align: DWRITE_TEXT_ALIGNMENT,
        ) -> Result<IDWriteTextFormat, String> {
            self.create_text_format_with_family(factory, &self.family_rounded, size, weight, align)
        }

        /// Create a DirectWrite text format for an explicit `family` name using this bundle's collection.
        pub fn create_text_format_with_family(
            &self,
            factory: &IDWriteFactory,
            family: &str,
            size: f32,
            weight: u16,
            align: DWRITE_TEXT_ALIGNMENT,
        ) -> Result<IDWriteTextFormat, String> {
            let family_w = HSTRING::from(family);
            let locale = HSTRING::from("en-us");
            unsafe {
                let fmt = factory
                    .CreateTextFormat(
                        PCWSTR(family_w.as_ptr()),
                        self.collection.as_ref(),
                        DWRITE_FONT_WEIGHT(weight as i32),
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        PCWSTR(locale.as_ptr()),
                    )
                    .map_err(|e| format!("CreateTextFormat({family}) failed: {e}"))?;
                let _ = fmt.SetTextAlignment(align);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                Ok(fmt)
            }
        }
    }

    /// Check whether `name` is installed in the Windows system font collection.
    pub fn system_family_exists(factory: &IDWriteFactory, name: &str) -> bool {
        unsafe {
            let mut coll: Option<IDWriteFontCollection> = None;
            if factory.GetSystemFontCollection(&mut coll, false).is_err() {
                return false;
            }
            let Some(coll) = coll else { return false };
            let wide = HSTRING::from(name);
            let (mut idx, mut exists) = (0u32, BOOL(0));
            coll.FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists).is_ok()
                && exists.as_bool()
        }
    }

    /// Load bundled static Inter TTFs into an in-memory DirectWrite `IDWriteFontCollection1`
    /// with zero disk writes. Returns `(collection, loader, resolved_family_name)`.
    pub fn load_bundled_inter_collection(
        factory: &IDWriteFactory,
    ) -> Result<(IDWriteFontCollection1, IDWriteInMemoryFontFileLoader, String), String> {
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

            for bytes in BUNDLED_INTER_WEIGHTS {
                // `bytes` is `'static` (`include_bytes!`), so `owner_object = None` is sound.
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

            let family_name = first_family_name(&collection1).unwrap_or_else(|| INTER_FAMILY.to_string());
            Ok((collection1, loader, family_name))
        }
    }

    fn first_family_name(collection: &IDWriteFontCollection1) -> Option<String> {
        unsafe {
            if collection.GetFontFamilyCount() == 0 {
                return None;
            }
            let family = collection.GetFontFamily(0).ok()?;
            let names = family.GetFamilyNames().ok()?;
            let len = names.GetStringLength(0).ok()? as usize;
            let mut buf = vec![0u16; len + 1];
            names.GetString(0, &mut buf).ok()?;
            let trimmed = buf.split(|&c| c == 0).next().unwrap_or(&[]);
            let s = String::from_utf16_lossy(trimmed);
            if s.is_empty() { None } else { Some(s) }
        }
    }

    /// Resolve the active application font stack:
    /// 1. Locally installed SF Pro (`SF Pro Text` / `SF Pro Display` / `SF Pro Rounded`)
    /// 2. Bundled in-memory Inter TTFs (`IDWriteFactory5` in-memory font set)
    /// 3. Windows system `Segoe UI Variable` / `Segoe UI`
    pub fn load_app_fonts(factory: &IDWriteFactory) -> ResolvedFonts {
        let has_sf_text = system_family_exists(factory, SF_PRO_TEXT);
        let has_sf_display = system_family_exists(factory, SF_PRO_DISPLAY);
        let has_sf_rounded = system_family_exists(factory, SF_PRO_ROUNDED);

        if has_sf_text || has_sf_display || has_sf_rounded {
            let plan = select_font_plan(has_sf_text, has_sf_display, has_sf_rounded, None, false, false);
            return ResolvedFonts {
                source: plan.source,
                family_text: plan.family_text,
                family_display: plan.family_display,
                family_rounded: plan.family_rounded,
                collection: None,
                _loader: None,
            };
        }

        if let Ok((coll1, loader, inter_fam)) = load_bundled_inter_collection(factory) {
            if let Ok(coll) = coll1.cast::<IDWriteFontCollection>() {
                let plan = select_font_plan(false, false, false, Some(&inter_fam), false, false);
                return ResolvedFonts {
                    source: plan.source,
                    family_text: plan.family_text,
                    family_display: plan.family_display,
                    family_rounded: plan.family_rounded,
                    collection: Some(coll),
                    _loader: Some(loader),
                };
            }
        }

        let has_segoe_var_text = system_family_exists(factory, SEGOE_VAR_TEXT);
        let has_segoe_var_display = system_family_exists(factory, SEGOE_VAR_DISPLAY);
        let plan = select_font_plan(false, false, false, None, has_segoe_var_text, has_segoe_var_display);
        ResolvedFonts {
            source: plan.source,
            family_text: plan.family_text,
            family_display: plan.family_display,
            family_rounded: plan.family_rounded,
            collection: None,
            _loader: None,
        }
    }
}

#[cfg(windows)]
pub use win_impl::{load_app_fonts, load_bundled_inter_collection, system_family_exists, ResolvedFonts};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_inter_ttfs_have_valid_truetype_headers_and_sizes() {
        for (name, bytes) in [
            ("Inter-Regular.ttf", INTER_REGULAR_TTF),
            ("Inter-Medium.ttf", INTER_MEDIUM_TTF),
            ("Inter-SemiBold.ttf", INTER_SEMIBOLD_TTF),
            ("Inter-Bold.ttf", INTER_BOLD_TTF),
        ] {
            assert!(
                bytes.len() > 100_000 && bytes.len() < 2_000_000,
                "{name} unexpected size: {}",
                bytes.len()
            );
            assert_eq!(
                &bytes[..4],
                &[0x00, 0x01, 0x00, 0x00],
                "{name} missing TrueType sfnt header"
            );
        }
    }

    #[test]
    fn font_selection_prefers_sf_pro_when_installed() {
        let plan = select_font_plan(true, true, true, Some("Inter"), true, true);
        assert_eq!(plan.source, FontSource::SfPro);
        assert_eq!(plan.family_text, SF_PRO_TEXT);
        assert_eq!(plan.family_display, SF_PRO_DISPLAY);
        assert_eq!(plan.family_rounded, SF_PRO_ROUNDED);
        assert_eq!(plan.family_for_size(14.0), SF_PRO_TEXT);
        assert_eq!(plan.family_for_size(28.0), SF_PRO_DISPLAY);

        // Partial SF Pro install (Text only) still resolves SF Pro cleanly.
        let partial = select_font_plan(true, false, false, Some("Inter"), true, true);
        assert_eq!(partial.source, FontSource::SfPro);
        assert_eq!(partial.family_text, SF_PRO_TEXT);
        assert_eq!(partial.family_display, SF_PRO_TEXT);
        assert_eq!(partial.family_rounded, SF_PRO_TEXT);
    }

    #[test]
    fn font_selection_uses_bundled_inter_when_sf_pro_absent() {
        let plan = select_font_plan(false, false, false, Some("Inter"), true, true);
        assert_eq!(plan.source, FontSource::BundledInter);
        assert_eq!(plan.family_text, "Inter");
        assert_eq!(plan.family_display, "Inter");
        assert_eq!(plan.family_rounded, "Inter");
    }

    #[test]
    fn font_selection_falls_back_to_segoe_ui_variable_then_segoe_ui() {
        let var = select_font_plan(false, false, false, None, true, true);
        assert_eq!(var.source, FontSource::SystemFallback);
        assert_eq!(var.family_text, SEGOE_VAR_TEXT);
        assert_eq!(var.family_display, SEGOE_VAR_DISPLAY);

        let legacy = select_font_plan(false, false, false, None, false, false);
        assert_eq!(legacy.source, FontSource::SystemFallback);
        assert_eq!(legacy.family_text, SEGOE_UI);
        assert_eq!(legacy.family_display, SEGOE_UI);
    }

    #[cfg(windows)]
    #[test]
    fn directwrite_loads_bundled_inter_in_memory() {
        use windows::Win32::Graphics::DirectWrite::{
            DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        };
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("DWrite factory");
        let (coll, _loader, fam) =
            load_bundled_inter_collection(&factory).expect("in-memory Inter collection");
        assert!(
            fam.contains("Inter"),
            "expected Inter family name, got '{fam}'"
        );
        assert!(unsafe { coll.GetFontFamilyCount() } >= 1);

        let resolved = load_app_fonts(&factory);
        for weight in [400u16, 500, 600, 700] {
            let fmt = resolved
                .create_text_format(&factory, 14.0, weight, DWRITE_TEXT_ALIGNMENT_LEADING)
                .expect("create_text_format should succeed");
            let _ = fmt;
        }
    }
}
