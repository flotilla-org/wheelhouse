//! The Dashboard's entities from flotillad's described tables: one entity
//! per row of a subject table, named by the row's subject (its kind and
//! address), with its parent, card and opens read from what the tables'
//! descriptions say, with no code per table.
//!
//! [`Subjects`] holds a source per subject and facet table the listing
//! marks, takes what each table's watch brings, and gives the patches that
//! bring the core from what it last gave to what the rows say now. It does
//! no I/O; [`crate::Provider`] feeds it.

use std::collections::BTreeMap;

use binnacle_described::{DescribedSource, HostRequest, Listing, Message, Related, Scope, Wire};
use binnacle_format::Value;
use wheelhouse_core::{EntityRef, MetadataPatch, MetadataTarget, MetadataValue, MetadataValueUpdate};

/// The source every patch names.
pub const SOURCE: &str = "flotilla-tables";
/// The namespace flotillad's resource tables hold Flotilla's records in.
pub const NAMESPACE: &str = "flotilla";

/// The row's parent, as a reference to its subject.
pub const KEY_PARENT: &str = "subject.parent";
/// The row's `state`-role value, as the table has it.
pub const KEY_STATE: &str = "subject.state";
/// The row's `badge`-role values, in the description's order.
pub const KEY_BADGES: &str = "card.badges";
const KEY_KIND: &str = "entity.kind";
const KEY_ID: &str = "entity.id";
const KEY_LABEL: &str = "display.label";

pub(crate) type Facts = BTreeMap<String, MetadataValue>;

/// One listed table and its source.
struct Table {
    name: String,
    source: DescribedSource,
}

/// The entities the subject and facet tables describe, and what was last
/// given of them.
pub struct Subjects {
    tables: Vec<Table>,
    published: BTreeMap<(String, String), Facts>,
    /// A message came since the last changes were taken.
    received: bool,
}

