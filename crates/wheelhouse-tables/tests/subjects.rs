//! The Dashboard built from flotillad's described tables: rows shaped as
//! flotillad describes and sends them, given to [`Subjects`], their patches
//! applied to a core running the daily driver's template, and read back as
//! the sidebar and cards show them.

mod support;

use serde_json::{json, Value as Json};
use support::*;
use wheelhouse_core::Sidebar;

#[test]
fn the_tree_is_projects_their_convoys_and_their_sessions_by_parent() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live")]);
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "coder"), (2, "session", "coder")]));
}

#[test]
fn a_card_is_captioned_and_badged_from_its_row() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live")]);
    let card = fleet.sidebar.detail_card(&fleet.entity("session", &session_address("s1", "c1", "coder"))).expect("its card");
    assert_eq!(card.label, "coder");
    let badges = card.fields.iter().find(|f| f.name == "badges").expect("its badges");
    assert_eq!(badges.text.as_deref(), Some("Working"));
}

#[test]
fn a_row_joins_its_parent_when_the_parent_comes() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live")]);
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse")]));
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]);
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "coder"), (2, "session", "coder")]));
}

#[test]
fn a_deleted_row_takes_its_entity_away() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active"), convoy("c2", "wheelhouse", "reviewer", "Active")]);
    fleet.send("convoys", json!({"type": "delete", "key": ["c1"]}));
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "reviewer")]));
    assert!(fleet.sidebar.detail_card(&fleet.entity("convoy", "project:wheelhouse/convoy:c1")).is_none());
}

#[test]
fn finished_convoys_and_ended_sessions_show_only_with_show_finished() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active"), convoy("c2", "wheelhouse", "landed", "Landed")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live"), session("s2", "c1", "ended", "Ended")]);
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "coder"), (2, "session", "coder")]));
    fleet.upsert("agent_session", &["feta", "s1"], session("s1", "c1", "coder", "Ended"));
    assert_eq!(fleet.tree(), tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "coder")]));
    fleet.sidebar.set_display_variable("show-finished", Some(wheelhouse_core::DisplayVariableValue::Bool(true))).unwrap();
    assert_eq!(
        fleet.tree(),
        tree(&[
            (0, "project", "Wheelhouse"),
            (1, "convoy", "coder"),
            (2, "session", "coder"),
            (2, "session", "ended"),
            (1, "convoy", "landed")
        ])
    );
}

/// flotillad at the edge, on a Unix socket: binnacle's fake tables with
/// a project, its convoy and their session, and the provider reading them,
/// polled into a core until `done` holds.
#[cfg(unix)]
fn serve(
    name: &str,
    fake: impl FnOnce(binnacle_testkit::fake_tables::FakeTables) -> binnacle_testkit::fake_tables::FakeTables,
    done: impl Fn(&Sidebar, &wheelhouse_tables::Provider) -> bool,
) -> binnacle_testkit::fake_tables::Running {
    use binnacle_described::{Schema, Wire};
    use binnacle_testkit::fake_tables::{FakeTable, FakeTables};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let row = |json: Json| json.as_object().unwrap().iter().map(|(k, v)| (k.clone(), Wire::from_json(v))).collect();
    let table = |name: &str, rows: Vec<Json>| {
        FakeTable::new(name, Schema::from_json(&description(name)).unwrap()).with_rows(rows.into_iter().map(row).collect())
    };
    let dir = std::env::temp_dir().join(format!("wheelhouse-provider-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("flotilla.sock");
    let tables = FakeTables::new()
        .table(table("projects", vec![project("wheelhouse", "Wheelhouse")]))
        .table(table("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]))
        .table(table("agent_session", vec![session("s1", "c1", "coder", "Live")]))
        .table(table("terminal_session", vec![]))
        .unix(&socket);
    let fake = fake(tables).start().expect("the fake starts");
    let (wake, woken) = mpsc::channel();
    let wake = std::sync::Mutex::new(wake);
    let mut provider = wheelhouse_tables::Provider::start(
        binnacle_described_http::Endpoint::Unix(socket),
        Box::new(move || {
            let _ = wake.lock().unwrap().send(());
        }),
    )
    .unwrap();
    let mut sidebar = Sidebar::new(TEMPLATE).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        sidebar.apply(1, PROVIDER, provider.poll()).unwrap();
        if done(&sidebar, &provider) {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        woken.recv_timeout(left).unwrap_or_else(|_| panic!("no wake in time; shown {:?}", shown(&sidebar)));
    }
    std::fs::remove_dir_all(&dir).ok();
    fake
}

fn crewed_tree() -> Vec<(usize, String, String)> {
    tree(&[(0, "project", "Wheelhouse"), (1, "convoy", "coder"), (2, "session", "coder")])
}

/// The provider at the edge: it finds the subject and facet tables in
/// flotillad's listing, watches them over its socket, and wakes its host
/// with their entities.
#[cfg(unix)]
#[test]
fn the_provider_reads_the_listed_tables_over_the_daemons_socket() {
    let fake = serve("reads", |fake| fake, |sidebar, provider| shown(sidebar) == crewed_tree() && provider.connected());
    assert!(fake.requests().iter().any(|r| r.path() == "/tables"), "it asked for the listing");
}

/// A table flotillad refuses leaves the fleet incomplete: the provider
/// gives the rest, and says it was refused.
#[cfg(unix)]
#[test]
fn a_table_the_daemon_refuses_leaves_the_provider_refused() {
    let refuse = |fake: binnacle_testkit::fake_tables::FakeTables| {
        fake.route("GET", "/tables/terminal_session/rows", |_| (403, br#"{"code":"forbidden"}"#.to_vec()))
    };
    serve("refused", refuse, |sidebar, provider| shown(sidebar) == crewed_tree() && provider.refused() && !provider.connected());
}

#[test]
fn a_subjects_workspace_relates_its_parent_and_its_children() {
    let mut fleet = Fleet::new();
    fleet.rows("projects", vec![project("wheelhouse", "Wheelhouse")]);
    fleet.rows("convoys", vec![convoy("c1", "wheelhouse", "coder", "Active")]);
    fleet.rows("agent_session", vec![session("s1", "c1", "coder", "Live")]);
    let related = |fleet: &Fleet, kind: &str, id: &str| -> Vec<(String, String)> {
        let strip = fleet.sidebar.strip(&fleet.entity(kind, id));
        strip.into_iter().map(|entry| (entry.entity.kind.clone(), entry.entity.id.clone())).collect()
    };
    let (project, convoy, session) =
        ("project:wheelhouse".to_owned(), "project:wheelhouse/convoy:c1".to_owned(), session_address("s1", "c1", "coder"));
    assert_eq!(related(&fleet, "project", &project), [("convoy".to_owned(), convoy.clone())]);
    assert_eq!(related(&fleet, "convoy", &convoy), [("project".to_owned(), project), ("session".to_owned(), session.clone())]);
    assert_eq!(related(&fleet, "session", &session), [("convoy".to_owned(), convoy)]);
}

#[test]
fn a_core_without_the_facts_gets_them_all_from_the_snapshot() {
    let fleet = crewed();
    let mut other = Sidebar::new(TEMPLATE).unwrap();
    other.apply(fleet.now, PROVIDER, fleet.subjects.snapshot()).unwrap();
    assert_eq!(shown(&other), fleet.tree());
}
