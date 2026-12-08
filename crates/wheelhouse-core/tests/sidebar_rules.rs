//! The sidebar is one tree, drawn by rules (docs/design/sidebar-rules.md,
//! decisions 1–3 and 8): a node's children are the entities whose parent
//! links name it, each placed by its parent's rule and drawn by its own.
//! These run the shipped daily driver.
mod common;
use std::collections::BTreeMap;
use std::rc::Rc;

use common::{entity, patch, refs, text, Feed};
use wheelhouse_core::presentation::{PlacementNode, PresentationState, Role, Section, SurfaceSnapshot, UNPLACED_WORKSPACES_SECTION};
use wheelhouse_core::sidebar::{Action, Workspace};
use wheelhouse_core::stream::StreamView;
use wheelhouse_core::{tab_workspace_id, EntityRef, MetadataPatch, MetadataTarget, MetadataValue, Sidebar};

const DAILY_DRIVER: &str = include_str!("../../../data/sidebar/daily-driver.kdl");

/// A subject as flotillad's tables publish it: its label, parents and state.
fn subject<const N: usize>(kind: &str, id: &str, label: &str, parents: [EntityRef; N], state: &str) -> MetadataPatch {
    let mut facts = vec![("display.label", text(label)), ("subject.state", text(state))];
    if N > 0 {
        facts.push(("subject.parent", MetadataValue::EntityRefs(parents.to_vec())));
    }
    patch(entity(kind, id), &facts)
}

fn project() -> MetadataPatch {
    subject("project", "p", "P", [], "Active")
}

fn convoy(id: &str, parent: EntityRef) -> MetadataPatch {
    subject("convoy", id, id, [parent], "Active")
}

fn tree(snapshot: &SurfaceSnapshot) -> &Section {
    snapshot.sections.iter().find(|section| section.name == "tree").expect("the tree")
}

/// The node presenting `entity` under `parent`.
fn child(parent: &PlacementNode, entity: &EntityRef) -> Rc<PlacementNode> {
    parent.children.iter().find(|node| node.entity == *entity).unwrap_or_else(|| panic!("no {entity:?} under {:?}", parent.entity)).clone()
}

/// Every node presenting `entity`, anywhere.
fn appearances(snapshot: &SurfaceSnapshot, entity: &EntityRef) -> Vec<PlacementNode> {
    common::nodes(snapshot).into_iter().filter(|node| node.entity == *entity).cloned().collect()
}

fn segment(node: &PlacementNode) -> &str {
    &node.key.0.last().expect("a placed node has a key").loop_name
}

fn workspace(tab: u64, name: &str) -> Workspace {
    Workspace { id: tab_workspace_id(tab), position: 0, name: name.into(), selected: true }
}

/// Bind workspace `tab` to `subject`, as a materialize completion does.
fn bind(tab: u64, subject: &EntityRef) -> MetadataPatch {
    let mut patch = patch(entity("unused", "unused"), &[("entity.kind", text(&subject.kind)), ("entity.id", text(&subject.id))]);
    patch.target = MetadataTarget::Tab(tab_workspace_id(tab));
    patch
}

/// The fallback section takes nothing: every workspace has a place in the tree.
fn assert_nothing_left_over(snapshot: &SurfaceSnapshot) {
    let leftover = snapshot.sections.iter().find(|section| section.name == UNPLACED_WORKSPACES_SECTION).expect("the fallback section");
    assert!(leftover.nodes.is_empty(), "left over: {:?}", leftover.nodes.iter().map(|node| &node.entity).collect::<Vec<_>>());
}

