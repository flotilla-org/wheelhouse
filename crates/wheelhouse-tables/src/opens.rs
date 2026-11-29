//! A subject's opens: the Facets its row, and the rows that are its Facets,
//! describe, as Wheelhouse's recipes (`suggested_layout.rs`). Its first
//! reachable command is its primary; each other open is a Slot of its
//! Suggested Layout showing the subject's Facet of that name.

use std::collections::BTreeSet;

use binnacle_described::{DescribedSource, Opening, RowFacet, Wire};
use wheelhouse_core::suggested_layout::PRIMARY_SLOT;
use wheelhouse_core::{EntityRef, MetadataValue};

use crate::subjects::{compared, text, Facts};

const KEY_RECIPE: &str = "action.primary.recipe";
const KEY_PRIMARY_LABEL: &str = "action.primary.label";

/// One way to open a subject: a Facet read in a row.
pub(crate) struct Open {
    /// The name a menu shows, if the description gives one.
    label: Option<String>,
    recipe: String,
    /// The recipe's fields, or the command line.
    opening: Recipe,
    reachable: bool,
    /// The row it was read in, the instance it opens.
    target: String,
    /// Read in the subject's own row.
    pub(crate) own: bool,
}

enum Recipe {
    Fields(Vec<(String, String)>),
    Command(Vec<String>),
}

impl Open {
    pub(crate) fn read(table: &str, source: &DescribedSource, row: binnacle_core::Key, facet: &RowFacet<'_>, own: bool) -> Open {
        let key = (source.schema().into_iter().flat_map(|s| s.primary_key.iter()))
            .filter_map(|field| compared(source.cell(row, source.column_key(field)?)?));
        let opening = match &facet.opening {
            Opening::Command(argv) => Recipe::Command(argv.clone()),
            Opening::Endpoint(fields) => Recipe::Fields(
                (fields.iter())
                    .filter_map(|(field, value)| match value {
                        Wire::Text(text) => Some(((*field).to_owned(), text.clone())),
                        _ => None,
                    })
                    .collect(),
            ),
        };
        Open {
            label: facet.facet.label.clone(),
            recipe: facet.facet.recipe.clone(),
            opening,
            reachable: facet.reachable,
            target: std::iter::once(table.to_owned()).chain(key).collect::<Vec<_>>().join("/"),
            own,
        }
    }

    fn command(&self) -> Option<&[String]> {
        match &self.opening {
            Recipe::Command(argv) if self.reachable && self.recipe == "command" && !argv.is_empty() => Some(argv),
            _ => None,
        }
    }
}

/// A subject's opens as its facts. A reachable open's Slot is ready, and
/// the core reads its recipe from its fields; one it has no recipe for is
/// unavailable there.
pub(crate) fn publish_opens(subject: &(String, String), opens: Vec<Open>, facts: &mut Facts) {
    let primary = opens.iter().position(|open| open.command().is_some());
    if let Some(open) = primary.map(|at| &opens[at]) {
        let argv = open.command().expect("found above");
        facts.insert(KEY_RECIPE.into(), text(&argv.iter().map(|word| shell_word(word)).collect::<Vec<_>>().join(" ")));
        if let Some(label) = &open.label {
            facts.insert(KEY_PRIMARY_LABEL.into(), text(label));
        }
    }
    let mut slots = Vec::new();
    for (at, open) in opens.iter().enumerate() {
        if Some(at) == primary {
            continue;
        }
        let key = slot_key(open.label.as_deref().unwrap_or(&open.recipe), &slots);
        let at = |field: &str| format!("layout.slot.{key}.{field}");
        facts.insert(at("entity"), MetadataValue::EntityRefs(vec![EntityRef::new("", &subject.0, &subject.1)]));
        facts.insert(at("facet"), text(&key));
        facts.insert(at("target"), text(&open.target));
        facts.insert(at("state"), text(if open.reachable { "ready" } else { "unavailable" }));
        for (field, value) in recipe_facts(&open.recipe, &open.opening) {
            facts.insert(at(&field), text(&value));
        }
        slots.push(key);
    }
    if !slots.is_empty() {
        facts.insert("layout.version".into(), text(&slots.join(",")));
        facts.insert("layout.slots".into(), MetadataValue::StringList(slots));
    }
}

/// A Facet's recipe as a Slot's facts: a Facet names its recipe's fields
/// as Wheelhouse's recipes do, so they pass as they are, and a command's
/// line is its `argv`. A `cleat-session` Facet names the session's host
/// and pool, which Wheelhouse opens no Cleat by, so its Slot has no recipe
/// the core reads.
fn recipe_facts(recipe: &str, opening: &Recipe) -> Vec<(String, String)> {
    let kind = ("kind".to_owned(), recipe.to_owned());
    match opening {
        Recipe::Command(argv) => {
            std::iter::once(kind).chain(argv.iter().enumerate().map(|(n, word)| (format!("argv.{n}"), word.clone()))).collect()
        }
        Recipe::Fields(fields) => std::iter::once(kind).chain(fields.iter().cloned()).collect(),
    }
}

/// A Slot key for an open named `name`: lower case, any other character
/// `-`, with a number after a key already `taken`, or the primary's.
fn slot_key(name: &str, taken: &[String]) -> String {
    let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let mut base: String = base.trim_matches('-').chars().take(56).collect();
    if base.is_empty() {
        base = "open".into();
    }
    let taken: BTreeSet<&str> = taken.iter().map(String::as_str).chain([PRIMARY_SLOT]).collect();
    let mut key = base.clone();
    let mut n = 2;
    while taken.contains(key.as_str()) {
        key = format!("{base}-{n}");
        n += 1;
    }
    key
}

/// `word` as a shell reads it back as one word.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    match plain {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_keys_are_ids_and_never_the_primary() {
        assert_eq!(slot_key("Terminal", &[]), "terminal");
        assert_eq!(slot_key("Open in browser!", &[]), "open-in-browser");
        assert_eq!(slot_key("primary", &[]), "primary-2");
        assert_eq!(slot_key("—", &[]), "open");
        assert_eq!(slot_key("Terminal", &["terminal".to_owned()]), "terminal-2");
    }

    #[test]
    fn a_command_line_quotes_only_the_words_a_shell_would_split() {
        let line: Vec<String> = ["flotilla", "attach", "host:a/convoy:b%23c", "it's here"].iter().map(|w| shell_word(w)).collect();
        assert_eq!(line.join(" "), "flotilla attach host:a/convoy:b%23c 'it'\\''s here'");
    }
}
