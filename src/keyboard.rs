use std::sync::LazyLock;

pub(crate) struct Keyboard {
    pub label: &'static str,
    pub console: &'static str,
    pub desktop: &'static str,
    pub unlock: &'static str,
    search: String,
}

// The live image may omit the XKB registry and ISO names. Keep the resolved
// xkeyboard-config 2.49 and kbd 2.10 choices alongside the installer.
pub(crate) static KEYBOARDS: LazyLock<Vec<Keyboard>> = LazyLock::new(|| {
    include_str!("keyboards.tsv")
        .lines()
        .map(|line| {
            let [label, console, desktop, unlock, aliases]: [&str; 5] = line
                .split('\t')
                .collect::<Vec<_>>()
                .try_into()
                .expect("keyboard catalog");
            let code = desktop.strip_prefix("us,").unwrap_or(desktop);
            Keyboard {
                label,
                console,
                desktop,
                unlock,
                search: format!("{label} {code} {aliases}").to_lowercase(),
            }
        })
        .collect()
});

pub(crate) fn matches(query: &str) -> impl Iterator<Item = (usize, &'static Keyboard)> {
    let query = query.to_lowercase();
    KEYBOARDS
        .iter()
        .enumerate()
        .filter(move |(_, k)| query.split_whitespace().all(|word| k.search.contains(word)))
}

pub(crate) fn suggested(locale: &str, fallback: &str) -> usize {
    let mut parts = locale.split('-');
    let language = parts.next().unwrap_or_default();
    let region = parts.find(|part| part.len() == 2);
    let code = match (language, region) {
        ("fr", Some("CA")) => "ca",
        ("en", Some("CA")) => "us",
        ("fr", Some("CH")) => "ch(fr)",
        ("pt", None) => fallback,
        (_, Some(country)) => include_str!("keyboard_regions.tsv")
            .lines()
            .filter_map(|row| row.split_once('\t'))
            .find_map(|(region, code)| (country == region).then_some(code))
            .unwrap_or(fallback),
        _ => fallback,
    };
    for_layout(code).unwrap_or(0)
}

pub(crate) fn for_layout(code: &str) -> Option<usize> {
    KEYBOARDS
        .iter()
        .position(|k| k.desktop.strip_prefix("us,").unwrap_or(k.desktop) == code)
}

impl Keyboard {
    pub(crate) fn note(&self, app: &crate::Installer) -> String {
        if self.desktop.starts_with("us,") {
            app.tr("Use English (US) for disk unlock and your username. Alt + Shift switches layouts outside disk unlock.").into()
        } else if self.desktop != self.unlock {
            let name = KEYBOARDS
                .iter()
                .find(|k| k.desktop == self.unlock)
                .expect("unlock layout")
                .label;
            app.trf(
                "No matching console layout. Use {0} for the disk passphrase and at boot.",
                &[name],
            )
        } else {
            app.trf(
                "Disk unlock uses the {0} console map. Some symbols may differ.",
                &[self.console],
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_has_valid_unlock_targets_and_language_defaults() {
        assert_eq!(KEYBOARDS[0].desktop, "us");
        for (locale, expected) in [
            ("en-GB", "gb"),
            ("hu-HU", "hu"),
            ("es-MX", "latam"),
            ("ar-SA", "us,ara"),
            ("fr-CH", "ch(fr)"),
            ("ru-RU", "us,ru"),
            ("hi-IN", "us,in"),
            ("bn-IN", "us,in"),
        ] {
            assert_eq!(KEYBOARDS[suggested(locale, "us")].desktop, expected);
        }
        for k in KEYBOARDS.iter() {
            assert!(
                KEYBOARDS
                    .iter()
                    .any(|u| u.desktop == k.unlock && u.console == k.console),
                "{}",
                k.desktop
            );
        }
        for (_, _, code, _) in crate::system::LANGUAGES {
            assert!(for_layout(code).is_some(), "{code}");
        }
        for code in ["ru", "ua", "gr", "ara", "il", "th", "in", "jp(kana)"] {
            assert!(
                KEYBOARDS
                    .iter()
                    .any(|k| k.desktop == format!("us,{code}") && k.console == "us"),
                "{code}"
            );
        }
        assert!(matches("Magyar qwerty").any(|(_, k)| k.desktop == "hu(qwerty)"));
    }
}
