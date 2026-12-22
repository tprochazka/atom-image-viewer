//! Application language and embedded Fluent message catalogs.
use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        LazyLock, OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguagePreference {
    #[default]
    System,
    Czech,
    English,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Language {
    English,
    Czech,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(if cfg!(test) {
    Language::Czech as u8
} else {
    Language::English as u8
});

pub(crate) fn set_language(preference: LanguagePreference) {
    let language = match preference {
        LanguagePreference::System if system_uses_czech() => Language::Czech,
        LanguagePreference::Czech => Language::Czech,
        LanguagePreference::System | LanguagePreference::English => Language::English,
    };
    LANGUAGE.store(language as u8, Ordering::Relaxed);
}

#[cfg(feature = "gui")]
pub(crate) fn is_czech() -> bool {
    LANGUAGE.load(Ordering::Relaxed) == Language::Czech as u8
}

fn system_uses_czech() -> bool {
    #[cfg(all(windows, feature = "gui"))]
    {
        // The primary LANGID is independent of the keyboard and regional formats.
        is_czech_ui_language(unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() })
    }
    #[cfg(all(target_os = "macos", feature = "gui"))]
    {
        // Finder-launched applications may have no LANG or LC_MESSAGES.
        if let Some(primary) = objc2::rc::autoreleasepool(|_| {
            objc2_foundation::NSLocale::preferredLanguages()
                .firstObject()
                .map(|language| language.to_string())
        }) {
            return is_czech_locale(&primary);
        }
    }
    #[cfg(all(target_os = "linux", feature = "gui"))]
    {
        // Desktop language can differ from regional formats. GLib orders the
        // preferences used by native dialogs, including a LANGUAGE list.
        gio::glib::language_names()
            .first()
            .is_some_and(|locale| is_czech_locale(locale.as_str()))
    }
    #[cfg(not(all(any(windows, target_os = "linux"), feature = "gui")))]
    {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|key| std::env::var(key).ok())
            .find(|value| !value.is_empty())
            .is_some_and(|locale| is_czech_locale(&locale))
    }
}

#[cfg(any(not(all(windows, feature = "gui")), test))]
fn is_czech_locale(locale: &str) -> bool {
    locale
        .split(['-', '_', '.', '@'])
        .next()
        .is_some_and(|language| {
            language.eq_ignore_ascii_case("cs") || language.eq_ignore_ascii_case("sk")
        })
}

#[cfg(all(windows, feature = "gui"))]
fn is_czech_ui_language(language_id: u16) -> bool {
    matches!(language_id & 0x03ff, 0x05 | 0x1b)
}

struct Messages {
    language: &'static str,
    source: &'static str,
    bundle: OnceLock<FluentBundle<FluentResource>>,
    plain: HashMap<&'static str, &'static str>,
}

impl Messages {
    fn load(language: &'static str, source: &'static str) -> Self {
        let plain = source
            .lines()
            .filter_map(|line| {
                let (id, value) = line.split_once(" = ")?;
                // Plain one-line messages need neither parsing nor allocation per frame.
                (!line.starts_with(char::is_whitespace)
                    && !line.starts_with('#')
                    && !value.contains('{'))
                .then_some((id, value))
            })
            .collect();
        Self {
            language,
            source,
            bundle: OnceLock::new(),
            plain,
        }
    }

    fn bundle(&self) -> &FluentBundle<FluentResource> {
        self.bundle.get_or_init(|| {
            let mut bundle = FluentBundle::new_concurrent(vec![
                self.language.parse().expect("catalog language"),
            ]);
            bundle.set_use_isolating(false);
            bundle
                .add_resource(
                    FluentResource::try_new(self.source.to_owned())
                        .expect("valid embedded Fluent source"),
                )
                .expect("unique Fluent IDs");
            bundle
        })
    }

    fn resolve(&self, id: &str, args: &FluentArgs<'_>) -> Option<String> {
        let bundle = self.bundle();
        let pattern = bundle.get_message(id)?.value()?;
        let mut errors = Vec::new();
        let text = bundle.format_pattern(pattern, Some(args), &mut errors);
        debug_assert!(errors.is_empty(), "{id}: {errors:?}");
        Some(text.into_owned())
    }
}

static CZECH: LazyLock<Messages> =
    LazyLock::new(|| Messages::load("cs", include_str!("../locales/cs.ftl")));
static EN: LazyLock<Messages> =
    LazyLock::new(|| Messages::load("en", include_str!("../locales/en.ftl")));

pub(crate) fn english() -> bool {
    LANGUAGE.load(Ordering::Relaxed) == Language::English as u8
}

#[cfg(all(windows, feature = "gui"))]
pub(crate) fn windows_locale() -> windows::core::PCWSTR {
    if english() {
        windows::core::w!("en-US")
    } else {
        windows::core::w!("cs-CZ")
    }
}

fn current() -> &'static Messages {
    if english() { &EN } else { &CZECH }
}