/// A child goes to the first entry of its parent's rule that lists its kind
/// and draws by its own rule; a kind no entry lists gets the default rule's
/// row, and a kind no rule names the default's template.
#[test]
fn each_child_is_placed_by_its_parents_rule_and_drawn_by_its_own() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, c) = (entity("project", "p"), entity("convoy", "c"));
    sidebar.feed(
        100,
        [
            project(),
            convoy("c", p.clone()),
            subject("cr", "r", "R", [c.clone()], "Open"),
            subject("issue", "i", "I", [c.clone()], "Open"),
            // No entry of the project's rule lists a note, and no rule names one.
            subject("note", "n", "N", [p.clone()], "Open"),
        ],
    );
    let snapshot = sidebar.snapshot().surface;
    assert!(snapshot.diagnostics.is_empty(), "{:?}", snapshot.diagnostics);
    let project = tree(&snapshot).nodes[0].clone();
    assert_eq!((project.role, segment(&project)), (Role::Card, "project"));
    assert_eq!(project.content.template_name.as_deref(), Some("project/native"));
    let convoy = child(&project, &c);
    assert_eq!((convoy.role, segment(&convoy), convoy.collapsed), (Role::Row, "convoy", true));
    assert_eq!(convoy.content.template_name.as_deref(), Some("convoy/native"));
    let cr = child(&convoy, &entity("cr", "r"));
    assert_eq!((cr.role, segment(&cr), cr.layout.as_deref()), (Role::Chip, "cr", Some("inline")));
    assert_eq!(cr.content.template_name.as_deref(), Some("cr/native"));
    let issue = child(&convoy, &entity("issue", "i"));
    assert_eq!((issue.role, issue.content.template_name.as_deref()), (Role::Chip, Some("link/native")));
    let note = child(&project, &entity("note", "n"));
    assert_eq!((note.role, segment(&note)), (Role::Row, "default"));
    assert_eq!(note.content.template_name.as_deref(), Some("wheelhouse/entry"));
    // Entries come in their declared order, then what no entry lists.
    assert_eq!(project.children.iter().map(|node| node.entity.kind.as_str()).collect::<Vec<_>>(), ["convoy", "note"]);
}

/// A running session is a row under its convoy; one that has ended is not
/// shown. There is no Sessions section.
#[test]
fn a_live_session_shows_under_its_convoy() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, c, s) = (entity("project", "p"), entity("convoy", "c"), entity("session", "s"));
    sidebar.feed(100, [project(), convoy("c", p), subject("session", "s", "coder", [c.clone()], "Live")]);
    let snapshot = sidebar.snapshot().surface;
    assert!(snapshot.sections.iter().all(|section| section.name != "sessions"));
    let convoy = child(&tree(&snapshot).nodes[0], &c);
    let session = child(&convoy, &s);
    assert_eq!((session.role, segment(&session), session.depth), (Role::Row, "session", 2));
    assert_eq!(session.content.template_name.as_deref(), Some("session/native"));
    // A row under it: the convoy opens and closes on it.
    assert!(convoy.discloses);

    sidebar.feed(200, [subject("session", "s", "coder", [c.clone()], "Ended")]);
    let snapshot = sidebar.snapshot().surface;
    assert!(appearances(&snapshot, &s).is_empty());
    assert!(!child(&tree(&snapshot).nodes[0], &c).discloses);
}

/// Nesting follows the parent links as deep as they go: a convoy's
/// sub-convoys are rows under it, holding their own change requests.
#[test]
fn a_sub_convoy_nests_under_its_convoy() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, big, api) = (entity("project", "p"), entity("convoy", "big"), entity("convoy", "api"));
    sidebar.feed(
        100,
        [
            project(),
            convoy("big", p),
            convoy("api", big.clone()),
            convoy("ui", big.clone()),
            subject("cr", "r", "R", [api.clone()], "Open"),
        ],
    );
    let snapshot = sidebar.snapshot().surface;
    let project = tree(&snapshot).nodes[0].clone();
    // Only the top convoy is the project's: the others are home under it.
    assert_eq!(project.children.iter().map(|node| node.entity.id.as_str()).collect::<Vec<_>>(), ["big"]);
    let big = child(&project, &big);
    assert_eq!(big.children.iter().map(|node| node.entity.id.as_str()).collect::<Vec<_>>(), ["api", "ui"]);
    let api = child(&big, &api);
    assert_eq!((api.role, api.depth, segment(&api), api.collapsed), (Role::Row, 2, "convoy", true));
    let cr = child(&api, &entity("cr", "r"));
    assert_eq!((cr.role, cr.depth), (Role::Chip, 3));
    assert!(big.discloses, "a sub-convoy is a row of its own");
}

/// A subject with several parents has one home, under the first by address;
/// under the others it is a reference, without children of its own there.
#[test]
fn a_change_request_under_two_convoys_has_one_home_and_a_reference() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, a, b, r) = (entity("project", "p"), entity("convoy", "a"), entity("convoy", "b"), entity("cr", "r"));
    sidebar.feed(100, [project(), convoy("a", p.clone()), convoy("b", p), subject("cr", "r", "R", [b.clone(), a.clone()], "Open")]);
    let snapshot = sidebar.snapshot().surface;
    let project = tree(&snapshot).nodes[0].clone();
    let home = child(&child(&project, &a), &r);
    let reference = child(&child(&project, &b), &r);
    assert!(!home.reference && reference.reference);
    assert_eq!((home.role, reference.role), (Role::Chip, Role::Chip));
    assert_eq!(appearances(&snapshot, &r).len(), 2);

    // Without its home parent, the other is home.
    let mut gone = patch(a.clone(), &[]);
    gone.unset = vec!["entity.kind".into(), "entity.id".into(), "display.label".into(), "subject.parent".into(), "subject.state".into()];
    sidebar.feed(200, [gone]);
    let snapshot = sidebar.snapshot().surface;
    let placed = appearances(&snapshot, &r);
    assert_eq!(placed.len(), 1);
    assert!(!placed[0].reference);
}

