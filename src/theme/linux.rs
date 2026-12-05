use std::collections::HashMap;

use gio::glib::{Variant, variant::ToVariant};

use super::{SystemColors, srgb_bytes};

const APPEARANCE: &str = "org.freedesktop.appearance";
type Namespaces = HashMap<String, HashMap<String, Variant>>;

pub(super) fn read_system() -> Option<SystemColors> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let reply = bus
        .call_sync(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadAll",
            Some(&(vec![APPEARANCE],).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            750,
            gio::Cancellable::NONE,
        )
        .ok()?;
    parse_colors(&reply)
}

fn parse_colors(reply: &Variant) -> Option<SystemColors> {
    let (namespaces,) = reply.get::<(Namespaces,)>()?;
    let Some(appearance) = namespaces.get(APPEARANCE) else {
        return Some(SystemColors::default());
    };
    let dark = match appearance.get("color-scheme").and_then(Variant::get::<u32>) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    };
    let accent = appearance
        .get("accent-color")
        .and_then(Variant::get::<(f64, f64, f64)>)
        .and_then(|(red, green, blue)| srgb_bytes([red, green, blue]));
    Some(SystemColors { dark, accent })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a private session bus with a fixture Settings portal"]
    fn settings_portal_reads_appearance_in_an_isolated_session() {
        assert!(
            std::env::var_os("ATOMIMAGEVIEWER_TEST_SETTINGS_PORTAL").is_some(),
            "run only with the fixture portal on a private session bus"
        );
        assert_eq!(
            read_system(),
            Some(SystemColors {
                dark: Some(false),
                accent: Some([26, 128, 230]),
            })
        );
    }

    #[test]
    fn portal_defaults_unknown_scheme_and_out_of_range_accent_independently() {
        fn reply(scheme: u32, accent: (f64, f64, f64)) -> Variant {
            (HashMap::from([(
                APPEARANCE.to_owned(),
                HashMap::from([
                    ("color-scheme".to_owned(), scheme.to_variant()),
                    ("accent-color".to_owned(), accent.to_variant()),
                ]),
            )]),)
                .to_variant()
        }
        assert_eq!(
            parse_colors(&reply(1, (0.0, 0.5, 1.0))),
            Some(SystemColors {
                dark: Some(true),
                accent: Some([0, 128, 255])
            }),
        );
        assert_eq!(
            parse_colors(&reply(2, (0.0, f64::NAN, 1.0))),
            Some(SystemColors {
                dark: Some(false),
                accent: None
            }),
        );
        assert_eq!(
            parse_colors(&reply(3, (0.0, 1.1, 1.0))),
            Some(SystemColors::default()),
        );
        assert_eq!(parse_colors(&"invalid".to_variant()), None);
    }
}
