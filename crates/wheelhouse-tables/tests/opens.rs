//! A subject's opens, from the Facets its row and its Facet rows describe:
//! its primary, and a Slot for each other way to open it.

mod support;

use support::*;
use wheelhouse_core::sidebar::{Action, HostEffect, Workspace};
use wheelhouse_core::suggested_layout::LocalRecipe;
use wheelhouse_core::{EntityRef, WorkspaceId};

/// Opens `subject`'s workspace as the host does, returning what it runs.
fn open(fleet: &mut Fleet, subject: &EntityRef) -> (WorkspaceId, Option<String>) {
    let effects = fleet.sidebar.dispatch(Action::Activate { entity: subject.clone() }).unwrap();
    let [HostEffect::Materialize { request_id, ref recipe, .. }] = effects[..] else { panic!("expected materialize: {effects:?}") };
    let workspace = wheelhouse_core::tab_workspace_id(1);
    let recipe = recipe.clone();
    fleet.sidebar.complete(request_id, Ok(Some(workspace)));
    fleet.sidebar.observe(vec![Workspace { id: workspace, position: 0, name: subject.id.clone(), selected: true }], vec![]);
    (workspace, recipe)
}

#[test]
fn a_subject_opens_through_its_attach_command() {
    let mut fleet = crewed();
    let address = session_address("s1", "c1", "coder");
    let subject = fleet.entity("session", &address);
    assert_eq!(fleet.sidebar.detail_card(&subject).unwrap().primary_label, "Attach");
    let (_, recipe) = open(&mut fleet, &subject);
    assert_eq!(recipe.as_deref(), Some(format!("flotilla attach {address}").as_str()));
}

/// An agent's terminal opens through the Tender publication of the Cleat
/// daemon serving it.
#[test]
fn a_sessions_terminal_slot_opens_its_cleat_session_through_its_publication() {
    let mut fleet = crewed();
    fleet.rows("terminal_session", vec![terminal("t1", "s1", "Realised")]);
    let subject = fleet.entity("session", &session_address("s1", "c1", "coder"));
    let (workspace, _) = open(&mut fleet, &subject);
    let plan = fleet.sidebar.plan_slot(workspace, "terminal", "").unwrap();
    let recipe = plan.update.expect("the terminal opens").resolution.recipe;
    let published =
        LocalRecipe::CleatBinding { scope: "vessel/v1".into(), name: "vessel/v1/cleat/default".into(), session: "cleat-t1".into() };
    assert_eq!(recipe, published);
}

/// A terminal in no vessel has no publication, only its host's paths,
/// which open nothing from another machine.
#[test]
fn a_terminal_with_no_publication_is_a_slot_that_cannot_open() {
    let mut fleet = crewed();
    fleet.rows("terminal_session", vec![host_terminal("t1", "s1", "Realised")]);
    let subject = fleet.entity("session", &session_address("s1", "c1", "coder"));
    let (workspace, _) = open(&mut fleet, &subject);
    let facets = fleet.sidebar.slot_facets(workspace, "terminal").unwrap();
    let terminal = facets.iter().find(|facet| facet.name == "terminal").expect("its terminal");
    assert!(!terminal.ready);
}
