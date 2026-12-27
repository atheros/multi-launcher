use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};

pub const LANGUAGES: [(&str, &str); 10] = [
    ("en", "English"),
    ("pl", "Polski"),
    ("fr", "Français"),
    ("uk", "Українська"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("zh-CN", "简体中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

type Row = [&'static str; LANGUAGES.len()];
static MESSAGES: LazyLock<HashMap<&'static str, Row>> = LazyLock::new(|| {
    let mut messages = HashMap::new();
    let mut lines = include_str!("../locales/messages.tsv").lines();
    assert_eq!(
        lines.next().unwrap().split('\t').collect::<Vec<_>>(),
        LANGUAGES.map(|l| l.0)
    );
    for line in lines {
        let row: Row = line
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .expect("translation column count");
        assert!(
            messages.insert(row[0], row).is_none(),
            "duplicate message {}",
            row[0]
        );
    }
    messages
});

// The launcher has one workspace. Background tasks can also report localized errors.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn language(code: &str) -> usize {
    LANGUAGES
        .iter()
        .position(|l| l.0 == code)
        .unwrap_or_default()
}

pub fn select(code: &str) {
    let index = language(code);
    CURRENT.store(index, Ordering::Relaxed);
    gpui_component::set_locale(LANGUAGES[index].0);
}

pub fn tr(key: &str) -> &str {
    let index = CURRENT.load(Ordering::Relaxed);
    if index == 0 {
        return key;
    }
    MESSAGES.get(key).map_or(key, |row| row[index])
}

pub fn interpolate(key: &str, values: &[&dyn std::fmt::Display]) -> String {
    use std::fmt::Write;
    let mut parts = tr(key).split("{}");
    let mut result = parts.next().unwrap().to_owned();
    for (value, part) in values.iter().zip(parts) {
        write!(&mut result, "{value}{part}").unwrap();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_complete() {
        assert_eq!(language("unknown"), 0);
        for (code, _) in LANGUAGES {
            assert_eq!(LANGUAGES[language(code)].0, code);
        }
        for row in MESSAGES.values() {
            for message in row {
                assert!(!message.trim().is_empty(), "{}", row[0]);
                assert_eq!(
                    message.matches("{}").count(),
                    row[0].matches("{}").count(),
                    "{message}"
                );
            }
        }
        assert_eq!(MESSAGES["Settings"][language("pl")], "Ustawienia");
    }
}
