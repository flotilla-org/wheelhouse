//! The Placement Tree's frame path (#564; docs/protocol/automation-endpoint.md).
//! The UI walks a window's annotated boxes only while a client wants the
//! tree, and gives them as records borrowing its frame arena.
//! [`encode_window`] checks them and copies them into the frame's byte
//! buffer, the one copy kept past the call. At the frame's end
//! [`Frames::settle`] puts back the last still placement of a window whose
//! camera is in a flight, and compares the bytes with the last frame's.
//! Only when they, or the Semantic Tree, changed does [`Frames::decode`]
//! build nodes and their Automation IDs. Every buffer here is cleared and
//! refilled, so a frame with nothing new allocates nothing.
use serde::{de::value::StrDeserializer, Deserialize};
use wheelhouse_core::{
    automation::{
        placement::{nest, strip_bounds, tab_strip_id, Placed},
        Bounds, Kind, Node, PanelAddress, Point, State, ViewAddress, ViewOwner,
    },
    presentation::Role,
    EntityRef, WorkspaceId,
};

use super::intents;
use crate::{text, PlacementNode, Text, AUTOMATION_OWNER_WINDOW, AUTOMATION_OWNER_WORKSPACE, PLACEMENT_ROOT};

pub const PLACEMENT_WINDOW: u32 = 1;
pub const PLACEMENT_WORKSPACE: u32 = 2;
pub const PLACEMENT_PANEL: u32 = 3;
pub const PLACEMENT_TAB_STRIP: u32 = 4;
pub const PLACEMENT_VIEW: u32 = 5;
pub const PLACEMENT_SECTION: u32 = 6;
pub const PLACEMENT_ROW: u32 = 7;
pub const PLACEMENT_CARD: u32 = 8;
pub const PLACEMENT_OVERLAY: u32 = 9;
pub const PLACEMENT_TILE: u32 = 10;

const STATES: [(u32, State); 4] = [
    (crate::PLACEMENT_VISIBLE, State::Visible),
    (crate::PLACEMENT_ACTIVE, State::Active),
    (crate::PLACEMENT_FOCUSED, State::Focused),
    (crate::PLACEMENT_SELECTED, State::Selected),
];

/// The node kind a `PLACEMENT_*` code names.
pub fn kind(code: u32) -> Option<Kind> {
    Some(match code {
        PLACEMENT_WINDOW => Kind::Window,
        PLACEMENT_WORKSPACE => Kind::Workspace,
        PLACEMENT_PANEL => Kind::Panel,
        PLACEMENT_TAB_STRIP => Kind::TabStrip,
        PLACEMENT_VIEW => Kind::View,
        PLACEMENT_SECTION => Kind::Section,
        PLACEMENT_ROW => Kind::Row,
        PLACEMENT_CARD => Kind::Card,
        PLACEMENT_OVERLAY => Kind::Overlay,
        PLACEMENT_TILE => Kind::Tile,
        _ => return None,
    })
}

/// An Automation ID's parts, by the kind of node it names: a window's or
/// workspace's ID in `id`; a panel's owner in `owner` and `id`, and its key
/// (or, when that is empty, `number`); a View's owner, key and instance; a
/// section's region key in `key`, and a row's node key in `row`; a card's
/// key or an overlay's name in `key`, beside its window's ID; a tile's
/// workspace in `other`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IdParts<'a> {
    pub owner: u32,
    pub id: [u8; 16],
    pub key: &'a str,
    pub previous: bool,
    pub number: u64,
    pub row: &'a str,
    pub other: [u8; 16],
}

