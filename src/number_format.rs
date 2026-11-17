use std::sync::OnceLock;

struct Grouping {
    sizes: Vec<usize>,
    repeat: bool,
    separator: String,
}

impl Grouping {
    fn parse(pattern: &str, separator: String) -> Option<Self> {
        let parts: Vec<_> = pattern.split(';').collect();
        let mut sizes = Vec::new();
        let mut repeat = false;
        for (index, part) in parts.iter().enumerate() {
            let size: usize = part.parse().ok()?;
            if size == 0 {
                if index + 1 != parts.len() {
                    return None;
                }
                repeat = !sizes.is_empty();
            } else if size <= 9 {
                sizes.push(size);
            } else {
                return None;
            }
        }
        Some(Self {
            sizes,
            repeat,
            separator,
        })
    }

    fn format(&self, value: u64) -> String {
        let digits = value.to_string();
        if self.separator.is_empty() || self.sizes.is_empty() {
            return digits;
        }
        let mut ends = Vec::new();
        let mut remaining = digits.len();
        let mut index = 0;
        while let Some(&size) = self
            .sizes
            .get(index)
            .or_else(|| self.repeat.then(|| self.sizes.last()).flatten())
        {
            if remaining <= size {
                break;
            }
            remaining -= size;
            ends.push(remaining);
            index += 1;
        }
        let mut out = String::new();
        let mut start = 0;
        for &end in ends.iter().rev() {
            out.push_str(&digits[start..end]);
            out.push_str(&self.separator);
            start = end;
        }
        out.push_str(&digits[start..]);
        out
    }
}

fn locale_grouping() -> Grouping {
    #[cfg(all(windows, feature = "gui"))]
    {
        use windows::{
            Win32::Globalization::{GetLocaleInfoEx, LOCALE_SGROUPING, LOCALE_STHOUSAND},
            core::PCWSTR,
        };
        fn query(kind: u32) -> Option<String> {
            // A null locale name means the user's current locale, including overrides.
            let mut buffer = [0u16; 128];
            let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
            (len > 0).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
        }
        if let (Some(pattern), Some(separator)) = (query(LOCALE_SGROUPING), query(LOCALE_STHOUSAND))
            && let Some(grouping) = Grouping::parse(&pattern, separator)
        {
            return grouping;
        }
    }
    Grouping::parse("3;0", " ".into()).unwrap()
}

/// Formats one decimal using the user's configured decimal separator.
#[cfg(feature = "gui")]
pub fn one_decimal(value: f32) -> String {
    #[cfg(windows)]
    let separator = {
        use windows::{
            Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL},
            core::PCWSTR,
        };
        let mut buffer = [0u16; 32];
        let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SDECIMAL, Some(&mut buffer)) };
        if len > 0 {
            String::from_utf16_lossy(&buffer[..len as usize - 1])
        } else {
            ".".into()
        }
    };
    #[cfg(not(windows))]
    let separator = ".".to_owned();
    format!("{value:.1}").replace('.', &separator)
}

/// Formats an integer using the user's Windows grouping preferences, cached once.
pub fn integer(value: u64) -> String {
    static GROUPING: OnceLock<Grouping> = OnceLock::new();
    GROUPING.get_or_init(locale_grouping).format(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_numbers_with_locale_patterns_and_unicode_separators() {
        let standard = Grouping::parse("3;0", "\u{202f}".into()).unwrap();
        assert_eq!(standard.format(123456789), "123\u{202f}456\u{202f}789");
        assert_eq!(standard.format(13), "13");
        let indian = Grouping::parse("3;2;0", ",".into()).unwrap();
        assert_eq!(indian.format(123456789), "12,34,56,789");
        assert_eq!(
            Grouping::parse("0", ",".into()).unwrap().format(123456),
            "123456"
        );
        assert_eq!(
            Grouping::parse("3", ",".into()).unwrap().format(123456789),
            "123456,789"
        );
        assert!(Grouping::parse("3;0;2", ",".into()).is_none());
    }
}
