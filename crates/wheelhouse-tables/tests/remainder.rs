//! What a subscription still takes from `flotilla pm connect` beside the
//! tables: what they don't describe yet, its standing roles among it.

mod support;

use support::*;
use wheelhouse_core::{EntityRef, MetadataPatch, MetadataTarget, MetadataValue, MetadataValueUpdate};
use wheelhouse_tables::pm_connect_remainder;

/// A patch as pm connect sends it.
fn sent(kind: &str, id: &str, facts: &[(&str, &str)]) -> MetadataPatch {
    let update =
        |value: &str| MetadataValueUpdate { value: MetadataValue::Text(value.into()), ttl_ms: None, precedence: None, ordinal: None };
    MetadataPatch {
        target: MetadataTarget::Entity(EntityRef::new("", kind, id)),
        source_id: "flotilla".into(),
        set: facts.iter().map(|(key, value)| (key.to_string(), update(value))).collect(),
        unset: vec![],
    }
}

#[test]
fn pm_connect_gives_what_the_tables_dont_describe() {
    let mut fleet = crewed();
    let project = "project:wheelhouse";
    let patches = [
        sent(
            "project",
            project,
            &[("flotilla.project", project), ("display.label", "wheelhouse"), ("action.primary.recipe", "flotilla tui")],
        ),
        sent(
            "role",
            "project:wheelhouse/role:governor",
            &[("flotilla.project", project), ("flotilla.role.name", "governor"), ("display.label", "Governor")],
        ),
        sent("convoy", "host:feta/convoy:c1", &[("flotilla.project", project), ("display.label", "coder")]),
        sent("vessel", "host:feta/convoy:c1/vessel:work", &[("flotilla.project", project), ("display.label", "work")]),
        sent("session", "feta/s1", &[("display.label", "coder")]),
    ];
    fleet.sidebar.apply(fleet.now + 1, PROVIDER, patches.into_iter().filter_map(pm_connect_remainder)).unwrap();
    assert_eq!(
        fleet.tree(),
        tree(&[(0, "project", "Wheelhouse"), (1, "role", "Governor"), (1, "convoy", "coder"), (2, "session", "coder")])
    );
    assert_eq!(region(&fleet.sidebar, "sessions"), tree(&[(0, "session", "coder")]), "the tables' session alone");
    let card = fleet.sidebar.detail_card(&fleet.entity("project", project)).unwrap();
    assert_eq!(card.primary_label, "Attach", "its opening is the tables' too");
}