/// An open subject whose parent isn't shown sits at the top of the tree,
/// drawn by its own rule, and goes when its workspace closes. Nothing goes
/// to Other workspaces.
#[test]
fn an_orphan_shows_at_the_top_only_while_open() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let orphan = entity("convoy", "lost");
    sidebar.feed(100, [project(), convoy("lost", entity("project", "gone")), subject("cr", "r", "R", [orphan.clone()], "Open")]);
    let snapshot = sidebar.snapshot().surface;
    assert!(appearances(&snapshot, &orphan).is_empty(), "closed, an orphan isn't shown");

    sidebar.feed(200, [bind(7, &orphan)]);
    sidebar.observe(vec![workspace(7, "lost")], vec![]);
    let snapshot = sidebar.snapshot().surface;
    let top = tree(&snapshot).nodes.iter().find(|node| node.entity == orphan).expect("the orphan at the top").clone();
    assert_eq!(segment(&top), "orphan");
    assert_eq!(top.content.template_name.as_deref(), Some("convoy/native"));
    assert_eq!(top.state, PresentationState::Live { workspace_id: tab_workspace_id(7), selected: true });
    // Its own children come with it.
    assert_eq!(child(&top, &entity("cr", "r")).role, Role::Chip);
    assert_nothing_left_over(&snapshot);

    sidebar.observe(vec![], vec![]);
    let snapshot = sidebar.snapshot().surface;
    assert!(appearances(&snapshot, &orphan).is_empty());
}

/// A local workspace lives in its group, with its project, or, when that has
/// gone, in the default group; a workspace with no entity at all is covered
/// there too. None lands in Other workspaces.
#[test]
fn local_workspaces_live_in_their_group_or_the_default_one() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let local = |kind: &str, id: &str| EntityRef::local(kind, id);
    let (section, default, group) = (local(".section", "workspaces"), local(".group", "workspaces"), local(".group", "g"));
    let facts = |pairs: &[(&str, MetadataValue)]| pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>();
    sidebar.set_local(section.clone(), facts(&[("display.label", text("Workspaces"))])).unwrap();
    sidebar
        .set_local(
            default.clone(),
            facts(&[(".section", refs(section.clone())), (".default", MetadataValue::Bool(true)), (".position", text("0"))]),
        )
        .unwrap();
    sidebar
        .set_local(group.clone(), facts(&[(".section", refs(section.clone())), ("display.label", text("G")), (".position", text("1"))]))
        .unwrap();
    let host = |tab: u64, id: &str| {
        let mut patch = patch(entity("unused", "unused"), &[(".host.kind", text(".workspace")), (".host.id", text(id))]);
        patch.target = MetadataTarget::Tab(tab_workspace_id(tab));
        patch
    };
    let homed = entity(".workspace", "homed");
    let stray = entity(".workspace", "stray");
    let with_project = entity(".workspace", "with-project");
    sidebar.feed(
        100,
        [
            project(),
            patch(homed.clone(), &[("display.label", text("homed")), (".group", refs(group.clone()))]),
            patch(stray.clone(), &[("display.label", text("stray")), (".group", refs(local(".group", "deleted")))]),
            patch(with_project.clone(), &[("display.label", text("with project")), ("flotilla.project", text("p"))]),
            host(1, "homed"),
            host(2, "stray"),
            host(3, "with-project"),
        ],
    );
    let mut open: Vec<Workspace> = (1..=4).map(|tab| workspace(tab, &format!("w{tab}"))).collect();
    for (position, workspace) in open.iter_mut().enumerate() {
        workspace.position = position;
        workspace.selected = position == 0;
    }
    sidebar.observe(open, vec![]);
    let snapshot = sidebar.snapshot().surface;
    assert!(snapshot.diagnostics.is_empty(), "{:?}", snapshot.diagnostics);
    let local_section = snapshot.sections.iter().find(|s| s.name == "local").expect("the local region");
    assert_eq!(local_section.role, Role::Container);
    let section_node = local_section.nodes[0].clone();
    assert_eq!(section_node.role, Role::Section);
    let in_group = child(&child(&section_node, &group), &homed);
    assert_eq!(segment(&in_group), "item");
    let default_node = child(&section_node, &default);
    let stray_node = child(&default_node, &stray);
    assert_eq!(segment(&stray_node), "orphan");
    assert!(matches!(stray_node.state, PresentationState::Live { .. }));
    // The tab with no entity is covered in the default group too.
    assert!(default_node.children.iter().any(|node| node.entity == common::fallback(4)));
    let project = tree(&snapshot).nodes[0].clone();
    assert_eq!(segment(&child(&project, &with_project)), "default");
    assert_nothing_left_over(&snapshot);
}