impl Subjects {
    /// A source for each subject and facet table `listing` marks, in its
    /// order, each read in Flotilla's namespace.
    pub fn new(listing: &Listing) -> Subjects {
        let mut names: Vec<&str> = Vec::new();
        for name in listing.subject_tables().chain(listing.facet_tables()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let tables = names
            .into_iter()
            .map(|name| Table { name: name.to_owned(), source: DescribedSource::new(name, Scope::new(NAMESPACE)) })
            .collect();
        Subjects { tables, published: BTreeMap::new(), received: false }
    }

    /// The tables, in the order their indices name them.
    pub fn tables(&self) -> impl Iterator<Item = &str> {
        self.tables.iter().map(|t| t.name.as_str())
    }

    /// The watches the sources ask for, each with its table's index.
    pub fn requests(&mut self) -> Vec<(usize, HostRequest)> {
        let mut requests = Vec::new();
        for (index, table) in self.tables.iter_mut().enumerate() {
            while let Some(request) = table.source.poll_request() {
                requests.push((index, request));
            }
        }
        requests
    }

    /// Gives table `index` a message its watch brought.
    pub fn receive(&mut self, index: usize, message: Message) {
        if let Some(table) = self.tables.get_mut(index) {
            table.source.receive(message);
            self.received = true;
        }
    }

    /// Table `index`'s watch ended; its source asks to open it again.
    pub fn ended(&mut self, index: usize) {
        if let Some(table) = self.tables.get_mut(index) {
            table.source.ended();
        }
    }

    /// The patches that bring the core from what was given before to what
    /// the rows say now: an entity's changed facts set and its lost ones
    /// unset, and every fact of an entity whose row has gone unset, which
    /// removes it. None when no message came since they were last taken.
    pub fn changes(&mut self) -> Vec<MetadataPatch> {
        if !std::mem::take(&mut self.received) {
            return Vec::new();
        }
        let now = self.entities();
        let mut patches = Vec::new();
        for ((kind, id), facts) in &now {
            let before = self.published.get(&(kind.clone(), id.clone()));
            let set: BTreeMap<_, _> = (facts.iter())
                .filter(|(key, value)| before.and_then(|b| b.get(*key)) != Some(*value))
                .map(|(key, value)| (key.clone(), update(value.clone())))
                .collect();
            let unset: Vec<String> = before.into_iter().flat_map(|b| b.keys()).filter(|key| !facts.contains_key(*key)).cloned().collect();
            if !set.is_empty() || !unset.is_empty() {
                patches.push(patch(kind, id, set, unset));
            }
        }
        for ((kind, id), facts) in &self.published {
            if !now.contains_key(&(kind.clone(), id.clone())) {
                patches.push(patch(kind, id, BTreeMap::new(), facts.keys().cloned().collect()));
            }
        }
        self.published = now;
        patches
    }

    /// Every fact given so far, as patches: for a core that has none of
    /// them.
    pub fn snapshot(&self) -> Vec<MetadataPatch> {
        (self.published.iter())
            .map(|((kind, id), facts)| {
                let set = facts.iter().map(|(key, value)| (key.clone(), update(value.clone()))).collect();
                patch(kind, id, set, Vec::new())
            })
            .collect()
    }

    /// What the rows say now: each subject row's entity and its facts.
    fn entities(&self) -> BTreeMap<(String, String), Facts> {
        let mut entities = BTreeMap::new();
        let mut opens: BTreeMap<(String, String), Vec<crate::opens::Open>> = BTreeMap::new();
        for table in &self.tables {
            let source = &table.source;
            let Some(schema) = source.schema() else { continue };
            for &row in source.row_keys() {
                let subject =
                    source.row_subject_kind(row).zip(source.row_subject(row)).map(|(kind, address)| (kind.to_owned(), address.to_owned()));
                if let Some((kind, id)) = &subject {
                    let mut facts = Facts::new();
                    facts.insert(KEY_KIND.into(), text(kind));
                    facts.insert(KEY_ID.into(), text(id));
                    let fields = |role| schema.role_fields(role).filter_map(|f| shown(source.cell(row, source.column_key(&f.name)?)?));
                    if let Some(caption) = fields("caption").next() {
                        facts.insert(KEY_LABEL.into(), text(&caption));
                    }
                    let badges: Vec<String> = fields("badge").collect();
                    if !badges.is_empty() {
                        facts.insert(KEY_BADGES.into(), MetadataValue::StringList(badges));
                    }
                    let state = schema.role_fields("state").find_map(|f| compared(source.cell(row, source.column_key(&f.name)?)?));
                    if let Some(state) = state {
                        facts.insert(KEY_STATE.into(), text(&state));
                    }
                    if let Some((kind, id)) = source.row_parent(row).and_then(|parent| self.subject_of(&table.name, &parent)) {
                        facts.insert(KEY_PARENT.into(), MetadataValue::EntityRefs(vec![EntityRef::new("", kind, id)]));
                    }
                    entities.insert((kind.clone(), id.clone()), facts);
                }
                for facet in source.row_facets(row) {
                    let opened = match &facet.of {
                        Some(of) => self.subject_of(&table.name, of),
                        None => subject.clone(),
                    };
                    if let Some(opened) = opened {
                        let own = facet.of.is_none();
                        opens.entry(opened).or_default().push(crate::opens::Open::read(&table.name, source, row, &facet, own));
                    }
                }
            }
        }
        for (subject, mut opens) in opens {
            if let Some(facts) = entities.get_mut(&subject) {
                // A row's own Facets before those of the rows that are its
                // Facets, each in the tables' order.
                opens.sort_by_key(|open| !open.own);
                crate::opens::publish_opens(&subject, opens, facts);
            }
        }
        entities
    }

    /// The subject of the row `related` refers to from table `from`: its
    /// kind and address, once that row has come. A key refers to a row by
    /// its table's primary key; one that refers to other fields names no
    /// row here.
    fn subject_of(&self, from: &str, related: &Related<'_>) -> Option<(String, String)> {
        let name = related.resource().unwrap_or(from);
        let source = &self.tables.iter().find(|t| t.name == name)?.source;
        let schema = source.schema()?;
        if related.key.reference_fields != schema.primary_key {
            return None;
        }
        let tuple: Vec<Wire> = related.values.iter().map(|v| (*v).clone()).collect();
        let row = source.row_key(&tuple)?;
        Some((source.row_subject_kind(row)?.to_owned(), source.row_subject(row)?.to_owned()))
    }
}

/// A value as a card shows it: text, a category's label, a number.
fn shown(value: &Value) -> Option<String> {
    match value {
        Value::Category { label: Some(label), .. } => Some(label.clone()),
        other => compared(other),
    }
}

/// A value as it compares: text, a category's value, a number or a boolean.
pub(crate) fn compared(value: &Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text.clone()),
        Value::Category { value, .. } => Some(value.clone()),
        Value::Int(n) => Some(n.to_string()),
        Value::UInt(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn text(value: &str) -> MetadataValue {
    MetadataValue::Text(value.into())
}

fn update(value: MetadataValue) -> MetadataValueUpdate {
    MetadataValueUpdate { value, ttl_ms: None, precedence: None, ordinal: None }
}

fn patch(kind: &str, id: &str, set: BTreeMap<String, MetadataValueUpdate>, unset: Vec<String>) -> MetadataPatch {
    MetadataPatch { target: MetadataTarget::Entity(EntityRef::new("", kind, id)), source_id: SOURCE.into(), set, unset }
}
