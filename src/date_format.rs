use std::time::{SystemTime, UNIX_EPOCH};
use time::{PlainDateTime, UtcDateTime};
#[cfg(windows)]
use windows::Win32::Foundation::SYSTEMTIME;

pub(crate) fn local_datetime(utc: UtcDateTime) -> PlainDateTime {
    let plain = PlainDateTime::new(utc.date(), utc.time());
    #[cfg(windows)]
    {
        use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;

        if let Some(source) = systemtime(plain) {
            let mut local = SYSTEMTIME::default();
            // Use the system time zone's rules for this year, including historic
            // daylight-saving rules for photos created under an older schedule.
            if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &source, &mut local) }.is_ok()
                && let Ok(month) = time::Month::try_from(local.wMonth as u8)
                && let Ok(date) =
                    time::Date::from_calendar_date(local.wYear.into(), month, local.wDay as u8)
                && let Ok(clock) = time::Time::from_hms_nano(
                    local.wHour as u8,
                    local.wMinute as u8,
                    local.wSecond as u8,
                    utc.nanosecond(),
                )
            {
                return PlainDateTime::new(date, clock);
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(offset) = time::UtcOffset::local_offset_at(utc.into())
            && let Some(local) = utc.checked_to_offset(offset)
        {
            return PlainDateTime::new(local.date(), local.time());
        }
    }
    plain
}

pub(crate) fn local_file_time(value: SystemTime) -> Option<String> {
    let nanos = match value.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    };
    let utc = UtcDateTime::from_unix_timestamp_nanos(nanos).ok()?;
    Some(wall_clock(local_datetime(utc)))
}

#[cfg(windows)]
fn systemtime(value: PlainDateTime) -> Option<SYSTEMTIME> {
    Some(SYSTEMTIME {
        wYear: u16::try_from(value.year()).ok()?,
        wMonth: u8::from(value.month()).into(),
        wDayOfWeek: value.weekday().number_days_from_sunday().into(),
        wDay: value.day().into(),
        wHour: value.hour().into(),
        wMinute: value.minute().into(),
        wSecond: value.second().into(),
        wMilliseconds: value.millisecond(),
    })
}

