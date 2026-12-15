use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PrayerOffsets {
    pub subuh: i32,
    pub dzuhur: i32,
    pub ashar: i32,
    pub maghrib: i32,
    pub isya: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrayerTimesResult {
    pub subuh: String,
    pub dzuhur: String,
    pub ashar: String,
    pub maghrib: String,
    pub isya: String,
    pub sunrise: String,
    pub method: String,
    pub date: String,
}

#[derive(Debug, Clone, Copy)]
enum IshaRule {
    Angle(f64),
    MinutesAfterMaghrib(f64),
}

#[derive(Debug, Clone, Copy)]
struct MethodParams {
    id: &'static str,
    fajr_angle: f64,
    isha: IshaRule,
    /// Optional Maghrib depression angle (e.g. Tehran 4.5°). None = standard sunset (0.833°).
    maghrib_angle: Option<f64>,
    /// Asr shadow factor: 1.0 = Shafi'i/Maliki/Hanbali, 2.0 = Hanafi.
    asr_factor: f64,
    /// Built-in safety margin (ihtiyat) in minutes, e.g. +2 min for Kemenag RI.
    ihtiyat_min: f64,
}

fn resolve_method(method: &str) -> MethodParams {
    match method.trim().to_ascii_lowercase().as_str() {
        "kemenag" => MethodParams {
            id: "kemenag",
            fajr_angle: 20.0,
            isha: IshaRule::Angle(18.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 2.0,
        },
        "jakim" => MethodParams {
            id: "jakim",
            fajr_angle: 20.0,
            isha: IshaRule::Angle(18.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "muis" => MethodParams {
            id: "muis",
            fajr_angle: 20.0,
            isha: IshaRule::Angle(18.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "umm_al_qura" => MethodParams {
            id: "umm_al_qura",
            fajr_angle: 18.5,
            isha: IshaRule::MinutesAfterMaghrib(90.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "gulf" => MethodParams {
            id: "gulf",
            fajr_angle: 19.5,
            isha: IshaRule::MinutesAfterMaghrib(90.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "dubai" => MethodParams {
            id: "dubai",
            fajr_angle: 18.2,
            isha: IshaRule::Angle(18.2),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "egyptian" => MethodParams {
            id: "egyptian",
            fajr_angle: 19.5,
            isha: IshaRule::Angle(17.5),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "diyanet" => MethodParams {
            id: "diyanet",
            fajr_angle: 18.0,
            isha: IshaRule::Angle(17.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "karachi_hanafi" => MethodParams {
            id: "karachi_hanafi",
            fajr_angle: 18.0,
            isha: IshaRule::Angle(18.0),
            maghrib_angle: None,
            asr_factor: 2.0,
            ihtiyat_min: 0.0,
        },
        "karachi_shafii" => MethodParams {
            id: "karachi_shafii",
            fajr_angle: 18.0,
            isha: IshaRule::Angle(18.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "isna" => MethodParams {
            id: "isna",
            fajr_angle: 15.0,
            isha: IshaRule::Angle(15.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "mwl" => MethodParams {
            id: "mwl",
            fajr_angle: 18.0,
            isha: IshaRule::Angle(17.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "uoif" => MethodParams {
            id: "uoif",
            fajr_angle: 12.0,
            isha: IshaRule::Angle(12.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "russia" => MethodParams {
            id: "russia",
            fajr_angle: 16.0,
            isha: IshaRule::Angle(15.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        "tehran" => MethodParams {
            id: "tehran",
            fajr_angle: 17.7,
            isha: IshaRule::Angle(14.0),
            maghrib_angle: Some(4.5),
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
        _ => MethodParams {
            id: "mwl",
            fajr_angle: 18.0,
            isha: IshaRule::Angle(17.0),
            maghrib_angle: None,
            asr_factor: 1.0,
            ihtiyat_min: 0.0,
        },
    }
}

/// Julian Day at 00:00 UT for a Gregorian calendar date.
fn julian_day(year: i32, month: u32, day: u32) -> f64 {
    let (y, m) = if month <= 2 {
        (year - 1, month + 12)
    } else {
        (year, month)
    };
    let a = (y as f64 / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y as f64 + 4716.0)).floor()
        + (30.6001 * (m as f64 + 1.0)).floor()
        + (day as f64)
        + b
        - 1524.5
}

fn deg_to_rad(d: f64) -> f64 {
    d * PI / 180.0
}

fn rad_to_deg(r: f64) -> f64 {
    r * 180.0 / PI
}

fn fix_angle(a: f64) -> f64 {
    let r = a % 360.0;
    if r < 0.0 {
        r + 360.0
    } else {
        r
    }
}

/// Compute solar declination (degrees) and equation of time (hours) for Julian Day `jd`.
fn sun_position(jd: f64) -> (f64, f64) {
    let d = jd - 2451545.0;
    let g = fix_angle(357.529 + 0.98560028 * d);
    let q = fix_angle(280.459 + 0.98564736 * d);
    let l = fix_angle(q + 1.915 * deg_to_rad(g).sin() + 0.020 * deg_to_rad(2.0 * g).sin());

    let e = 23.439 - 0.00000036 * d;
    let ra = rad_to_deg(deg_to_rad(e).cos().mul_add(deg_to_rad(l).sin(), 0.0).atan2(deg_to_rad(l).cos()))
        / 15.0;
    let ra = (ra % 24.0 + 24.0) % 24.0;
    let decl = rad_to_deg((deg_to_rad(e).sin() * deg_to_rad(l).sin()).asin());
    let mut eqt = q / 15.0 - ra;
    if eqt > 12.0 {
        eqt -= 24.0;
    } else if eqt < -12.0 {
        eqt += 24.0;
    }
    (decl, eqt)
}

/// Hour angle (in hours) when the sun reaches altitude `alt_deg` (negative = below horizon).
fn hour_angle_for_altitude(lat_deg: f64, decl_deg: f64, alt_deg: f64) -> f64 {
    let lat = deg_to_rad(lat_deg);
    let decl = deg_to_rad(decl_deg);
    let alt = deg_to_rad(alt_deg);
    let cos_h = (alt.sin() - lat.sin() * decl.sin()) / (lat.cos() * decl.cos());
    let clamped = cos_h.clamp(-1.0, 1.0);
    rad_to_deg(clamped.acos()) / 15.0
}

fn format_hours_hhmm(hours: f64) -> String {
    let wrapped = ((hours % 24.0) + 24.0) % 24.0;
    let total_minutes = (wrapped * 60.0).round() as i32 % (24 * 60);
    let h = total_minutes / 60;
    let m = total_minutes % 60;
    format!("{h:02}:{m:02}")
}

/// Derive a sensible timezone offset in hours for `lon` when not explicitly provided.
/// Uses the local OS timezone if `lon` is within 15° of the local timezone meridian,
/// otherwise falls back to standard longitude-derived zone `(lon / 15.0).round()`.
pub fn infer_tz_offset_hours(lon: f64) -> f64 {
    let local_offset = Local::now().offset().local_minus_utc() as f64 / 3600.0;
    let approx_solar_tz = (lon / 15.0).round();
    if (local_offset - approx_solar_tz).abs() <= 1.25 {
        local_offset
    } else {
        approx_solar_tz
    }
}

/// Pure-Rust astronomical prayer time calculation for a date, coordinates, timezone, and method.
pub fn calculate_prayer_times(
    lat: f64,
    lon: f64,
    date: NaiveDate,
    tz_offset_hours: f64,
    method_name: &str,
    offsets: &PrayerOffsets,
) -> PrayerTimesResult {
    let params = resolve_method(method_name);
    // Evaluate sun position near local solar noon for accuracy.
    let jd_noon = julian_day(date.year(), date.month(), date.day()) + 0.5 - lon / 360.0;
    let (decl, eqt) = sun_position(jd_noon);

    // Solar transit (Dhuhr) in local hours.
    let transit = 12.0 + tz_offset_hours - (lon / 15.0) - eqt;

    // Standard atmospheric refraction + solar semi-diameter = 0.833°.
    let sunrise_ha = hour_angle_for_altitude(lat, decl, -0.833);
    let sunrise = transit - sunrise_ha;
    let sunset = transit + sunrise_ha;

    // Fajr (Subuh)
    let fajr_ha = hour_angle_for_altitude(lat, decl, -params.fajr_angle);
    let fajr = transit - fajr_ha;

    // Asr: cot(alt) = factor + tan(|lat - decl|)
    let zenith_diff = deg_to_rad((lat - decl).abs());
    let asr_alt = rad_to_deg((1.0 / (params.asr_factor + zenith_diff.tan())).atan());
    let asr_ha = hour_angle_for_altitude(lat, decl, asr_alt);
    let asr = transit + asr_ha;

    // Maghrib
    let maghrib = match params.maghrib_angle {
        Some(angle) => transit + hour_angle_for_altitude(lat, decl, -angle),
        None => sunset,
    };

    // Isha
    let isha = match params.isha {
        IshaRule::Angle(angle) => transit + hour_angle_for_altitude(lat, decl, -angle),
        IshaRule::MinutesAfterMaghrib(mins) => maghrib + mins / 60.0,
    };

    let ihtiyat_h = params.ihtiyat_min / 60.0;
    let subuh_final = fajr + ihtiyat_h + (offsets.subuh as f64) / 60.0;
    let dzuhur_final = transit + ihtiyat_h + (offsets.dzuhur as f64) / 60.0;
    let ashar_final = asr + ihtiyat_h + (offsets.ashar as f64) / 60.0;
    let maghrib_final = maghrib + ihtiyat_h + (offsets.maghrib as f64) / 60.0;
    let isya_final = isha + ihtiyat_h + (offsets.isya as f64) / 60.0;

    PrayerTimesResult {
        subuh: format_hours_hhmm(subuh_final),
        dzuhur: format_hours_hhmm(dzuhur_final),
        ashar: format_hours_hhmm(ashar_final),
        maghrib: format_hours_hhmm(maghrib_final),
        isya: format_hours_hhmm(isya_final),
        sunrise: format_hours_hhmm(sunrise),
        method: params.id.to_string(),
        date: date.format("%Y-%m-%d").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_minutes(hhmm: &str) -> i32 {
        let (h, m) = hhmm.split_once(':').unwrap();
        h.parse::<i32>().unwrap() * 60 + m.parse::<i32>().unwrap()
    }

    #[test]
    fn jakarta_kemenag_equinox_times_accurate() {
        // Jakarta (-6.2088, 106.8456), UTC+7, March 21, 2026
        let date = NaiveDate::from_ymd_opt(2026, 3, 21).unwrap();
        let res = calculate_prayer_times(
            -6.2088,
            106.8456,
            date,
            7.0,
            "kemenag",
            &PrayerOffsets::default(),
        );

        assert_eq!(res.method, "kemenag");
        // Expected Jakarta Kemenag times on March 21:
        // Subuh ~04:41, Sunrise ~05:56, Dzuhur ~12:01, Ashar ~15:14, Maghrib ~18:04, Isya ~19:13
        let subuh = to_minutes(&res.subuh);
        let dzuhur = to_minutes(&res.dzuhur);
        let ashar = to_minutes(&res.ashar);
        let maghrib = to_minutes(&res.maghrib);
        let isya = to_minutes(&res.isya);

        assert!((subuh - (4 * 60 + 41)).abs() <= 6, "subuh={}", res.subuh);
        assert!((dzuhur - (12 * 60 + 2)).abs() <= 6, "dzuhur={}", res.dzuhur);
        assert!((ashar - (15 * 60 + 14)).abs() <= 8, "ashar={}", res.ashar);
        assert!((maghrib - (18 * 60 + 4)).abs() <= 6, "maghrib={}", res.maghrib);
        assert!((isya - (19 * 60 + 13)).abs() <= 6, "isya={}", res.isya);
    }

    #[test]
    fn mecca_umm_al_qura_times_and_90m_isha() {
        // Mecca (21.4225, 39.8262), UTC+3, March 21, 2026
        let date = NaiveDate::from_ymd_opt(2026, 3, 21).unwrap();
        let res = calculate_prayer_times(
            21.4225,
            39.8262,
            date,
            3.0,
            "umm_al_qura",
            &PrayerOffsets::default(),
        );

        assert_eq!(res.method, "umm_al_qura");
        let subuh = to_minutes(&res.subuh);
        let dzuhur = to_minutes(&res.dzuhur);
        let maghrib = to_minutes(&res.maghrib);
        let isya = to_minutes(&res.isya);

        // Umm al-Qura: Isha is exactly 90 minutes after Maghrib.
        assert_eq!(isya - maghrib, 90, "maghrib={}, isya={}", res.maghrib, res.isya);
        // Subuh ~05:06, Dzuhur ~12:28, Maghrib ~18:32
        assert!((subuh - (5 * 60 + 6)).abs() <= 8, "subuh={}", res.subuh);
        assert!((dzuhur - (12 * 60 + 28)).abs() <= 6, "dzuhur={}", res.dzuhur);
        assert!((maghrib - (18 * 60 + 32)).abs() <= 6, "maghrib={}", res.maghrib);
    }

    #[test]
    fn all_15_methods_and_offsets_supported() {
        let methods = [
            "kemenag",
            "jakim",
            "muis",
            "umm_al_qura",
            "gulf",
            "dubai",
            "egyptian",
            "diyanet",
            "karachi_hanafi",
            "karachi_shafii",
            "isna",
            "mwl",
            "uoif",
            "russia",
            "tehran",
        ];
        let date = NaiveDate::from_ymd_opt(2026, 6, 21).unwrap();
        for m in methods {
            let res = calculate_prayer_times(
                -6.2088,
                106.8456,
                date,
                7.0,
                m,
                &PrayerOffsets::default(),
            );
            assert_eq!(res.method, m);
            assert!(to_minutes(&res.subuh) < to_minutes(&res.dzuhur));
            assert!(to_minutes(&res.dzuhur) < to_minutes(&res.ashar));
            assert!(to_minutes(&res.ashar) < to_minutes(&res.maghrib));
            assert!(to_minutes(&res.maghrib) < to_minutes(&res.isya));
        }

        // Verify per-prayer minute offsets shift times accurately.
        let base = calculate_prayer_times(
            -6.2088,
            106.8456,
            date,
            7.0,
            "mwl",
            &PrayerOffsets::default(),
        );
        let shifted = calculate_prayer_times(
            -6.2088,
            106.8456,
            date,
            7.0,
            "mwl",
            &PrayerOffsets {
                subuh: 5,
                dzuhur: -3,
                ashar: 0,
                maghrib: 2,
                isya: 0,
            },
        );
        assert_eq!(to_minutes(&shifted.subuh) - to_minutes(&base.subuh), 5);
        assert_eq!(to_minutes(&shifted.dzuhur) - to_minutes(&base.dzuhur), -3);
        assert_eq!(to_minutes(&shifted.maghrib) - to_minutes(&base.maghrib), 2);
    }
}
