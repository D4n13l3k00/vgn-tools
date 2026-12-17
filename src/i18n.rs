use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

// Use the primary UI language, not the region or a secondary keyboard layout.
static SYSTEM_RUSSIAN: LazyLock<bool> =
    LazyLock::new(|| is_russian(sys_locale::get_locale().as_deref()));
static RUSSIAN: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(*SYSTEM_RUSSIAN));

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    System,
    En,
    Ru,
}

impl Language {
    pub fn apply(self) {
        RUSSIAN.store(
            match self {
                Self::System => *SYSTEM_RUSSIAN,
                Self::En => false,
                Self::Ru => true,
            },
            Ordering::Relaxed,
        );
    }
}

fn is_russian(locale: Option<&str>) -> bool {
    locale
        .and_then(|tag| tag.split(['-', '_', '.', '@']).next())
        .is_some_and(|language| language.eq_ignore_ascii_case("ru"))
}

pub(crate) fn russian() -> bool {
    RUSSIAN.load(Ordering::Relaxed)
}

// Keep translations paired. Both formats are checked by rustc, but only the
// selected branch evaluates its arguments or allocates a string.
macro_rules! t {
    ($ru:literal, $en:literal $(,)?) => {
        if $crate::i18n::russian() { $ru } else { $en }
    };
}

macro_rules! tf {
    ($ru:literal, $en:literal $($args:tt)*) => {
        if $crate::i18n::russian() {
            format!($ru $($args)*)
        } else {
            format!($en $($args)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_is_selected_by_language_not_region() {
        for locale in ["ru", "ru-RU", "RU_kz.UTF-8", "ru-Cyrl-BY", "ru@cyrillic"] {
            assert!(is_russian(Some(locale)), "{locale}");
        }
    }

    #[test]
    fn english_for_other_languages_or_missing_locale() {
        for locale in [
            None,
            Some(""),
            Some("C"),
            Some("en-US"),
            Some("de_DE"),
            Some("uk-RU"),
            Some("run"),
        ] {
            assert!(!is_russian(locale), "{locale:?}");
        }
    }
}
