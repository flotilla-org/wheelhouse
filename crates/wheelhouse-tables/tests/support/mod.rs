//! flotillad's described tables as it describes and sends them, and a
//! core running the daily driver's template that their patches feed.
#![allow(dead_code)]

use binnacle_described::{Listing, Message};
use serde_json::{json, Value as Json};
use wheelhouse_core::presentation::PlacementNode;
use wheelhouse_core::{EntityRef, Sidebar};
use wheelhouse_tables::Subjects;

pub const TEMPLATE: &str = include_str!("../../../../data/sidebar/daily-driver.kdl");
pub const PROVIDER: &str = "fleet";

/// The listing's marks, as flotillad lists them.
pub fn listing() -> Listing {
    Listing::from_json(&json!({"kinds": [
        {"kind": "Project", "root": "projects", "tables": ["projects"], "subjects": ["projects"], "facets": ["projects"]},
        {"kind": "Convoy", "root": "convoys", "tables": ["convoys", "convoy"], "subjects": ["convoys"], "facets": ["convoys"]},
        {"kind": "AgentSession", "tables": ["agent_session"], "subjects": ["agent_session"], "facets": ["agent_session"]},
        {"kind": "TerminalSession", "tables": ["terminal_session"], "facets": ["terminal_session"]},
    ]}))
    .unwrap()
}

pub fn attach() -> Json {
    json!({"recipe": "command", "label": "Attach", "argv": ["flotilla", "attach", "{address}"]})
}

pub fn description(table: &str) -> Json {
    let field = |name: &str, roles: &[&str]| json!({"name": name, "type": "string", "roles": roles});
    match table {
        "projects" => json!({
            "fields": [field("metadata.name", &[]), field("spec.display_name", &["caption"]), field("status.phase", &["state"]), field("address", &[])],
            "primaryKey": ["metadata.name"],
            "subject": {"kind": "project", "field": "address"},
            "facets": [attach()],
        }),
        "convoys" => json!({
            "fields": [field("metadata.name", &[]), field("spec.project_ref", &[]), field("spec.role", &["caption"]), field("status.phase", &["state"]), field("address", &[])],
            "primaryKey": ["metadata.name"],
            "subject": {"kind": "convoy", "field": "address"},
            "foreignKeys": [{"fields": ["spec.project_ref"], "reference": {"resource": "projects", "fields": ["metadata.name"]}, "relation": "parent"}],
            "facets": [attach()],
        }),
        "agent_session" => json!({
            "fields": [field("resource.home", &["key"]), field("resource.name", &["key"]), field("convoy", &[]), field("role", &["caption"]),
                field("state", &["state"]), field("activity", &["badge"]), field("address", &[])],
            "primaryKey": ["resource.home", "resource.name"],
            "subject": {"kind": "session", "field": "address"},
            "foreignKeys": [{"fields": ["convoy"], "reference": {"resource": "convoys", "fields": ["metadata.name"]}, "relation": "parent"}],
            "facets": [attach()],
        }),
        "terminal_session" => json!({
            "fields": [field("resource.home", &["key"]), field("resource.name", &["key"]), field("agent_session.home", &[]), field("agent_session", &[]),
                field("pool", &[]), field("identity", &[]), field("state", &["state"]), field("ending", &[]), field("source_adapter", &["badge"])],
            "primaryKey": ["resource.home", "resource.name"],
            "foreignKeys": [{"fields": ["agent_session.home", "agent_session"],
                "reference": {"resource": "agent_session", "fields": ["resource.home", "resource.name"]}, "relation": "facet-of"}],
            "facets": [{"recipe": "cleat-session", "label": "Terminal", "endpoint": {"host": "resource.home", "pool": "pool", "session": "identity"},
                "state": "state", "reachable": ["Realised"], "reason": "ending"}],
        }),
        other => panic!("no table {other}"),
    }
}

pub fn project(name: &str, display: &str) -> Json {
    json!({"metadata.name": name, "spec.display_name": display, "status.phase": "Active", "address": format!("project:{name}")})
}

