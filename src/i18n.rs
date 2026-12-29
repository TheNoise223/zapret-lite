use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

const LANG_UNSET: u8 = 0;
const LANG_RU: u8 = 1;
const LANG_EN: u8 = 2;

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(LANG_UNSET);
static SYSTEM_LANG: OnceLock<Lang> = OnceLock::new();

#[cfg(windows)]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LangMode {
    #[default]
    System,
    Ru,
    En,
}

impl LangMode {
    pub const ALL: [LangMode; 3] = [LangMode::System, LangMode::Ru, LangMode::En];

    pub fn label(self) -> &'static str {
        match self {
            LangMode::System => tr("Системный", "System"),
            LangMode::Ru => "Русский",
            LangMode::En => "English",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            LangMode::System => match system_lang() {
                Lang::Ru => "RU*",
                Lang::En => "EN*",
            },
            LangMode::Ru => "RU",
            LangMode::En => "EN",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

pub fn system_lang() -> Lang {
    *SYSTEM_LANG.get_or_init(|| {
        #[cfg(windows)]
        {
            // PRIMARYLANGID(langid) == langid & 0x03FF; LANG_RUSSIAN == 0x19
            let langid = unsafe { GetUserDefaultUILanguage() };
            if (langid & 0x03FF) == 0x19 {
                Lang::Ru
            } else {
                Lang::En
            }
        }
        #[cfg(not(windows))]
        {
            Lang::En
        }
    })
}

pub fn resolve_lang(mode: LangMode) -> Lang {
    match mode {
        LangMode::System => system_lang(),
        LangMode::Ru => Lang::Ru,
        LangMode::En => Lang::En,
    }
}

pub fn set_lang(lang: Lang) {
    let val = match lang {
        Lang::Ru => LANG_RU,
        Lang::En => LANG_EN,
    };
    ACTIVE_LANG.store(val, Ordering::Relaxed);
}

pub fn set_lang_mode(mode: LangMode) {
    set_lang(resolve_lang(mode));
}

pub fn current_lang() -> Lang {
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        LANG_RU => Lang::Ru,
        LANG_EN => Lang::En,
        _ => {
            let lang = system_lang();
            set_lang(lang);
            lang
        }
    }
}

#[inline]
pub fn is_en() -> bool {
    current_lang() == Lang::En
}

#[inline]
pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        ru
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_mode_switching_and_serde_roundtrip() {
        let prev = current_lang();

        assert_eq!(resolve_lang(LangMode::Ru), Lang::Ru);
        assert_eq!(resolve_lang(LangMode::En), Lang::En);
        assert_eq!(resolve_lang(LangMode::System), system_lang());

        set_lang_mode(LangMode::En);
        assert!(is_en());
        assert_eq!(tr("Привет", "Hello"), "Hello");

        set_lang_mode(LangMode::Ru);
        assert!(!is_en());
        assert_eq!(tr("Привет", "Hello"), "Привет");

        let json = serde_json::to_string(&LangMode::En).unwrap();
        assert_eq!(json, "\"en\"");
        let parsed: LangMode = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, LangMode::En);

        set_lang(prev);
    }
}
