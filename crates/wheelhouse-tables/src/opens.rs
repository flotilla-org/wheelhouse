//! A subject's opens: the Facets its row, and the rows that are its Facets,
//! describe, as Wheelhouse's recipes (`suggested_layout.rs`). Its first
//! reachable command is its primary; each other open is a Slot of its
//! Suggested Layout showing the subject's Facet of that name.

use std::collections::BTreeSet;

use binnacle_core::Key;
use binnacle_described::{DescribedSource, Opening, RowFacet, Wire};
use wheelhouse_core::suggested_layout::{CLEAT_PUBLICATION_LABEL, PRIMARY_SLOT};
use wheelhouse_core::MetadataValue;

use crate::subjects::{compared, text, Facts, Subject};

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
    /// Read in the subject's own row, not a row that is its Facet.
    pub(crate) own: bool,
}

enum Recipe {
    Fields(Vec<(String, String)>),
    Command(Vec<String>),
}

impl Open {
    pub(crate) fn read(table: &str, source: &DescribedSource, row: Key, facet: &RowFacet<'_>) -> Open {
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
            own: facet.of.is_none(),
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
pub(crate) fn publish_opens(subject: &Subject, opens: &[&Open], facts: &mut Facts) {
    let primary = opens.iter().position(|open| open.command().is_some());
    if let Some(open) = primary.map(|at| opens[at]) {
        let argv = open.command().expect("found above");
        facts.insert(KEY_RECIPE.into(), text(&argv.iter().map(|word| shell_word(word)).collect::<Vec<_>>().join(" ")));
        if let Some(label) = &open.label {
            facts.insert(KEY_PRIMARY_LABEL.into(), text(label));
        }
    }
    let mut slots = Vec::new();
    for (index, open) in opens.iter().enumerate() {
        if Some(index) == primary {
            continue;
        }
        let key = slot_key(open.label.as_deref().unwrap_or(&open.recipe), &slots);
        let at = |field: &str| format!("layout.slot.{key}.{field}");
        facts.insert(at("entity"), MetadataValue::EntityRefs(vec![subject.entity()]));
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

/// A Facet's recipe as a Slot's facts. A `cleat-session` Facet is opened
/// through the Tender publication of the Cleat daemon serving it, as a
/// `cleat-binding`; without a publication labelled `cleat` (a session in no
/// vessel has only its host's paths) its Slot has no recipe. A command's
/// line is its `argv`; any other Facet names its recipe's fields as
/// Wheelhouse's recipes do, so they pass as they are.
fn recipe_facts(recipe: &str, opening: &Recipe) -> Vec<(String, String)> {
    let kind = |kind: &str| ("kind".to_owned(), kind.to_owned());
    match opening {
        Recipe::Fields(fields) if recipe == "cleat-session" => {
            let field = |name: &str| fields.iter().find(|(field, _)| field == name).map(|(_, value)| value.clone());
            if field("label").as_deref() != Some(CLEAT_PUBLICATION_LABEL) {
                return Vec::new();
            }
            let published = ["scope", "name", "session"].into_iter().filter_map(|name| Some((name.to_owned(), field(name)?)));
            std::iter::once(kind("cleat-binding")).chain(published).collect()
        }
        Recipe::Fields(fields) => std::iter::once(kind(recipe)).chain(fields.iter().cloned()).collect(),
        Recipe::Command(argv) => {
            std::iter::once(kind(recipe)).chain(argv.iter().enumerate().map(|(n, word)| (format!("argv.{n}"), word.clone()))).collect()
        }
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
