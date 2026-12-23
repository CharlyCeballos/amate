//! Interface texts, read from `locales/`. The files use the simple part of the Fluent syntax.
//!
//! shortcut: no plurals or selectors; switch to `fluent-bundle` with the same files when a text
//! needs them (ADR 0004).

use std::collections::HashMap;

const ENGLISH: &str = include_str!("../locales/en.ftl");
const SPANISH: &str = include_str!("../locales/es.ftl");

pub struct Texts {
    entries: HashMap<&'static str, &'static str>,
}

impl Texts {
    /// Spanish on Spanish systems, English everywhere else.
    pub fn for_system() -> Self {
        let locale = sys_locale::get_locale().unwrap_or_default();
        if locale.to_lowercase().starts_with("es") {
            Self::spanish()
        } else {
            Self::english()
        }
    }

    pub fn english() -> Self {
        Self::parse(ENGLISH)
    }

    pub fn spanish() -> Self {
        Self::parse(SPANISH)
    }

    fn parse(source: &'static str) -> Self {
        let entries = source
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once(" = "))
            .collect();
        Self { entries }
    }

    /// A missing key shows up as itself; the tests keep that from happening.
    pub fn text<'a>(&self, key: &'a str) -> &'a str {
        self.entries.get(key).copied().unwrap_or(key)
    }

    pub fn format(&self, key: &str, arguments: &[(&str, &str)]) -> String {
        // One pass over the template, so an argument that looks like a placeholder stays as it is.
        let mut result = String::new();
        let mut rest = self.text(key);
        while let Some((before, after)) = rest.split_once("{ $") {
            result.push_str(before);
            let Some((name, tail)) = after.split_once(" }") else {
                break;
            };
            let value = arguments.iter().find(|(argument, _)| *argument == name);
            result.push_str(value.map_or(name, |(_, value)| value));
            rest = tail;
        }
        result.push_str(rest);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<&str> {
        let mut names: Vec<&str> = text
            .split("{ $")
            .skip(1)
            .filter_map(|part| part.split_once(" }").map(|(name, _)| name))
            .collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn both_languages_have_the_same_texts_and_arguments() {
        let (english, spanish) = (Texts::english(), Texts::spanish());
        let mut keys: Vec<_> = english.entries.keys().collect();
        let mut other: Vec<_> = spanish.entries.keys().collect();
        keys.sort();
        other.sort();
        assert_eq!(keys, other);
        for key in keys {
            let pair = (english.entries[key], spanish.entries[key]);
            assert_eq!(placeholders(pair.0), placeholders(pair.1), "{key}");
        }
    }

    #[test]
    fn arguments_are_inserted_literally() {
        let texts = Texts::spanish();
        let text = texts.format("status-position", &[("line", "3"), ("column", "{ $line }")]);
        assert_eq!(text, "Línea 3, columna { $line }");
    }
}