/// A change to one node evaluates only the path to it: the other project's
/// nodes, and the changed convoy's sibling, are the very nodes of the
/// snapshot before.
#[test]
fn a_change_keeps_the_subtrees_it_does_not_touch() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, q) = (entity("project", "p"), entity("project", "q"));
    sidebar.feed(
        100,
        [
            project(),
            subject("project", "q", "Q", [], "Active"),
            convoy("a", p.clone()),
            convoy("b", p.clone()),
            convoy("c", q.clone()),
            subject("cr", "r", "R", [entity("convoy", "c")], "Open"),
            subject("session", "s", "coder", [entity("convoy", "b")], "Live"),
        ],
    );
    let before = sidebar.snapshot().surface;
    let before_q = tree(&before).nodes.iter().find(|node| node.entity == q).unwrap().clone();
    let before_b = child(&tree(&before).nodes[0], &entity("convoy", "b"));
    sidebar.feed(200, [patch(entity("convoy", "a"), &[("display.label", text("a2"))])]);
    let after = sidebar.snapshot().surface;
    let after_p = tree(&after).nodes[0].clone();
    assert_eq!(child(&after_p, &entity("convoy", "a")).label, "a2");
    let after_q = tree(&after).nodes.iter().find(|node| node.entity == q).unwrap().clone();
    assert!(Rc::ptr_eq(&before_q, &after_q), "the other project's subtree is kept");
    assert!(Rc::ptr_eq(&before_b, &child(&after_p, &entity("convoy", "b"))), "the renamed convoy's sibling is kept");
    assert!(!Rc::ptr_eq(&tree(&before).nodes[0], &after_p), "the path to the change is evaluated again");
}

/// A frontend that applies every delta has what a fresh subscriber gets,
/// through sessions starting and ending, a second parent, an orphan opening
/// and closing, and a collapse.
#[test]
fn deltas_build_the_snapshot() {
    let mut sidebar = Sidebar::new(DAILY_DRIVER).unwrap();
    let (p, a, b) = (entity("project", "p"), entity("convoy", "a"), entity("convoy", "b"));
    sidebar.feed(100, [project(), convoy("a", p.clone()), convoy("b", p.clone()), subject("cr", "r", "R", [a.clone()], "Open")]);
    let subscription = sidebar.subscribe();
    let mut view = StreamView::default();
    let check = |sidebar: &mut Sidebar, view: &mut StreamView, step: &str| {
        if let Some(delta) = sidebar.poll(subscription).unwrap() {
            view.apply(&delta).unwrap();
        }
        assert_eq!(*view, StreamView::of(&sidebar.snapshot()), "after {step}");
    };
    check(&mut sidebar, &mut view, "subscribing");
    sidebar.feed(200, [subject("session", "s", "coder", [a.clone()], "Live")]);
    check(&mut sidebar, &mut view, "a session starting");
    sidebar.feed(300, [subject("cr", "r", "R", [a.clone(), b.clone()], "Open")]);
    check(&mut sidebar, &mut view, "a second parent");
    assert!(view.nodes.values().any(|node| node.entity == entity("cr", "r") && node.reference));
    let orphan = entity("convoy", "lost");
    sidebar.feed(400, [convoy("lost", entity("project", "gone")), bind(7, &orphan)]);
    sidebar.observe(vec![workspace(7, "lost")], vec![]);
    check(&mut sidebar, &mut view, "an orphan opening");
    let key = tree(&sidebar.snapshot().surface).nodes[0].children[0].key.clone();
    sidebar.dispatch(Action::TogglePlacement { key }).unwrap();
    check(&mut sidebar, &mut view, "a collapse");
    sidebar.feed(500, [subject("session", "s", "coder", [a.clone()], "Ended")]);
    sidebar.observe(vec![], vec![]);
    check(&mut sidebar, &mut view, "the session ending and the orphan closing");
}
