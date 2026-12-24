//! Native workers and CLI share the GUI language override. Network and IPC
//! payloads never use this module.
use std::sync::OnceLock;

static ENGLISH: OnceLock<bool> = OnceLock::new();

/// Use the language chosen by the GUI, or the current Windows display language
/// when the worker is run independently.
pub fn english() -> bool {
    *ENGLISH.get_or_init(
        || match std::env::var("MIRRORAGE_UI_LANGUAGE").ok().as_deref() {
            Some("en") | Some("en-US") => true,
            Some("zh") | Some("zh-CN") => false,
            _ => system_english(),
        },
    )
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn system_english() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Primary language ID 0x04 is Chinese; the GUI supports Simplified Chinese
    // and English. Use English when the display language isn't Chinese.
    unsafe { GetUserDefaultUILanguage() & 0x03ff != 0x04 }
}

#[cfg(not(windows))]
fn system_english() -> bool {
    !["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
        .is_some_and(|value| value.starts_with("zh"))
}

/// Choose a message without changing any machine-readable value.
pub fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { zh }
}

/// Choose both format literals at compile time, retaining Rust's format
/// checking and captured variables (including anyhow and output macros).
#[macro_export]
macro_rules! loc {
    (write, $target:expr, $zh:literal, $en:literal $(, $($args:tt)*)?) => {{
        if $crate::locale::english() { write!($target, $en $(, $($args)*)?) }
        else { write!($target, $zh $(, $($args)*)?) }
    }};
    (writeln, $target:expr, $zh:literal, $en:literal $(, $($args:tt)*)?) => {{
        if $crate::locale::english() { writeln!($target, $en $(, $($args)*)?) }
        else { writeln!($target, $zh $(, $($args)*)?) }
    }};
    (ensure, $cond:expr, $zh:literal, $en:literal $(, $($args:tt)*)?) => {{
        if $crate::locale::english() {
            ensure!($cond, $en $(, $($args)*)?);
        } else {
            ensure!($cond, $zh $(, $($args)*)?);
        }
    }};
    ($($macro_name:ident)::+, $zh:literal, $en:literal $(, $($args:tt)*)?) => {{
        if $crate::locale::english() {
            $($macro_name)::+!($en $(, $($args)*)?)
        } else {
            $($macro_name)::+!($zh $(, $($args)*)?)
        }
    }};
}