impl IdParts<'_> {
    fn owner(&self) -> Option<ViewOwner> {
        let id = WorkspaceId::from_bytes(self.id);
        match self.owner {
            AUTOMATION_OWNER_WORKSPACE => Some(ViewOwner::Workspace(id)),
            AUTOMATION_OWNER_WINDOW => Some(ViewOwner::Window(id)),
            _ => None,
        }
    }

    /// Whether the parts name a node of kind `code`, without naming it.
    pub fn names(&self, code: u32) -> bool {
        match code {
            PLACEMENT_WINDOW | PLACEMENT_WORKSPACE | PLACEMENT_TILE => true,
            PLACEMENT_PANEL | PLACEMENT_TAB_STRIP => self.owner().is_some(),
            PLACEMENT_VIEW => self.owner().is_some() && !self.key.is_empty(),
            PLACEMENT_ROW => !self.key.is_empty() && !self.row.is_empty(),
            PLACEMENT_SECTION | PLACEMENT_CARD | PLACEMENT_OVERLAY => !self.key.is_empty(),
            _ => false,
        }
    }

    /// The Automation ID of the node of kind `code` the parts name.
    pub fn automation_id(&self, code: u32) -> Option<String> {
        if !self.names(code) {
            return None;
        }
        let id = WorkspaceId::from_bytes(self.id);
        let key = self.key;
        let panel = || {
            let key = if key.is_empty() { self.number.to_string() } else { key.to_owned() };
            PanelAddress { owner: self.owner().unwrap_or(ViewOwner::Window(id)), id: key }.automation_id()
        };
        Some(match code {
            PLACEMENT_WINDOW => ViewOwner::Window(id).automation_id(),
            PLACEMENT_WORKSPACE => ViewOwner::Workspace(id).automation_id(),
            PLACEMENT_PANEL => panel(),
            PLACEMENT_TAB_STRIP => tab_strip_id(&panel()),
            PLACEMENT_VIEW => ViewAddress { owner: self.owner()?, key: key.to_owned(), previous: self.previous }.automation_id(),
            PLACEMENT_SECTION => format!("section/{key}"),
            PLACEMENT_ROW => intents::Row { region: key.to_owned(), key: self.row.to_owned() }.automation_id(),
            PLACEMENT_CARD => format!("window/{id}/card/{key}"),
            PLACEMENT_OVERLAY => format!("window/{id}/overlay/{key}"),
            PLACEMENT_TILE => format!("window/{id}/overview/tile/{}", WorkspaceId::from_bytes(self.other)),
            _ => return None,
        })
    }
}

/// Appends one window's walk, `records` parents first, to `out` as bytes;
/// `settled` when its camera is still. False, appending nothing, for a walk
/// that isn't a tree or a record that names nothing or isn't text.
///
/// # Safety
/// The records' texts, props and items valid for their lengths.
pub unsafe fn encode_window(records: &[PlacementNode], settled: bool, out: &mut Vec<u8>) -> bool {
    let start = out.len();
    let window = records.first().filter(|r| r.kind == PLACEMENT_WINDOW).map_or([0; 16], |r| r.id.view.id);
    out.extend_from_slice(&window);
    out.push(u8::from(settled));
    let length = out.len();
    put_u32(out, 0);
    let body = out.len();
    let ok = put_records(records, out).is_some();
    if !ok {
        out.truncate(start);
        return false;
    }
    let Ok(size) = u32::try_from(out.len() - body) else {
        out.truncate(start);
        return false;
    };
    out[length..length + 4].copy_from_slice(&size.to_ne_bytes());
    true
}

