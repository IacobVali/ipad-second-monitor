//! The app's texts in the user's language. The English text is the key, so what isn't translated shows in English.
use crate::system;
use std::{collections::HashMap, sync::{OnceLock, atomic::{AtomicUsize, Ordering::Relaxed}}};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

const SETTING: &str = "language";
/// Each with Windows' number for it and its own name.
pub const LANGUAGES: [(&str, u16, &str); 6] = [
    ("en", 0x09, "English"), ("ro", 0x18, "Română"), ("de", 0x07, "Deutsch"),
    ("fr", 0x0C, "Français"), ("es", 0x0A, "Español"), ("it", 0x10, "Italiano"),
];
/// Pairs of lines: the English text and the translation, with an empty line between the pairs.
const TEXTS: [&str; 5] = [
    include_str!("../lang/ro.txt"), include_str!("../lang/de.txt"), include_str!("../lang/fr.txt"),
    include_str!("../lang/es.txt"), include_str!("../lang/it.txt"),
];

static NOW: AtomicUsize = AtomicUsize::new(0);
static TABLES: [OnceLock<HashMap<&str, &str>>; 5] = [const { OnceLock::new() }; 5];

/// The chosen language's place in `LANGUAGES`; none while the app follows Windows.
pub fn chosen() -> Option<usize> {
    let saved = system::setting(SETTING);
    LANGUAGES.iter().position(|(code, ..)| *code == saved)
}

pub fn choose(language: Option<usize>) {
    system::set_setting(SETTING, language.map_or("", |i| LANGUAGES[i].0));
    refresh();
}

/// Takes over the setting, which the other window can change. Gives the language's place in `LANGUAGES`.
pub fn refresh() -> usize {
    // The lower bits are the language, the others the country.
    let windows = || LANGUAGES.iter().position(|(_, n, _)| *n == unsafe { GetUserDefaultUILanguage() } & 0x3FF);
    let now = chosen().or_else(windows).unwrap_or(0);
    NOW.store(now, Relaxed);
    now
}

/// The same without looking at the setting.
pub fn now() -> usize {
    NOW.load(Relaxed)
}

fn pairs(all: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    let mut lines = all.lines().filter(|l| !l.is_empty());
    std::iter::from_fn(move || Some((lines.next()?, lines.next()?)))
}

/// This text in the user's language.
pub fn t(text: &'static str) -> &'static str {
    let Some(i) = now().checked_sub(1) else { return text };
    TABLES[i].get_or_init(|| pairs(TEXTS[i]).collect()).get(text).copied().unwrap_or(text)
}

/// Marks a text that `t` translates later, where it is shown.
pub const fn said(text: &'static str) -> &'static str {
    text
}

/// Puts the values in place of each {}, in this order.
pub fn fill(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut parts = text.split("{}");
    let mut all = parts.next().unwrap_or_default().to_owned();
    for (i, part) in parts.enumerate() {
        all += &values.get(i).map_or(String::new(), |v| v.to_string());
        all += part;
    }
    all
}

/// Like `format!`, in the user's language; only with plain {}.
#[macro_export]
macro_rules! say {
    ($text:literal $(, $value:expr)* $(,)?) => { $crate::words::fill($crate::words::t($text), &[$(&$value),*]) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text in the program's own files that is marked for translation.
    fn marked() -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let code = std::fs::read_to_string(file.unwrap().path()).unwrap();
            let code = code.split("#[cfg(test)]\nmod tests").next().unwrap().replace("\r\n", "\n");
            for mark in ["t(\"", "said(\"", "say!(\""] {
                for (at, _) in code.match_indices(mark) {
                    if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let (mut text, mut rest) = (String::new(), code[at + mark.len()..].chars());
                    while let Some(c) = rest.next().filter(|c| *c != '"') {
                        text.push(if c == '\\' { rest.next().unwrap() } else { c });
                    }
                    all.insert(text);
                }
            }
        }
        all
    }

    #[test]
    fn every_language_has_every_text() {
        let marked = marked();
        assert!(marked.len() > 250 && marked.contains("Tap again"));
        for (all, (code, ..)) in TEXTS.iter().zip(&LANGUAGES[1..]) {
            let table: HashMap<_, _> = pairs(all).collect();
            let missing: Vec<_> = marked.iter().filter(|text| !table.contains_key(text.as_str())).collect();
            let old: Vec<_> = table.keys().filter(|text| !marked.contains(**text)).collect();
            assert!(missing.is_empty() && old.is_empty(), "{code}: missing {missing:#?}, no longer used {old:#?}");
            for (english, other) in table {
                assert_eq!(english.matches("{}").count(), other.matches("{}").count(), "{code}: {english}");
            }
        }
    }

    #[test]
    fn values_go_where_the_text_wants_them() {
        assert_eq!(fill("{} von {} GB", &[&1.5, &"16"]), "1.5 von 16 GB");
        assert_eq!(fill("{}?", &[]), "?");
        // A value that looks like a place stays as it is.
        assert_eq!(fill("{} {}", &[&"{}", &2]), "{} 2");
    }
}
