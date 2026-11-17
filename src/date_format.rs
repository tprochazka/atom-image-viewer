use chrono::NaiveDateTime;
#[cfg(all(windows, feature = "gui"))]
use chrono::{Datelike, Timelike};

/// Formats a wall-clock value without applying a timezone conversion.
pub(crate) fn wall_clock(value: NaiveDateTime) -> String {
    #[cfg(all(windows, feature = "gui"))]
    {
        use windows::{
            Win32::{
                Foundation::SYSTEMTIME,
                Globalization::{
                    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS,
                },
            },
            core::PCWSTR,
        };
        let time = SYSTEMTIME {
            wYear: value.year() as u16,
            wMonth: value.month() as u16,
            wDayOfWeek: value.weekday().num_days_from_sunday() as u16,
            wDay: value.day() as u16,
            wHour: value.hour() as u16,
            wMinute: value.minute() as u16,
            wSecond: value.second() as u16,
            wMilliseconds: 0,
        };
        let mut date = [0u16; 128];
        let mut clock = [0u16; 128];
        // Null locale selects the user's configured locale, including overrides.
        let date_len = unsafe {
            GetDateFormatEx(
                PCWSTR::null(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            )
        };
        let time_len = unsafe {
            GetTimeFormatEx(
                PCWSTR::null(),
                TIME_FORMAT_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut clock),
            )
        };
        if date_len > 0 && time_len > 0 {
            return format!(
                "{} {}",
                String::from_utf16_lossy(&date[..date_len as usize - 1]),
                String::from_utf16_lossy(&clock[..time_len as usize - 1])
            );
        }
    }
    value.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub(crate) fn exif_datetime(raw: &str) -> String {
    NaiveDateTime::parse_from_str(raw, "%Y:%m:%d %H:%M:%S")
        .map(wall_clock)
        .unwrap_or_else(|_| raw.to_owned())
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn wall_clock_matches_windows_user_locale_api() {
        use windows::{
            Win32::{
                Foundation::SYSTEMTIME,
                Globalization::{
                    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS,
                },
            },
            core::PCWSTR,
        };
        let sample = chrono::NaiveDate::from_ymd_opt(2024, 2, 29)
            .unwrap()
            .and_hms_opt(13, 4, 5)
            .unwrap();
        let time = SYSTEMTIME {
            wYear: 2024,
            wMonth: 2,
            wDayOfWeek: 4,
            wDay: 29,
            wHour: 13,
            wMinute: 4,
            wSecond: 5,
            wMilliseconds: 0,
        };
        let mut date = [0u16; 128];
        let mut clock = [0u16; 128];
        let date_len = unsafe {
            GetDateFormatEx(
                PCWSTR::null(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            )
        };
        let time_len = unsafe {
            GetTimeFormatEx(
                PCWSTR::null(),
                TIME_FORMAT_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut clock),
            )
        };
        assert!(date_len > 0 && time_len > 0);
        let expected = format!(
            "{} {}",
            String::from_utf16_lossy(&date[..date_len as usize - 1]),
            String::from_utf16_lossy(&clock[..time_len as usize - 1])
        );
        assert_eq!(super::wall_clock(sample), expected);
    }
    #[test]
    fn invalid_exif_datetime_is_preserved() {
        assert_eq!(
            super::exif_datetime("2024:99:40 12:01:03"),
            "2024:99:40 12:01:03"
        );
        assert_eq!(super::exif_datetime("unknown"), "unknown");
        let valid = super::exif_datetime("2024:02:29 13:04:05");
        assert!(!valid.is_empty());
        assert_ne!(valid, "2024:02:29 13:04:05");
    }
}
