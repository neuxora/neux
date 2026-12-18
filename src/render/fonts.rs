//! Typography resolution: bundled Geist (default) / bundled Plus Jakarta Sans / SF Pro (Auto) / Segoe UI.
//!
//! Zero disk writes: bundled Geist and Plus Jakarta Sans static TTF weights (SIL OFL 1.1) are
//! embedded via `include_bytes!` and loaded directly into DirectWrite via
//! `IDWriteFactory5::CreateInMemoryFontFileLoader` + `IDWriteFontSetBuilder1`.

pub const GEIST_FAMILY: &str = "Geist";
pub const JAKARTA_FAMILY: &str = "Plus Jakarta Sans";
pub const SF_PRO_TEXT: &str = "SF Pro Text";
pub const SF_PRO_DISPLAY: &str = "SF Pro Display";
pub const SF_PRO_ROUNDED: &str = "SF Pro Rounded";
pub const SEGOE_VAR_TEXT: &str = "Segoe UI Variable Text";
pub const SEGOE_VAR_DISPLAY: &str = "Segoe UI Variable Display";
pub const SEGOE_UI: &str = "Segoe UI";

/// Bundled static Geist weights (SIL OFL 1.1, v1.10.0): Regular 400, Medium 500, SemiBold 600, Bold 700.
pub const GEIST_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Geist-Regular.ttf");
pub const GEIST_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/Geist-Medium.ttf");
pub const GEIST_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Geist-SemiBold.ttf");
pub const GEIST_BOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Geist-Bold.ttf");

/// Bundled static Plus Jakarta Sans weights (SIL OFL 1.1): Regular 400, Medium 500, SemiBold 600, Bold 700.
pub const JAKARTA_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Regular.ttf");
pub const JAKARTA_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Medium.ttf");
pub const JAKARTA_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-SemiBold.ttf");
pub const JAKARTA_BOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Bold.ttf");

const BUNDLED_ALL_WEIGHTS: [&[u8]; 8] = [
    GEIST_REGULAR_TTF,
    GEIST_MEDIUM_TTF,
    GEIST_SEMIBOLD_TTF,
    GEIST_BOLD_TTF,
    JAKARTA_REGULAR_TTF,
    JAKARTA_MEDIUM_TTF,
    JAKARTA_SEMIBOLD_TTF,
    JAKARTA_BOLD_TTF,
];

/// User-selected unified UI font preference (`settings.appearance.font_family`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontPreference {
    /// Bundled Geist static TTFs (default — identical crisp rendering on every Windows machine).
    #[default]
    Geist,
    /// Bundled Plus Jakarta Sans static TTFs.
    PlusJakartaSans,
    /// Locally installed Apple SF Pro if present, otherwise bundled Geist.
    SfProAuto,
    /// Windows system Segoe UI Variable / Segoe UI.
    SegoeUi,
}

impl FontPreference {
    pub fn from_setting(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "jakarta" | "plus_jakarta_sans" | "plusjakartasans" => Self::PlusJakartaSans,
            "sf_pro" | "sfpro" | "sf" => Self::SfProAuto,
            "segoe" | "segoe_ui" | "system" => Self::SegoeUi,
            _ => Self::Geist,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Geist => "geist",
            Self::PlusJakartaSans => "jakarta",
            Self::SfProAuto => "sf_pro",
            Self::SegoeUi => "segoe",
        }
    }
}

/// Which font tier was selected for the app UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSource {
    /// Bundled static Geist TTFs loaded in-memory via DirectWrite `IDWriteFactory5`.
    BundledGeist,
    /// Bundled static Plus Jakarta Sans TTFs loaded in-memory via DirectWrite `IDWriteFactory5`.
    BundledJakarta,
    /// Locally installed Apple SF Pro family on Windows.
    SfPro,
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