pub fn convoy(name: &str, project: &str, role: &str, phase: &str) -> Json {
    json!({"metadata.name": name, "spec.project_ref": project, "spec.role": role, "status.phase": phase,
        "address": format!("project:{project}/convoy:{name}")})
}

pub fn session(name: &str, convoy: &str, role: &str, state: &str) -> Json {
    json!({"resource.home": "feta", "resource.name": name, "convoy": convoy, "role": role, "state": state, "activity": "Working",
        "address": format!("host:feta/convoy:{convoy}/role:{role}/session:{name}")})
}

pub fn session_address(name: &str, convoy: &str, role: &str) -> String {
    format!("host:feta/convoy:{convoy}/role:{role}/session:{name}")
}

/// The provider's subjects, the core they feed, and the time.
pub struct Fleet {
    pub subjects: Subjects,
    pub sidebar: Sidebar,
    pub now: u64,
}

impl Fleet {
    /// Every listed table described, none with rows yet.
    pub fn new() -> Fleet {
        let mut fleet = Fleet { subjects: Subjects::new(&listing()), sidebar: Sidebar::new(TEMPLATE).unwrap(), now: 1_000 };
        let tables: Vec<String> = fleet.subjects.tables().map(str::to_owned).collect();
        for table in tables {
            fleet.send(&table, json!({"type": "table", "schema": description(&table)}));
        }
        fleet
    }

    pub fn index(&self, table: &str) -> usize {
        self.subjects.tables().position(|t| t == table).unwrap()
    }

    /// One message on `table`'s watch, served as the provider serves it.
    pub fn send(&mut self, table: &str, message: Json) {
        self.subjects.requests();
        let index = self.index(table);
        self.subjects.receive(index, Message::from_json(&message).unwrap());
        self.subjects.requests();
        self.now += 10;
        self.sidebar.apply(self.now, PROVIDER, self.subjects.changes()).unwrap();
    }

    pub fn rows(&mut self, table: &str, rows: Vec<Json>) {
        self.send(table, json!({"type": "rows", "rows": rows}));
    }

    pub fn upsert(&mut self, table: &str, key: &[&str], row: Json) {
        self.send(table, json!({"type": "upsert", "key": key, "row": row}));
    }

    pub fn tree(&self) -> Vec<(usize, String, String)> {
        shown(&self.sidebar)
    }

    pub fn entity(&self, kind: &str, id: &str) -> EntityRef {
        EntityRef::new(PROVIDER, kind, id)
    }
}

/// The tree's nodes as `(depth, kind, label)`, in order.
pub fn shown(sidebar: &Sidebar) -> Vec<(usize, String, String)> {
    region(sidebar, "tree")
}

/// Region `name`'s nodes as `(depth, kind, label)`, in order.
pub fn region(sidebar: &Sidebar, name: &str) -> Vec<(usize, String, String)> {
    pub fn walk(nodes: &[std::rc::Rc<PlacementNode>], depth: usize, out: &mut Vec<(usize, String, String)>) {
        for node in nodes {
            out.push((depth, node.entity.kind.clone(), node.label.clone()));
            walk(&node.children, depth + 1, out);
        }
    }
    let snapshot = sidebar.snapshot();
    let section = snapshot.surface.sections.iter().find(|s| s.name == name).expect("the region");
    let mut out = Vec::new();
    walk(&section.nodes, 0, &mut out);
    out
}

pub fn tree(nodes: &[(usize, &str, &str)]) -> Vec<(usize, String, String)> {
    nodes.iter().map(|(d, k, l)| (*d, k.to_string(), l.to_string())).collect()
}

/// The terminal an agent session runs in, as its launch describes it.
pub fn terminal(name: &str, session: &str, state: &str) -> Json {
    json!({"resource.home": "feta", "resource.name": name, "agent_session.home": "feta", "agent_session": session,
        "pool": "cleat", "identity": format!("cleat-{name}"), "state": state, "ending": null, "source_adapter": "claude"})
}

/// A project with a convoy and its agent session `s1`.
pub fn crewed() -> Fleet {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live")]);
    fleet
}
