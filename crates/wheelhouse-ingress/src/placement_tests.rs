//! The Placement Tree's C boundary: Automation IDs formatted from their
//! parts read back as what they name, and a walk's records become nodes,
//! malformed ones refused.
use hegel::generators as gs;
use hegel::TestCase;
use wheelhouse_core::automation::{Bounds, Kind, PanelAddress, State, ViewAddress, ViewOwner};

use super::*;

fn borrow(s: &str) -> Text {
    Text { data: s.as_ptr(), len: s.len() }
}

fn format(parts: &AutomationIdParts) -> Option<String> {
    let len = unsafe { wheelhouse_ingress_automation_id(parts, std::ptr::null_mut(), 0) };
    if len == 0 {
        return None;
    }
    // Too little room first: the length still says how much is needed.
    let mut buffer = vec![0u8; len];
    let short = unsafe { wheelhouse_ingress_automation_id(parts, buffer.as_mut_ptr(), len / 2) };
    assert_eq!(short, len);
    unsafe { wheelhouse_ingress_automation_id(parts, buffer.as_mut_ptr(), len) };
    Some(String::from_utf8(buffer).unwrap())
}

/// A key: a number, a word, or one with the characters row keys have
/// (`5:other1:x1:y1:z`), never with a slash.
fn draw_key(tc: &TestCase) -> String {
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => tc.draw(gs::integers::<u32>()).to_string(),
        1 => "primary".into(),
        _ => format!("{}:other{}:x:y", tc.draw(gs::integers::<u8>()), tc.draw(gs::integers::<u8>())),
    }
}

// Every Automation ID the UI asks Rust for reads back, through the parsers
// the endpoint's commands and intents use, as the thing its parts named: a
// window and a workspace by ID, a panel by owner and key (its number when it
// has no key), a View with its instance, a row by region and node key; a
// tab strip is its panel's ID with `/tabs`; cards, overlays and tiles sit
// under their window. The kinds, owners, keys and numbers are all drawn.
#[hegel::test(test_cases = 300)]
fn automation_ids_read_back_as_what_their_parts_name(tc: TestCase) {
    let id = WorkspaceId::from_bytes(tc.draw(gs::arrays(gs::integers::<u8>())));
    let other = WorkspaceId::from_bytes(tc.draw(gs::arrays(gs::integers::<u8>())));
    let window_owned = tc.draw(gs::booleans());
    let owner = if window_owned { ViewOwner::Window(id) } else { ViewOwner::Workspace(id) };
    let keyless = tc.draw(gs::booleans());
    let key = if keyless { String::new() } else { draw_key(&tc) };
    let row = draw_key(&tc);
    let number = tc.draw(gs::integers::<u64>());
    let previous = tc.draw(gs::booleans());
    let kind = tc.draw(gs::integers::<u32>().min_value(AUTOMATION_ID_WINDOW).max_value(AUTOMATION_ID_TILE + 1));
    let parts = AutomationIdParts {
        kind,
        view: View {
            owner: if window_owned { AUTOMATION_OWNER_WINDOW } else { AUTOMATION_OWNER_WORKSPACE },
            id: id.to_bytes(),
            key: borrow(&key),
            previous: u32::from(previous),
        },
        number,
        row: borrow(&row),
        other: other.to_bytes(),
    };
    let formatted = format(&parts);
    let panel_key = if keyless { number.to_string() } else { key.clone() };
    let panel = PanelAddress { owner, id: panel_key };
    match kind {
        AUTOMATION_ID_WINDOW => assert_eq!(ViewOwner::from_automation_id(&formatted.unwrap()), Some(ViewOwner::Window(id))),
        AUTOMATION_ID_WORKSPACE => assert_eq!(ViewOwner::from_automation_id(&formatted.unwrap()), Some(ViewOwner::Workspace(id))),
        AUTOMATION_ID_PANEL => assert_eq!(PanelAddress::from_automation_id(&formatted.unwrap()), Some(panel)),
        AUTOMATION_ID_TAB_STRIP => assert_eq!(formatted, Some(format!("{}/tabs", panel.automation_id()))),
        AUTOMATION_ID_VIEW if keyless => assert_eq!(formatted, None),
        AUTOMATION_ID_VIEW => {
            assert_eq!(ViewAddress::from_automation_id(&formatted.unwrap()), Some(ViewAddress { owner, key: key.clone(), previous }))
        }
        AUTOMATION_ID_SECTION | AUTOMATION_ID_ROW | AUTOMATION_ID_CARD | AUTOMATION_ID_OVERLAY if keyless => assert_eq!(formatted, None),
        AUTOMATION_ID_SECTION => assert_eq!(formatted, Some(format!("section/{key}"))),
        AUTOMATION_ID_ROW => {
            assert_eq!(intents::Row::from_automation_id(&formatted.unwrap()), Some(intents::Row { region: key.clone(), key: row.clone() }))
        }
        AUTOMATION_ID_CARD => assert_eq!(formatted, Some(format!("window/{id}/card/{key}"))),
        AUTOMATION_ID_OVERLAY => assert_eq!(formatted, Some(format!("window/{id}/overlay/{key}"))),
        AUTOMATION_ID_TILE => assert_eq!(formatted, Some(format!("window/{id}/overview/tile/{other}"))),
        _ => assert_eq!(formatted, None),
    }
}