pub(crate) fn text(id: &'static str) -> &'static str {
    current()
        .plain
        .get(id)
        .or_else(|| EN.plain.get(id))
        .copied()
        .unwrap_or(id)
}

pub(crate) fn format(id: &'static str, values: &[(&str, String)]) -> String {
    let mut args = FluentArgs::with_capacity(values.len());
    for (name, value) in values {
        args.set(*name, Cow::Borrowed(value.as_str()));
    }
    current().resolve(id, &args).unwrap_or_else(|| id.into())
}

pub(crate) fn count(id: &'static str, count: u64) -> String {
    let mut args = FluentArgs::with_capacity(2);
    args.set("count", count);
    args.set("number", crate::number_format::integer(count));
    current().resolve(id, &args).unwrap_or_else(|| id.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags_select_czech_only_for_czech_or_slovak() {
        for tag in ["cs-CZ", "cs_CZ.UTF-8", "sk-SK", "SK", "cs@euro"] {
            assert!(super::is_czech_locale(tag), "{tag}");
        }
        for tag in ["", "C", "en-CZ", "fr-FR", "skipped"] {
            assert!(!super::is_czech_locale(tag), "{tag}");
        }
    }

    #[cfg(all(target_os = "linux", feature = "gui"))]
    #[test]
    fn linux_uses_the_primary_desktop_language_before_regional_locale() {
        const EXPECT_CZECH: &str = "ATOMIMAGEVIEWER_TEST_EXPECT_CZECH";
        if let Some(expected) = std::env::var_os(EXPECT_CZECH) {
            assert_eq!(system_uses_czech(), expected == "yes");
            return;
        }
        // The GLib lookup uses the process locale. Give each case its own
        // environment so tests running in parallel cannot change the result.
        for (locale, preference, czech) in [
            ("de_DE.UTF-8", "sk:de", "yes"),
            ("cs_CZ.UTF-8", "de:cs", "no"),
            ("cs_CZ.UTF-8", "", "yes"),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "localization::tests::linux_uses_the_primary_desktop_language_before_regional_locale",
                ])
                .env("LC_ALL", locale)
                .env("LANGUAGE", preference)
                .env(EXPECT_CZECH, czech)
                .output()
                .unwrap();
            assert!(output.status.success(), "{locale}/{preference}: {output:?}");
        }
    }

    #[cfg(all(target_os = "macos", feature = "gui"))]
    #[test]
    fn macos_uses_the_primary_foundation_language_before_regional_locale() {
        const EXPECT_CZECH: &str = "ATOMIMAGEVIEWER_TEST_EXPECT_CZECH";
        if let Some(expected) = std::env::var_os(EXPECT_CZECH) {
            assert_eq!(system_uses_czech(), expected == "yes");
            return;
        }
        // Foundation reads these per-process overrides from the command line.
        // Leave the host's language preferences and other tests untouched.
        for (languages, region, locale, expected) in [
            ("(sk,de)", "de_DE", "de_DE.UTF-8", "yes"),
            ("(cs,en)", "en_US", "en_US.UTF-8", "yes"),
            ("(de,cs)", "cs_CZ", "cs_CZ.UTF-8", "no"),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "localization::tests::macos_uses_the_primary_foundation_language_before_regional_locale",
                    "--",
                    "-AppleLanguages",
                    languages,
                    "-AppleLocale",
                    region,
                ])
                .env("LC_ALL", locale)
                .env(EXPECT_CZECH, expected)
                .output()
                .unwrap();
            assert!(output.status.success(), "{languages}/{region}: {output:?}");
        }
    }

    #[test]
    fn both_catalogs_have_the_same_message_ids() {
        fn ids(source: &str) -> std::collections::BTreeSet<&str> {
            source
                .lines()
                .filter(|line| !line.starts_with(char::is_whitespace) && !line.starts_with('#'))
                .filter_map(|line| line.split_once(" = ").map(|(id, _)| id))
                .collect()
        }
        assert_eq!(
            ids(include_str!("../locales/cs.ftl")),
            ids(include_str!("../locales/en.ftl")),
        );
        assert!(CZECH.bundle().has_message("settings"));
        assert!(EN.bundle().has_message("settings"));
        assert_eq!(CZECH.plain["settings"], "Nastavení");
        assert_eq!(EN.plain["settings"], "Settings");
    }

    #[test]
    fn fluent_applies_czech_and_english_cardinal_rules() {
        for (count, czech, english) in [
            (0, "0 souborů", "0 files"),
            (1, "1 soubor", "1 file"),
            (2, "2 soubory", "2 files"),
            (4, "4 soubory", "4 files"),
            (5, "5 souborů", "5 files"),
            (21, "21 souborů", "21 files"),
        ] {
            let mut args = FluentArgs::new();
            args.set("count", count);
            args.set("number", count.to_string());
            assert_eq!(CZECH.resolve("file-count", &args).as_deref(), Some(czech));
            assert_eq!(EN.resolve("file-count", &args).as_deref(), Some(english));
        }
        let mut args = FluentArgs::new();
        args.set("count", 2.5);
        args.set("number", "2,5");
        assert_eq!(
            CZECH.resolve("file-count", &args).as_deref(),
            Some("2,5 souboru")
        );
    }

    #[test]
    fn language_preferences_round_trip_and_default_to_system() {
        let legacy: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.language, LanguagePreference::System);
        for preference in [
            LanguagePreference::System,
            LanguagePreference::Czech,
            LanguagePreference::English,
        ] {
            let encoded = serde_json::to_string(&preference).unwrap();
            assert_eq!(
                serde_json::from_str::<LanguagePreference>(&encoded).unwrap(),
                preference
            );
        }
    }

    #[cfg(all(windows, feature = "gui"))]
    #[test]
    fn only_czech_and_slovak_system_ui_use_czech() {
        assert!(is_czech_ui_language(0x0405));
        assert!(is_czech_ui_language(0x041b));
        for id in [0x0409, 0x0809, 0x0407, 0x0415, 0x0411] {
            assert!(!is_czech_ui_language(id));
        }
    }
}