unsafe fn put_records(records: &[PlacementNode], out: &mut Vec<u8>) -> Option<()> {
    put_u32(out, u32::try_from(records.len()).ok()?);
    for (index, r) in records.iter().enumerate() {
        kind(r.kind)?;
        let parent = match r.parent {
            PLACEMENT_ROOT => u32::MAX,
            parent if parent < index => u32::try_from(parent).ok()?,
            _ => return None,
        };
        let parts = IdParts {
            owner: r.id.view.owner,
            id: r.id.view.id,
            key: str_of(&r.id.view.key)?,
            previous: r.id.view.previous != 0,
            number: r.id.number,
            row: str_of(&r.id.row)?,
            other: r.id.other,
        };
        if !parts.names(r.kind) {
            return None;
        }
        put_u32(out, r.kind);
        put_u32(out, parent);
        let b = Bounds::from_edges(r.x0, r.y0, r.x1, r.y1);
        for v in [b.x, b.y, b.width, b.height] {
            out.extend_from_slice(&v.to_ne_bytes());
        }
        put_u32(out, r.state);
        put_u32(out, parts.owner);
        out.extend_from_slice(&parts.id);
        put_str(out, parts.key)?;
        out.push(u8::from(parts.previous));
        out.extend_from_slice(&parts.number.to_ne_bytes());
        put_str(out, parts.row)?;
        out.extend_from_slice(&parts.other);
        put_str(out, str_of(&r.name)?)?;
        let Some(p) = r.props.as_ref() else {
            out.push(0);
            continue;
        };
        out.push(1);
        out.push(u8::from(p.durable != 0));
        let role = str_of(&p.role)?;
        // Checked against the Core's roles, by their names.
        if !role.is_empty() && Role::deserialize(StrDeserializer::<serde::de::value::Error>::new(role)).is_err() {
            return None;
        }
        put_str(out, role)?;
        out.push(u8::from(p.has_depth != 0));
        put_u32(out, p.depth);
        for t in [&p.entity_provider, &p.entity_kind, &p.entity_id] {
            put_str(out, str_of(t)?)?;
        }
        out.push(u8::from(p.has_workspace != 0));
        out.extend_from_slice(&p.workspace);
        out.push(u8::from(p.has_query != 0));
        put_str(out, str_of(&p.query)?)?;
        let items = if p.item_count == 0 || p.items.is_null() { &[][..] } else { std::slice::from_raw_parts(p.items, p.item_count) };
        put_u32(out, u32::try_from(items.len()).ok()?);
        for item in items {
            put_str(out, str_of(item)?)?;
        }
        out.push(u8::from(p.has_screen != 0));
        for v in [p.screen_x, p.screen_y, p.scale] {
            out.extend_from_slice(&v.to_ne_bytes());
        }
    }
    Some(())
}

unsafe fn str_of(t: &Text) -> Option<&str> {
    text(t).ok().map(Option::unwrap_or_default)
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_ne_bytes());
}

/// `s` after its length; `None`, writing nothing, for one too long for it.
fn put_str(out: &mut Vec<u8>, s: &str) -> Option<()> {
    put_u32(out, u32::try_from(s.len()).ok()?);
    out.extend_from_slice(s.as_bytes());
    Some(())
}

/// A window's segment. `body` was read back by its u32 length, so it fits one.
fn put_segment(out: &mut Vec<u8>, window: &[u8; 16], bounded: bool, body: &[u8]) {
    out.extend_from_slice(window);
    out.push(u8::from(bounded));
    put_u32(out, body.len() as u32);
    out.extend_from_slice(body);
}

/// The bytes of [`encode_window`], read back.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn flag(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_ne_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_ne_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_ne_bytes(self.take(8)?.try_into().ok()?))
    }
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_ne_bytes(self.take(4)?.try_into().ok()?))
    }
    fn id(&mut self) -> Option<[u8; 16]> {
        self.take(16)?.try_into().ok()
    }
    fn str(&mut self) -> Option<&'a str> {
        let n = self.u32()? as usize;
        std::str::from_utf8(self.take(n)?).ok()
    }
    /// A window's segment: its ID, its flag and its records' bytes.
    fn segment(&mut self) -> Option<([u8; 16], bool, &'a [u8])> {
        let window = self.id()?;
        let flag = self.flag()?;
        let n = self.u32()? as usize;
        Some((window, flag, self.take(n)?))
    }
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