/// Pure font resolution obeying [`FontPreference`]:
/// - `Geist`: Bundled Geist -> Segoe UI fallback
/// - `PlusJakartaSans`: Bundled Plus Jakarta Sans -> Bundled Geist -> Segoe UI fallback
/// - `SfProAuto`: Locally installed SF Pro -> Bundled Geist -> Segoe UI fallback
/// - `SegoeUi`: Windows Segoe UI Variable -> Segoe UI
#[allow(clippy::too_many_arguments)]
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

    if pref != FontPreference::SegoeUi {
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

    /// Resolved typography bundle usable by `NativeCompositor`, `settings_window`, and `update_popup`.
    #[derive(Clone)]
    pub struct ResolvedFonts {
        pub preference: FontPreference,
        pub source: FontSource,
        pub family_text: String,
        pub family_display: String,
        pub family_rounded: String,
        /// Custom in-memory font collection when using a bundled font (`BundledGeist` / `BundledJakarta`),
        /// or `None` to resolve from the Windows system font collection.
        pub collection: Option<IDWriteFontCollection>,
        /// Keeps the registered in-memory loader alive for the lifetime of the collection.
        _loader: Option<IDWriteInMemoryFontFileLoader>,
    }

    impl ResolvedFonts {
        /// Switch the active font preference in-place. Returns `true` when the preference changed.
        pub fn set_preference(&mut self, factory: &IDWriteFactory, pref: FontPreference) -> bool {
            if self.preference == pref {
                return false;
            }
            *self = load_app_fonts_with_pref(factory, pref);
            true
        }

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

    /// Load all bundled static TTFs (Geist + Plus Jakarta Sans) into a single in-memory DirectWrite
    /// `IDWriteFontCollection1` with zero disk writes.
    /// Returns `(collection, loader, geist_family_name, jakarta_family_name)`.
    pub fn load_bundled_fonts_collection(
        factory: &IDWriteFactory,
    ) -> Result<(IDWriteFontCollection1, IDWriteInMemoryFontFileLoader, String, String), String> {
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

            for bytes in BUNDLED_ALL_WEIGHTS {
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

            let names = all_family_names(&collection1);
            let geist_name = names
                .iter()
                .find(|n| n.to_ascii_lowercase().contains("geist"))
                .cloned()
                .unwrap_or_else(|| GEIST_FAMILY.to_string());
            let jakarta_name = names
                .iter()
                .find(|n| n.to_ascii_lowercase().contains("jakarta"))
                .cloned()
                .unwrap_or_else(|| JAKARTA_FAMILY.to_string());
            Ok((collection1, loader, geist_name, jakarta_name))
        }
    }

    fn all_family_names(collection: &IDWriteFontCollection1) -> Vec<String> {
        let mut out = Vec::new();
        unsafe {
            let count = collection.GetFontFamilyCount();
            for i in 0..count {
                if let Ok(family) = collection.GetFontFamily(i) {
                    if let Ok(names) = family.GetFamilyNames() {
                        if let Ok(len) = names.GetStringLength(0) {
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
                }
            }
        }
        out
    }

    /// Resolve the active application font stack for `pref`:
    /// - `FontPreference::Geist` (default): bundled Geist TTFs -> Segoe UI fallback
    /// - `FontPreference::PlusJakartaSans`: bundled Plus Jakarta Sans TTFs -> Geist -> Segoe UI
    /// - `FontPreference::SfProAuto`: locally installed SF Pro -> bundled Geist -> Segoe UI fallback
    /// - `FontPreference::SegoeUi`: Windows Segoe UI Variable -> Segoe UI
    pub fn load_app_fonts_with_pref(factory: &IDWriteFactory, pref: FontPreference) -> ResolvedFonts {
        if pref == FontPreference::SfProAuto {
            let has_sf_text = system_family_exists(factory, SF_PRO_TEXT);
            let has_sf_display = system_family_exists(factory, SF_PRO_DISPLAY);
            let has_sf_rounded = system_family_exists(factory, SF_PRO_ROUNDED);

            if has_sf_text || has_sf_display || has_sf_rounded {
                let plan = select_font_plan_with_pref(
                    pref,
                    has_sf_text,
                    has_sf_display,
                    has_sf_rounded,
                    None,
                    None,
                    false,
                    false,
                );
                return ResolvedFonts {
                    preference: pref,
                    source: plan.source,
                    family_text: plan.family_text,
                    family_display: plan.family_display,
                    family_rounded: plan.family_rounded,
                    collection: None,
                    _loader: None,
                };
            }
        }

        if pref != FontPreference::SegoeUi {
            if let Ok((coll1, loader, geist_fam, jakarta_fam)) =
                load_bundled_fonts_collection(factory)
            {
                if let Ok(coll) = coll1.cast::<IDWriteFontCollection>() {
                    let plan = select_font_plan_with_pref(
                        pref,
                        false,
                        false,
                        false,
                        Some(&geist_fam),
                        Some(&jakarta_fam),
                        false,
                        false,
                    );
                    return ResolvedFonts {
                        preference: pref,
                        source: plan.source,
                        family_text: plan.family_text,
                        family_display: plan.family_display,
                        family_rounded: plan.family_rounded,
                        collection: Some(coll),
                        _loader: Some(loader),
                    };
                }
            }
        }

        let has_segoe_var_text = system_family_exists(factory, SEGOE_VAR_TEXT);
        let has_segoe_var_display = system_family_exists(factory, SEGOE_VAR_DISPLAY);
        let plan = select_font_plan_with_pref(
            pref,
            false,
            false,
            false,
            None,
            None,
            has_segoe_var_text,
            has_segoe_var_display,
        );
        ResolvedFonts {
            preference: pref,
            source: plan.source,
            family_text: plan.family_text,
            family_display: plan.family_display,
            family_rounded: plan.family_rounded,
            collection: None,
            _loader: None,
        }
    }

    /// Resolve the default application font stack (`FontPreference::Geist`).
    pub fn load_app_fonts(factory: &IDWriteFactory) -> ResolvedFonts {
        load_app_fonts_with_pref(factory, FontPreference::Geist)
    }
}

#[cfg(windows)]
pub use win_impl::{
    load_app_fonts, load_app_fonts_with_pref, load_bundled_fonts_collection, system_family_exists,
    ResolvedFonts,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_geist_and_jakarta_ttfs_have_valid_truetype_headers_and_sizes() {
        for (name, bytes) in [
            ("Geist-Regular.ttf", GEIST_REGULAR_TTF),
            ("Geist-Medium.ttf", GEIST_MEDIUM_TTF),
            ("Geist-SemiBold.ttf", GEIST_SEMIBOLD_TTF),
            ("Geist-Bold.ttf", GEIST_BOLD_TTF),
            ("PlusJakartaSans-Regular.ttf", JAKARTA_REGULAR_TTF),
            ("PlusJakartaSans-Medium.ttf", JAKARTA_MEDIUM_TTF),
            ("PlusJakartaSans-SemiBold.ttf", JAKARTA_SEMIBOLD_TTF),
            ("PlusJakartaSans-Bold.ttf", JAKARTA_BOLD_TTF),
        ] {
            assert!(
                bytes.len() > 20_000 && bytes.len() < 2_000_000,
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
    fn font_preference_parses_settings_with_geist_default() {
        assert_eq!(FontPreference::from_setting("geist"), FontPreference::Geist);
        assert_eq!(FontPreference::from_setting(""), FontPreference::Geist);
        assert_eq!(FontPreference::from_setting("unknown"), FontPreference::Geist);
        assert_eq!(FontPreference::from_setting("jakarta"), FontPreference::PlusJakartaSans);
        assert_eq!(
            FontPreference::from_setting("plus_jakarta_sans"),
            FontPreference::PlusJakartaSans
        );
        assert_eq!(FontPreference::from_setting("sf_pro"), FontPreference::SfProAuto);
        assert_eq!(FontPreference::from_setting("SF_PRO"), FontPreference::SfProAuto);
        assert_eq!(FontPreference::from_setting("segoe"), FontPreference::SegoeUi);
        assert_eq!(FontPreference::from_setting("SEGOE"), FontPreference::SegoeUi);
    }

    #[test]
    fn geist_preference_always_uses_bundled_geist_even_when_sf_pro_present() {
        let plan = select_font_plan_with_pref(
            FontPreference::Geist,
            true,
            true,
            true,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            true,
            true,
        );
        assert_eq!(plan.source, FontSource::BundledGeist);
        assert_eq!(plan.family_text, "Geist");
        assert_eq!(plan.family_display, "Geist");
        assert_eq!(plan.family_rounded, "Geist");
    }

    #[test]
    fn jakarta_preference_selects_bundled_plus_jakarta_sans() {
        let plan = select_font_plan_with_pref(
            FontPreference::PlusJakartaSans,
            true,
            true,
            true,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            true,
            true,
        );
        assert_eq!(plan.source, FontSource::BundledJakarta);
        assert_eq!(plan.family_text, "Plus Jakarta Sans");
        assert_eq!(plan.family_display, "Plus Jakarta Sans");
        assert_eq!(plan.family_rounded, "Plus Jakarta Sans");
    }

    #[test]
    fn sf_pro_auto_prefers_sf_pro_then_falls_back_to_geist() {
        let plan = select_font_plan_with_pref(
            FontPreference::SfProAuto,
            true,
            true,
            true,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            true,
            true,
        );
        assert_eq!(plan.source, FontSource::SfPro);
        assert_eq!(plan.family_text, SF_PRO_TEXT);
        assert_eq!(plan.family_display, SF_PRO_DISPLAY);
        assert_eq!(plan.family_rounded, SF_PRO_ROUNDED);
        assert_eq!(plan.family_for_size(14.0), SF_PRO_TEXT);
        assert_eq!(plan.family_for_size(28.0), SF_PRO_DISPLAY);

        let fallback = select_font_plan_with_pref(
            FontPreference::SfProAuto,
            false,
            false,
            false,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            true,
            true,
        );
        assert_eq!(fallback.source, FontSource::BundledGeist);
        assert_eq!(fallback.family_text, "Geist");
    }

    #[test]
    fn segoe_preference_uses_segoe_ui_variable_then_segoe_ui() {
        let var = select_font_plan_with_pref(
            FontPreference::SegoeUi,
            true,
            true,
            true,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            true,
            true,
        );
        assert_eq!(var.source, FontSource::SystemFallback);
        assert_eq!(var.family_text, SEGOE_VAR_TEXT);
        assert_eq!(var.family_display, SEGOE_VAR_DISPLAY);

        let legacy = select_font_plan_with_pref(
            FontPreference::SegoeUi,
            false,
            false,
            false,
            Some("Geist"),
            Some("Plus Jakarta Sans"),
            false,
            false,
        );
        assert_eq!(legacy.source, FontSource::SystemFallback);
        assert_eq!(legacy.family_text, SEGOE_UI);
        assert_eq!(legacy.family_display, SEGOE_UI);
    }

    #[cfg(windows)]
    #[test]
    fn directwrite_loads_bundled_geist_and_jakarta_in_memory() {
        use windows::Win32::Graphics::DirectWrite::{
            DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
        };
        let factory: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("DWriteCreateFactory")
        };
        let (coll, _loader, geist_fam, jakarta_fam) =
            load_bundled_fonts_collection(&factory).expect("load bundled fonts in-memory");
        assert!(unsafe { coll.GetFontFamilyCount() } >= 2);
        assert!(
            geist_fam.eq_ignore_ascii_case("Geist"),
            "unexpected Geist family name: {geist_fam}"
        );
        assert!(
            jakarta_fam.eq_ignore_ascii_case("Plus Jakarta Sans"),
            "unexpected Jakarta family name: {jakarta_fam}"
        );

        let resolved_geist = load_app_fonts_with_pref(&factory, FontPreference::Geist);
        assert_eq!(resolved_geist.source, FontSource::BundledGeist);
        assert_eq!(resolved_geist.preference, FontPreference::Geist);

        let resolved_jakarta = load_app_fonts_with_pref(&factory, FontPreference::PlusJakartaSans);
        assert_eq!(resolved_jakarta.source, FontSource::BundledJakarta);
        assert_eq!(resolved_jakarta.preference, FontPreference::PlusJakartaSans);
        assert_eq!(resolved_jakarta.family_text, "Plus Jakarta Sans");
    }
}
