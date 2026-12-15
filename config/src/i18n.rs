//! The language of the program's own interface: the sidebar, the settings,
//! the menu of a tab and what they say (261215).
//!
//! Every text is written in all the languages where it is used, so that a
//! text can't be missing in one of them:
//!
//! ```ignore
//! t!("Cancel", "取消", "取消")                          // &'static str
//! tf!("Saved {name}", "已儲存：{name}", "已保存：{name}")  // String
//! ```
//!
//! The Lua side (`T` in `builtin/wezterm_default.lua`) and the AI script
//! (`T` in `builtin/snip_ai.py`) do the same.

use std::convert::TryFrom;
use wezterm_dynamic::{FromDynamic, ToDynamic};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, FromDynamic, ToDynamic)]
#[dynamic(try_from = "String", into = "String")]
pub enum UiLanguage {
    #[default]
    English,
    TraditionalChinese,
    SimplifiedChinese,
}

impl UiLanguage {
    /// The name used in the configuration and in the names of files
    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::TraditionalChinese => "zh-TW",
            Self::SimplifiedChinese => "zh-CN",
        }
    }
}

impl From<UiLanguage> for String {
    fn from(lang: UiLanguage) -> String {
        lang.tag().to_string()
    }
}

impl From<&UiLanguage> for String {
    fn from(lang: &UiLanguage) -> String {
        lang.tag().to_string()
    }
}

impl TryFrom<String> for UiLanguage {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        match value.as_str() {
            "en" => Ok(Self::English),
            "zh-TW" => Ok(Self::TraditionalChinese),
            "zh-CN" => Ok(Self::SimplifiedChinese),
            _ => Err(format!(
                "unknown language {value:?}, use \"en\", \"zh-TW\" or \"zh-CN\""
            )),
        }
    }
}

/// The language set in the configuration
pub fn ui_language() -> UiLanguage {
    crate::configuration().ui_language
}

/// A fixed text: English, Traditional Chinese, Simplified Chinese
#[macro_export]
macro_rules! t {
    ($en:expr, $tw:expr, $cn:expr $(,)?) => {
        match $crate::ui_language() {
            $crate::UiLanguage::English => $en,
            $crate::UiLanguage::TraditionalChinese => $tw,
            $crate::UiLanguage::SimplifiedChinese => $cn,
        }
    };
}

/// `format!` with a format for each language: English, Traditional Chinese,
/// Simplified Chinese
#[macro_export]
macro_rules! tf {
    ($en:literal, $tw:literal, $cn:literal $(, $($arg:tt)*)?) => {
        match $crate::ui_language() {
            $crate::UiLanguage::English => format!($en $(, $($arg)*)?),
            $crate::UiLanguage::TraditionalChinese => format!($tw $(, $($arg)*)?),
            $crate::UiLanguage::SimplifiedChinese => format!($cn $(, $($arg)*)?),
        }
    };
}