/// A window's records as nodes, parents first.
fn records(bytes: &[u8]) -> Option<Vec<Placed>> {
    let mut r = Reader(bytes);
    let count = r.u32()? as usize;
    let mut placed = Vec::with_capacity(count);
    for _ in 0..count {
        let code = r.u32()?;
        let parent = r.u32()?;
        let bounds = Bounds { x: r.i64()?, y: r.i64()?, width: r.i64()?, height: r.i64()? };
        let state = r.u32()?;
        let parts =
            IdParts { owner: r.u32()?, id: r.id()?, key: r.str()?, previous: r.flag()?, number: r.u64()?, row: r.str()?, other: r.id()? };
        let mut node = Node::new(parts.automation_id(code)?, kind(code)?);
        node.name = some(r.str()?);
        node.bounds = Some(bounds);
        node.state = STATES.iter().filter(|(flag, _)| state & flag != 0).map(|&(_, s)| s).collect();
        node.state.sort();
        if r.flag()? {
            node.durable = r.flag()?;
            node.props.role = some(r.str()?);
            let (has_depth, depth) = (r.flag()?, r.u32()?);
            node.props.depth = has_depth.then_some(depth);
            let (provider, kind, id) = (r.str()?, r.str()?, r.str()?);
            if !(provider.is_empty() && kind.is_empty() && id.is_empty()) {
                node.props.entity = Some(EntityRef::new(provider, kind, id));
            }
            let (has_workspace, workspace) = (r.flag()?, r.id()?);
            node.props.workspace = has_workspace.then(|| ViewOwner::Workspace(WorkspaceId::from_bytes(workspace)).automation_id());
            let (has_query, query) = (r.flag()?, r.str()?);
            node.props.query = has_query.then(|| query.to_owned());
            let items = r.u32()?;
            node.props.items = (0..items).map(|_| r.str().map(str::to_owned)).collect::<Option<_>>()?;
            let (has_screen, x, y, scale) = (r.flag()?, r.f32()?, r.f32()?, r.f32()?);
            if has_screen {
                node.props.screen_origin = Some(Point { x: f64::from(x), y: f64::from(y) });
                node.props.scale = Some(f64::from(scale));
            }
        }
        placed.push(Placed { node, parent: (parent != u32::MAX).then_some(parent as usize) });
    }
    r.0.is_empty().then_some(placed)
}

/// The Placement Tree across frames: this frame's bytes and the last's,
/// and each window's as of when its camera was last still.
#[derive(Default)]
pub struct Frames {
    now: Vec<u8>,
    last: Vec<u8>,
    kept: Vec<([u8; 16], Vec<u8>)>,
    seen: Vec<[u8; 16]>,
    stale: bool,
}

impl Frames {
    /// Takes this frame's windows, `raw` as [`encode_window`] gave them; a
    /// window whose camera is in a flight keeps what it had when the camera
    /// was last still, and one never seen still has no bounds. Whether the
    /// tree differs from the last frame's.
    pub fn settle(&mut self, raw: &[u8]) -> bool {
        let Frames { now, last, kept, seen, stale } = self;
        now.clear();
        seen.clear();
        let mut r = Reader(raw);
        while let Some((window, still, body)) = r.segment() {
            seen.push(window);
            let held = kept.iter().position(|(id, _)| *id == window);
            match (still, held) {
                (true, Some(i)) => {
                    kept[i].1.clear();
                    kept[i].1.extend_from_slice(body);
                    put_segment(now, &window, true, body);
                }
                (true, None) => {
                    kept.push((window, body.to_vec()));
                    put_segment(now, &window, true, body);
                }
                (false, Some(i)) => put_segment(now, &window, true, &kept[i].1),
                (false, None) => put_segment(now, &window, false, body),
            }
        }
        kept.retain(|(id, _)| seen.contains(id));
        let changed = *stale || now != last;
        if changed {
            std::mem::swap(now, last);
            *stale = false;
        }
        changed
    }

    /// No tree, while no client wants it; whether there was one.
    pub fn clear(&mut self) -> bool {
        let had = !self.last.is_empty();
        self.last.clear();
        self.kept.clear();
        had
    }

    /// The next frame's tree counts as changed.
    pub fn forget(&mut self) {
        self.stale = true;
    }

    /// The last frame's tree, each window a root; `None` for bytes that
    /// don't read back, which [`encode_window`] never writes.
    pub fn decode(&self) -> Option<Vec<Node>> {
        let mut r = Reader(&self.last);
        let mut windows = Vec::new();
        while !r.0.is_empty() {
            let (_, bounded, body) = r.segment()?;
            let mut nested = nest(records(body)?).ok()?;
            if !bounded {
                nested.iter_mut().for_each(strip_bounds);
            }
            windows.extend(nested);
        }
        Some(windows)
    }
}