/// Formats a wall-clock value without applying a timezone conversion.
pub(crate) fn wall_clock(value: PlainDateTime) -> String {
    #[cfg(windows)]
    if let Some(time) = systemtime(value) {
        use windows::{
            Win32::Globalization::{
                ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS,
            },
            core::PCWSTR,
        };
        let mut date = [0u16; 128];
        let mut clock = [0u16; 128];
        let locale = crate::localization::windows_locale();
        let date_len = unsafe {
            GetDateFormatEx(
                locale,
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            )
        };
        let time_len = unsafe {
            GetTimeFormatEx(
                locale,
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
    calendar_text(value, value.second(), crate::localization::english())
}

pub(crate) fn short_date(date: time::Date) -> String {
    date_in_language(date, crate::localization::english())
}

fn date_in_language(date: time::Date, english: bool) -> String {
    if english {
        format!("{}/{}/{}", u8::from(date.month()), date.day(), date.year())
    } else {
        format!(
            "{}. {}. {}",
            date.day(),
            u8::from(date.month()),
            date.year()
        )
    }
}

fn calendar_text(value: PlainDateTime, second: u8, english: bool) -> String {
    let date = date_in_language(value.date(), english);
    let hour = value.hour();
    let minute = value.minute();
    if english {
        let period = if hour < 12 { "AM" } else { "PM" };
        let hour = (hour + 11) % 12 + 1;
        format!("{date} {hour}:{minute:02}:{second:02} {period}")
    } else {
        format!("{date} {hour:02}:{minute:02}:{second:02}")
    }
}

pub(crate) fn exif_datetime(raw: &str) -> String {
    match crate::metadata::parse_exif_datetime(raw) {
        Some((date, false)) => wall_clock(date),
        Some((date, true)) => calendar_text(date, 60, crate::localization::english()),
        None => raw.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback_calendar_text_uses_the_app_language_and_preserves_leap_seconds() {
        let midnight = time::macros::datetime!(2024-02-29 00:04:05);
        let afternoon = time::macros::datetime!(2024-02-29 13:04:59);
        assert_eq!(
            super::calendar_text(midnight, 5, true),
            "2/29/2024 12:04:05 AM"
        );
        assert_eq!(
            super::calendar_text(afternoon, 60, true),
            "2/29/2024 1:04:60 PM"
        );
        assert_eq!(
            super::calendar_text(midnight, 5, false),
            "29. 2. 2024 00:04:05"
        );
        assert_eq!(
            super::calendar_text(afternoon, 60, false),
            "29. 2. 2024 13:04:60"
        );
    }

    #[cfg(windows)]
    #[test]
    fn wall_clock_matches_windows_locale_for_the_app_language() {
        use windows::{
            Win32::{
                Foundation::SYSTEMTIME,
                Globalization::{
                    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS,
                },
            },
            core::PCWSTR,
        };
        let sample = time::macros::datetime!(2024-02-29 13:04:05);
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
        let locale = crate::localization::windows_locale();
        let date_len = unsafe {
            GetDateFormatEx(
                locale,
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&time),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            )
        };
        let time_len = unsafe {
            GetTimeFormatEx(
                locale,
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

    #[test]
    fn exif_keeps_previous_sort_keys_and_leap_second_display() {
        for (raw, expected, leap_second) in [
            ("2024:02:29 13:04:05", 1_709_211_845, false),
            (" 2024:02:29  13:04:05", 1_709_211_845, false),
            ("2024:2:9 1:4:5", 1_707_440_645, false),
            ("1969:12:31 23:59:59", -1, false),
            ("2024:02:29 13:04:60", 1_709_211_899, true),
        ] {
            let (date, leap) = crate::metadata::parse_exif_datetime(raw).unwrap();
            assert_eq!(date.assume_utc().unix_timestamp(), expected, "{raw}");
            assert_eq!(leap, leap_second, "{raw}");
        }
        assert_eq!(
            super::exif_datetime("2024:02:29 13:04:60"),
            super::calendar_text(
                time::macros::datetime!(2024-02-29 13:04:59),
                60,
                crate::localization::english()
            )
        );
    }

    #[cfg(windows)]
    #[test]
    fn local_file_time_uses_the_windows_rules_for_each_year() {
        use super::*;
        use time::macros::datetime;
        use windows::Win32::System::Time::{
            GetTimeZoneInformationForYear, SystemTimeToTzSpecificLocalTime, TIME_ZONE_INFORMATION,
        };

        for utc in [
            datetime!(1969-12-31 23:59:59.123 UTC).to_utc(),
            datetime!(2006-03-31 23:59:59.123 UTC).to_utc(),
            datetime!(2024-07-01 23:59:59.123 UTC).to_utc(),
        ] {
            let source = systemtime(PlainDateTime::new(utc.date(), utc.time())).unwrap();
            let mut rules = TIME_ZONE_INFORMATION::default();
            let mut expected = SYSTEMTIME::default();
            unsafe {
                GetTimeZoneInformationForYear(source.wYear, None, &mut rules).unwrap();
                SystemTimeToTzSpecificLocalTime(Some(&rules), &source, &mut expected).unwrap();
            }
            let local = local_datetime(utc);
            let actual = systemtime(local).unwrap();
            assert_eq!(
                (
                    actual.wYear,
                    actual.wMonth,
                    actual.wDay,
                    actual.wHour,
                    actual.wMinute,
                    actual.wSecond,
                    actual.wMilliseconds
                ),
                (
                    expected.wYear,
                    expected.wMonth,
                    expected.wDay,
                    expected.wHour,
                    expected.wMinute,
                    expected.wSecond,
                    expected.wMilliseconds
                ),
                "{utc}"
            );
            assert_eq!(local_file_time(utc.into()), Some(wall_clock(local)));
        }
    }
}