fn props() -> PlacementProps {
    PlacementProps {
        durable: 1,
        role: borrow(""),
        has_depth: 0,
        depth: 0,
        entity_provider: borrow(""),
        entity_kind: borrow(""),
        entity_id: borrow(""),
        has_workspace: 0,
        workspace: [0; 16],
        has_query: 0,
        query: borrow(""),
        items: std::ptr::null(),
        item_count: 0,
        has_screen: 0,
        screen_x: 0.0,
        screen_y: 0.0,
        scale: 0.0,
    }
}

fn record<'a>(id: &'a str, kind: &'a str, parent: usize, props: *const PlacementProps) -> PlacementNode {
    PlacementNode {
        id: borrow(id),
        kind: borrow(kind),
        name: borrow(""),
        parent,
        x0: 0.4,
        y0: 1.6,
        x1: 100.5,
        y1: 50.0,
        state: PLACEMENT_VISIBLE | PLACEMENT_SELECTED,
        props,
    }
}

fn give(records: &[PlacementNode], settled: bool) -> automation::Build {
    let mut out = automation::Build { valid: true, ..Default::default() };
    unsafe { wheelhouse_ingress_automation_placement(&mut out, records.as_ptr(), records.len(), u32::from(settled)) };
    out
}

// A window's walk becomes its nodes, nested by parent index, with rounded
// bounds, its state flags and the props its record carries; a row's role
// is the Core's name for it.
#[test]
fn a_walk_becomes_the_windows_nodes() {
    let items = [borrow("command/open_url"), borrow("command/split_panel")];
    let mut row = props();
    (row.role, row.has_depth, row.depth) = (borrow("card"), 1, 2);
    (row.entity_provider, row.entity_kind, row.entity_id) = (borrow("github"), borrow("issue"), borrow("7"));
    (row.has_workspace, row.workspace) = (1, [1; 16]);
    let mut overlay = props();
    (overlay.has_query, overlay.query, overlay.items, overlay.item_count) = (1, borrow("op"), items.as_ptr(), items.len());
    overlay.durable = 0;
    let mut window = props();
    (window.has_screen, window.screen_x, window.screen_y, window.scale) = (1, 10.0, 20.0, 2.0);
    let records = [
        record("window/w", "window", PLACEMENT_ROOT, &window),
        record("section/r/row/k", "row", 0, &row),
        record("window/w/overlay/palette", "overlay", 0, &overlay),
        record("section/r/row/k/x", "tab_strip", 1, std::ptr::null()),
    ];
    let out = give(&records, false);
    assert!(out.valid);
    let [placement] = &out.placement[..] else { panic!("one window") };
    assert!(!placement.settled);
    let w = &placement.window;
    assert_eq!((w.kind, w.bounds), (Kind::Window, Some(Bounds { x: 0, y: 2, width: 101, height: 48 })));
    assert_eq!(w.state, vec![State::Visible, State::Selected]);
    assert_eq!((w.props.screen_origin.map(|p| (p.x, p.y)), w.props.scale), (Some((10.0, 20.0)), Some(2.0)));
    let r = &w.children[0];
    assert_eq!((r.props.role.as_deref(), r.props.depth), (Some("card"), Some(2)));
    assert_eq!(r.props.entity, Some(EntityRef::new("github", "issue", "7")));
    assert_eq!(r.props.workspace, Some(format!("workspace/{}", WorkspaceId::from_bytes([1; 16]))));
    assert_eq!(r.children[0].id, "section/r/row/k/x");
    let o = &w.children[1];
    assert_eq!((o.props.query.as_deref(), o.props.items.len(), o.durable), (Some("op"), 2, false));
}

// A record the UI can't mean is refused, and the frame's build with it:
// a kind or role that isn't one, an empty ID, or a parent after its child.
#[test]
fn malformed_records_are_refused() {
    let mut bad_role = props();
    bad_role.role = borrow("tile");
    let cases: [&[PlacementNode]; 4] = [
        &[record("window/w", "pane", PLACEMENT_ROOT, std::ptr::null())],
        &[record("window/w", "row", PLACEMENT_ROOT, &bad_role)],
        &[record("", "window", PLACEMENT_ROOT, std::ptr::null())],
        &[record("window/w", "window", 1, std::ptr::null()), record("window/w/x", "card", PLACEMENT_ROOT, std::ptr::null())],
    ];
    for records in cases {
        assert!(!give(records, true).valid);
    }
}
