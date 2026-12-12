# Research: the near-versions of a presentation model in flotilla-org

Status: research notes, 12 December 2026. Nothing here is decided. This
answers the research ticket #955 on the map "the way to one composable
presentation model is clear" (#954).

Sources were read at these revisions:
- Wheelhouse `origin/main` df524c90;
- binnacle `main` 615e2f57;
- rigging `main` c68e2202.

Wheelhouse pins binnacle to a branch, not main
(`Cargo.toml:30-37`, `tables-provider-reaches-a-remote-flotillad-…`), so
the binnacle code it builds may differ slightly from what is cited here.
Wheelhouse paths are relative to the repo root. Other repos' paths start
with the repo's name. "Built" means the code exists at those revisions;
"proposed" means it is only in an issue or design doc.

## The word "presentation" today

The word already means at least five different things:

| Where | What it means |
|---|---|
| `crates/wheelhouse-core/src/presentation.rs:1` | The module of semantic placement snapshots: `SurfaceSnapshot`, `Section`, `PlacementNode`, `Role`, `Presented`. In other words, the sidebar's tree. |
| `crates/wheelhouse-core/src/presentation.rs:401` and `CONTEXT.md:312` | `PresentationState` (`Catalog`, `Latent`, `Opening`, `Live`): whether a placed subject has a live workspace. A Detached Card is "Presentation State, not a Panel" (`CONTEXT.md:22-24`). |
| binnacle `crates/binnacle-described/src/layout.rs:135-145` | `DescribedSource::presentation(default_view, user)`. It layers the generic default Layout, the server's default view and the user's Layout. |
| binnacle `crates/binnacle-described/src/facet.rs:60-67` | `Facet.presentation: Option<String>` names what a facet opens (`terminal`, `conversation`), and `group_by_presentation` groups facets by it. |
| binnacle `crates/binnacle-ratatui/src/cli/inline.rs:56` | `cli::Presentation::{Inline, FullScreen}`, the TUI's screen mode. |
| #505, #577 (proposed) | A Presentation is a media-typed, linkable thing Flotilla serves: links to its data (tables) plus a presentation spec (grid layout, later charts). No such type exists in any of the three repos (`crates/wheelhouse-tables/src/described.rs:6`: "until the server's Presentations come (#577)"). |

## 1. The overview scene

Design: `docs/design/overview-scene.md`. Code: `crates/wheelhouse-core/src/overview/`
(Rust core). ABI: `crates/wheelhouse-ffi/src/overview.rs`. Drawn by
`native/src/uishell/uishell_overview.c` (C). Built in #450's plan steps 1 to 4
(#523, #524, #525, #528), plus the grid rule (#550), layout morphs (#555) and
dragging (#527) (`overview-scene.md:157-169`).

The picture is made in three pure steps: logical layout, then scene layout,
then transition (`overview-scene.md:32-52`; `overview.rs:1-10`).

- **Items and their source.** The live workspaces the sidebar places, and
  nothing else. `wheelhouse_overview_update` reads the sidebar's
  `SurfaceSnapshot` and re-runs `entries` only when the snapshot's revision
  changes (`crates/wheelhouse-ffi/src/overview.rs:149-171`). `entries` walks
  every section depth first and keeps the nodes whose `PresentationState` is
  `Live` (`overview/logical.rs:35-57`). Catalog and latent subjects are left
  out. Whether they should appear is an open question
  (`overview-scene.md:287-288`).
- **Hierarchy and grouping.** It is fixed at two levels below the scene:
  - A `Group` is keyed by the entity at the top of a workspace's placement
    path, below any local sections (`logical.rs:59-81`).
  - A `Cluster` is the node one level below the group head, such as a convoy
    and its vessels (`logical.rs:83-94, 137-141`).
  - Workspaces nothing places go to "Other workspaces" (`logical.rs:10`).
  - A workspace placed twice (a reference under attention, say) appears once,
    at its deepest place (`logical.rs:107-123`).
  - Local sections are not a level (`overview-scene.md:56-58`).
  - Group-by on other facts, such as status, is proposed only
    (`overview-scene.md:257-259, 291-294`).
- **Sort and filter.** Sidebar order throughout, with no sort of its own
  (`logical.rs:112`; `overview-scene.md:243-244`). The only filter is
  collapsing a cluster to its first tile, and the current workspace is
  always shown (`logical.rs:114-115, 162-166`; `window.rs:498`
  `toggle_cluster`). Filters and search are proposed only
  (`overview-scene.md:86-87, 280-281`).
- **The view of one item.** A `Tile` holds the workspace id, a title (its own
  node's label), its kind, the sidebar node's `Presented` (status, attention,
  icon, short and medium labels) and `current` (`logical.rs:96-105`). The ABI
  passes status, attention and icon (`crates/wheelhouse-ffi/src/overview.rs:48-67`),
  but the C draws only the live preview and the title
  (`uishell_overview.c:485-540`). There is one level of detail. The doc's
  "subtitle" (`overview-scene.md:61-63`) and the collapsed convoy's step list
  (`:64-65`) are not drawn.
  - Proposed: tiles showing card facts through #270's profiles, stats, or a
    summary (`overview-scene.md:254-257, 277-278`).
- **Scene layout.** `SceneOptions { mode: ViewMode::{Rows, Grid}, aspect,
  row_window_tiles, packing: GridPacking::{Shelves, Treemap},
  keep_clusters_whole, size_limit, readable_share }` (`overview/scene.rs:10-60`).
  - The grid walks levels, each of which partitions or flows
    (`overview-scene.md:219-222`).
  - "Overview profiles", named sets of these options, are proposed only
    (`overview-scene.md:272-276`).
- **Transition.** A `CameraRig` flies a van Wijk–Nuij zoom path
  (`overview/camera.rs`; `overview-scene.md:89-115`). `morph` animates a
  change of layout (`overview/morph.rs:53`). The scroller handles drag,
  glide and stretch (`overview/scroller.rs`).
- **Actions.** All of them move the camera or change the layout:
  - `open`, `close`, `back`, `pick` (open a workspace) and `zoom_group`;
  - `slide`, `pan`, `zoom_by` and `fit_all`;
  - `set_view_mode`, `set_grid` and `toggle_cluster`;
  - `grab`, `drag` and `release`.

  These are in `overview/window.rs:193-708`, exposed as
  `wheelhouse_overview_*` (`crates/wheelhouse-ffi/src/overview.rs:149-417`).
  There are no subject verbs: picking a tile is the only action on an item.
- **Composes?** No. A tile holds a live workspace preview, not a
  presentation. Proposed: a cluster that partitions recursively, so "a convoy
  takes one cell's worth of space until the camera zooms down into it"
  (`overview-scene.md:268-271`); and "the same hierarchical view, cut down"
  as a View inside a convoy's workspace (`:67-69`). #954's globe-in-a-scatter
  example is newer than both.
- **Lives in:** wheelhouse, `wheelhouse-core::overview`, with
  `wheelhouse-ffi::overview` and `native/src/uishell/uishell_overview.c`.

## 2. The sidebar

Design: `docs/design/sidebar-rules.md`, `sidebar-headers.md` and
`sidebar-cards-and-docking.md`. Rules: `data/sidebar/daily-driver.kdl`.
Core: `crates/wheelhouse-core/src/` (`template_config.rs`, `state.rs`,
`presentation.rs`, `sidebar.rs`, `sidebar_arrangement.rs`, `records.rs`).
Drawn by `native/src/uishell/uishell_sidebar.c` and, minimally, by
`web/src/main.tsx`.

- **Items and their source.**
  - Flotilla subjects come from flotillad's described tables through
    `crates/wheelhouse-tables`: `project`, `convoy`, `session`, `cr` and
    `issue`, with parents in `subject.parent` (`data/sidebar/daily-driver.kdl:2-7`).
  - Git entities (`repo`, `worktree`) come from the git watcher, in a
    separate `region "git"` using the older `placement` loops
    (`daily-driver.kdl:278-305`).
  - Local entities are `.section`, `.group`, `.ref` (pins) and `.workspace`
    (`presentation.rs:56-82`), stored in `DashboardState.local`
    (`records.rs:78-80`).
  - Terminals are not rows: a row is a workspace, and its terminals are Slots
    in it (`sidebar-headers.md:39-46`).
- **Hierarchy and grouping.**
  - One tree is built from `roots`, then a `rule` per node, then `children`
    entries, then a `default` rule (`template_config.rs:1176-1263`;
    `daily-driver.kdl:91-165`). Parent keys are `subject.parent`, `.section`,
    `.group` and `flotilla.project` (`template_config.rs:1165-1169`).
  - Each node has a `Role`: `Row`, `Card`, `Chip`, `Section`, `Container` or
    `PassThrough` (`presentation.rs:100-116`). Only a depth-0 node can be a
    card, and `cr` and `issue` are always chips (`presentation.rs:219-274`).
  - Depth is unbounded apart from a recursion guard of 64 (`state.rs:803`).
  - A subject has one home; anywhere else it appears as a
    `PlacementKey::Reference` (`crates/wheelhouse-core/src/lib.rs:563-576`).
  - Sections are regions with `default-host` and `order` hints. Where they
    sit is reconciled and stored by `sidebar_arrangement.rs` (#162, closed:
    KDL declares what, the layout stores where). Keys that no longer resolve
    are kept and flagged rather than dropped (`sidebar_arrangement.rs:168-196`).
  - #837 (open): the C still branches on kinds (`uishell_sidebar.c:3143,
    3176, 3386, 3480`) instead of drawing by role alone.
  - Group nodes from a group-by are proposed only (`sidebar-rules.md:114-122`;
    #835 open).
- **Sort and filter.**
  - Declared in KDL: each `children` entry takes `order=`, `collapsed`,
    `hidden`, `inline`, `tier` and `hide` blocks, and declares the sorts and
    Show filters on offer (`template_config.rs:1200-1290`).
  - Stored per parent as `LevelView { show, sort }`
    (`crates/wheelhouse-core/src/lib.rs:216-224`), with hand order
    (`row_orders`) and collapse in the dashboard record (`records.rs:63-77`).
    Hand order is ignored while a sort is chosen (`state.rs:2258-2262`).
  - Summary rows ("3 finished", "+N" chips) report what a level's Show
    filters hide (`state.rs:44-153`; `presentation.rs:337-393`;
    #835/#949). The level menu shipped in #930.
- **The view of one item.**
  - A rule names a template through `apply-template` (`project/native`,
    `convoy/native`, `wheelhouse/entry`, …), built from fields and fragments.
  - `presents=` gives the typed `Presented` values: status, attention, icon,
    and short and medium labels (`presentation.rs:431-445`;
    `template_config.rs:2321-2330`; `daily-driver.kdl:166-226`).
  - `tier=` chooses an abbreviation level, the only level-of-detail control.
  - A `PlacementNode` carries `content` and `detail` (`Content`: rendered
    fields, presented, controls, chrome), plus `form` and `layout` hints
    (`presentation.rs:277-300`).
  - Row anatomy is icon, name, chips and status slot, with `⋯` on hover
    (`sidebar-headers.md:68-80`).
- **Actions.**
  - Intents: Activate, TogglePlacement, NewWorkspace, CloseWorkspace (detach,
    close or remove), Rename, Mood, SetWorkspaceHome, CopySubjectUrl,
    SetLevelShow, SetLevelSort and ResetLevel (`sidebar.rs:52-145`).
  - `Sidebar::level_menu` gives a level's ⋯ menu (`sidebar.rs:1784-1832`).
  - Drag reorder is `set_sibling_order` (`sidebar.rs:938`). Writing
    re-parenting back to Flotilla is proposed (flotilla#4706).
  - No Flotilla verbs from `rigging-verbs`.
- **Composes?** Partly. Rows nest to any depth and chips sit inline, but
  every level uses the same tree-of-rows renderer. A pinned card is a `.ref`
  inside a local group. A recursive Controlled Split as an inner control
  surface is proposed (`sidebar-cards-and-docking.md:185-201`; #164).
- **"Sidebar templates."** There is no separate sidebar-template object. The
  term means KDL `template`, `fragment` and `rule`. Workspace layouts are
  meant to be "templates, like the sidebar templates"
  (`subject-workspaces.md:104-108`).
- **Lives in:** wheelhouse, `wheelhouse-core` (the modules above),
  `wheelhouse-ffi::stream`, and `native/src/uishell/uishell_sidebar.c`.
  The config is layered: user, repo, project, fleet, then bundled
  (`template_config.rs:458-488`).

## 3. Cards

Core: `crates/wheelhouse-core/src/detail.rs`. ABI: `crates/wheelhouse-ffi/src/card.rs`.
C: `native/src/uishell/uishell_hover_cards.c` and `uishell_detached_cards.c`.

- **Items and their source.** Any catalog entity, asked for by identity, not
  by placement (`crates/wheelhouse-ffi/src/card.rs:1-5`). A `DetailCard`
  holds:
  - the entity and its label;
  - its fields;
  - the `workspace_id` to preview;
  - the primary intent;
  - its `Presented`.

  These are at `detail.rs:46-61`. Content comes from the KDL `<kind>/detail`
  templates (`daily-driver.kdl:228-260`).
- **Hierarchy and grouping.**
  - A card has fixed sections, header, facts and related, from the field
    roles Identity, Title, State, Fact and Relation
    (`template_config.rs:2293-2302`).
  - A card is placed as Transient (hover), Float, Inline (under its row) or
    Pinned (`uishell_sidebar.c:174-180`). Pins are `.ref` entities in local
    groups (`uishell_detached_cards.c:173-260`).
- **Sort and filter.** None of its own. Related items are deduplicated
  (`detail.rs:91-98`).
- **The view of one item.**
  - C draws the header, facts, related, then the preview
    (`uishell_hover_cards.c:766-774`).
  - There are two levels of detail: ⓘ switches the facts between a compact
    strip and a detailed column (`uishell_hover_cards.c:541-549, 901-904`),
    and a pinned card collapses to a compact row
    (`uishell_detached_cards.c:1076-1098`).
- **Actions.**
  - The cap (#269, closed) holds the entity actions, an overflow `⋯`, ⓘ, Pin,
    ⤡ back to row, and × (`uishell_hover_cards.c:812-934`). Its background
    drags the card, which is the drag-handle part of #339 (#809).
  - The core supplies only a primary action and copy-url
    (`crates/wheelhouse-ffi/src/card.rs:121-136`).
  - Related items act like row chips (`uishell_hover_cards.c:585-609`).
- **Settings and profiles (#270, open, a brainstorm).** Nothing is built
  (`crates/wheelhouse-core/src/profile.rs` is perf instrumentation). The plan
  in `docs/design/drag-model.md:230-239`:
  - RAD schemas for `pinned_cards` and `card`;
  - profiles as preset tables, like theme presets;
  - a ⚙ popover and a ‹ name › switcher.

  The overview means to reuse these profiles for tiles
  (`overview-scene.md:69-70, 254-255, 272-275`).
- **Tag (#339, open, needs a rewrite).** A tag-style cap with the title in
  it, to be tried as variants. Not built.
- **Composes?** One level. A card holds related mini-rows with their own
  chips and one level of side cards (`sidebar-cards-and-docking.md:115-118`),
  plus a live workspace preview (`uishell_hover_cards.c:698`). Cards don't
  nest cards beyond that.
- **Lives in:** wheelhouse, `wheelhouse-core::detail`, `wheelhouse-ffi::card`,
  and the two C files. The web front end has no cards.

## 4. binnacle: described tables and Presentations (#505)

- **Items and their source.** A Described Table arrives over the wire as a
  `table` message carrying a schema, then rows, then `upsert`, `delete`,
  `resync`, `synced`, `count` and `values` messages (binnacle
  `crates/binnacle-described/src/message.rs:19-54`).
  - `Schema { fields, primary_key, foreign_keys, subject, facets }`
    (`message.rs:86-95`).
  - `Field { name, field_type, title, roles, sortable, where_operators,
    categories, unit, … }` (`message.rs:173-186`).
  - The source is `DescribedSource` (`source.rs:306`). It does no I/O of its
    own: it asks its host to `OpenWatch`, `InvokeVerb` or `FollowCommand`
    (`scope.rs:78-95`).
  - The table list comes from `GET /tables` (`listing.rs:11-31`).
- **Hierarchy and grouping.**
  - A row's address is its `Subject { kind, field }` (`message.rs:100`).
  - Foreign keys carry `Relation::Parent` or `Relation::FacetOf`
    (`facet.rs:14-23`). The source builds no tree from them; a surface
    follows the keys (binnacle `CONTEXT.md:101-103`).
  - Grouping and pivots: `binnacle-core` `Grouping { row_levels, col_levels,
    values, slicers, … }` (`crates/binnacle-core/src/grouping.rs:341`),
    drawn as Outline or Header (`:246`). `binnacle-group` answers grouped
    View Specs over an aggregate backend (`crates/binnacle-group/src/lib.rs:1-21`).
- **Sort and filter.**
  - The View Spec gives each axis a quick filter, Conditions, a sort and
    hidden items (`crates/binnacle-layout/src/view.rs:21-54`).
  - Conditions go to the server as `where`, and every row is still filtered
    on the client (binnacle `CONTEXT.md:94`).
  - The Layout document is `Layout { version, view, order, pins, sizes,
    bands }`, combined part by part with `Layout::layered`
    (`crates/binnacle-layout/src/lib.rs:50-74, 320`).
- **The view of one item.**
  - A cell is a typed `binnacle_format::Value`, formatted by unit and `Role`
    (`crates/binnacle-format/src/lib.rs:26-48`; `format.rs:92-128`).
  - The only levels of detail are hiding and pinning columns: nested columns
    are hidden and key/state columns pinned by default
    (`crates/binnacle-described/src/layout.rs:55-86`).
  - There is no per-row detail view and no per-column renderer.
  - Charts: `ChartSpec::{Bar, Stat, Gauge}` compile to a pivot Grouping over
    the same source (`crates/binnacle-chart/src/spec.rs:12-16`; `lib.rs:1-9`).
- **Actions.**
  - `RowAction { kind: ActionKind::{Invoke, Open}, label, key, picks,
    confirm, destructive, default, broken, params, … }`
    (`crates/binnacle-core/src/actions.rs:22, 65-77`).
  - Open actions come from Facets, which carry a recipe: `cleat-session`,
    `agent-session`, `jackstay`, `url` or `command`
    (`crates/binnacle-described/src/facet.rs:56-77`).
  - Invoke actions come from verbs, through rigging-verbs (section 5).
- **Composes?** No. A nested object or array is one JSON cell
  (`Value::Nested`), hidden by default.
  - Proposed in #505: "rich cells are embedded Views", and embedding is
    config. Wheelhouse's glossary allows "a text View in a table cell"
    (`CONTEXT.md:383-385`).
- **#505's Presentation (proposed).**
  - A HATEOAS root document.
  - A Presentation catalogue, replacing Flotilla's `views`, layered with
    config and saved state.
  - An `open` relation registry.
  - Setter verbs whose edits stay pending until the server's `upsert`.
  - Charts and graphs later.
  - #577 (open) holds Wheelhouse's side: Presentations from a
    `presentations` table (flotilla#4207, flotilla#4183).
- **How Wheelhouse opens them.**
  - `crates/wheelhouse-tables` parses a link such as
    `http://…/tables/{t}?namespace=&where=` (`described.rs:41-75`) and opens
    a `DescribedSource` (`:130-133`).
  - It lays the table out with `source.presentation(None, None)` (no server
    view and no user Layout) and hides untitled fields (`described.rs:207-213`).
  - `declare` registers actions (`described.rs:179`), but Wheelhouse never
    builds a `Verbs`, so no Invoke actions appear. `Table::pump` handles only
    ViewRequested, Copy and Find, so neither `ActionInvoked` nor `FacetOpened`
    is acted on (`crates/wheelhouse-tables/src/lib.rs:605-627`).
  - The sidebar's subjects come from the same tables through a separate path,
    with no grid: `provider.rs`, `subjects.rs`, and `opens.rs`, which uses
    `group_by_presentation` to publish facets as layout slots
    (`crates/wheelhouse-tables/src/opens.rs:1-13, 106`).
  - The canned tables from #506 are `records`, `huge` and `live`
    (`crates/wheelhouse-tables/src/lib.rs:36`).
- **Lives in:** binnacle, in the crates `binnacle-described`, `-layout`,
  `-core`, `-format`, `-group`, `-chart`, `-memory` and `-described-http`.
  Wheelhouse uses them from `wheelhouse-tables` and `wheelhouse-ffi`.

## 5. rigging-verbs

rigging `crates/rigging-verbs`: "the one client model of flotilla's verbs",
with no I/O and wasm-buildable (`src/lib.rs:1-14`).

- **Items and their source.** Rows of Flotilla's `verbs` and `verbs_params`
  tables, held in a `Catalogue` (`catalogue.rs:85`).
  - `Verb { name ("<kind>.<verb>"), subject, label, help, key, default,
    effect, idempotent, picks, conditions, confirm, reads, result_subject,
    source, broken }` (`catalogue.rs:31-54`).
  - `Effect::{Read, Write, Destructive}` and `Picks::{One, Each, Set}`
    (`:13, 23`).
  - `Param { name, label, ty, required, default, options, pick_view,
    pick_where }` (`:58-73`).
- **Hierarchy and grouping.** Verbs are grouped by subject kind (`verbs_for`,
  `default_for`; `catalogue.rs:122-151`). The catalogue is otherwise flat.
- **Sort and filter.**
  - Name order only.
  - The per-item rule is `applies(verb, row)`, which evaluates the verb's
    `when` conditions through rigging-condition and answers `Applies` or
    `NotApplicable { condition }` (`legacy.rs:14-29`). It is marked for
    removal once flotilla#4215 lands (`legacy.rs:1-5`).
- **The view of one item.**
  - Label, help, key and confirm text. `confirm_text` fills `{column}` from
    the row (`confirm.rs:9`).
  - Parameters with a `Subject` type pick from a view (`pick_view`,
    `pick_where`).
- **Actions.**
  - The envelope (`wire.rs:1-70`): `Invocation { invocation, subjects,
    params }` is sent to `POST /verbs/{name}`.
  - The answer is `Invoked { outcomes }` (200) or `Accepted { command }`
    (202). Each `Outcome` has a status: `Done`, `NotApplicable`, `Refused`
    or `Failed`.
  - Invoking is not in the crate. flotilla#4209's comment plans it over
    `rigging-http-client`. Today binnacle does it: `verb_action`
    (`source.rs:2148-2178`), `invoke` (`:840-890`) and `verb_answered`
    (`:893-980`).
- **Composes?** Not applicable.
- **Lives in:** rigging, `rigging-verbs`, used by `binnacle-described`.
  Wheelhouse doesn't depend on it directly (`Cargo.toml:38-44`).

## 6. Conversation content: presentation rules (#682) and Side Views (#700)

### Conversation presentation rules (#682, open, being grilled)

- **Items and their source.** Agent events from `conversation-events`
  (`Cargo.toml:46`) are folded in `crates/wheelhouse-rich-text/src/conversation.rs`.
  - Item bodies are Text, Reasoning, Tool, Subagent, Divider, Notice and
    Question (`conversation.rs:209-250`).
  - Messages are sorted by sender into Notice, Message and Command sections
    (`:388-446`).
  - Tool kinds are Shell, Edit, Read, Search, Agent, Web, Mcp and Other
    (`crates/wheelhouse-rich-text/src/tree.rs:255-265`).
- **Hierarchy and grouping.**
  - Containers are Turn, Section and ToolRun (`tree.rs:66-72`).
  - A Tool Run is two or more consecutive calls, regrouped incrementally
    (`conversation.rs:1691-1779`).
  - A subagent's thread nests inside the tool call that started it
    (`:1610-1624`).
- **Sort and filter.**
  - Order is the event order.
  - Built: one hard-coded "chat" rule table in C. Rules match on kind, role,
    section and status, and the first match wins. It collapses tool runs,
    tool calls, reasoning, notices, commands and subagents by default, and
    draws user turns as right-aligned bubbles
    (`native/src/uishell/uishell_rich_text.c:854-914`).
  - Collapse state is per View, in Rust
    (`crates/wheelhouse-rich-text/src/view.rs:108, 195, 533`).
  - The style set is chosen by the View setting `container_styles`
    (`native/src/uishell/uishell_renderers.h:83`).
  - #682 proposes, per content class, shown, folded to a marker, or hidden;
    page, bubble or note; and open or collapsed, by kind or recency. Where
    the rules live is open: Container Styles, a user rule file, or shared
    through core for TUI and web. None of this is built.
- **The view of one item.**
  - A section header shows section, name, title, tool, status and duration
    (`tree.rs:321-331`).
  - A run summary reads "Ran 3 commands · edited 2 files · …"
    (`tree.rs:335-382`).
  - The result body is chosen by kind: code, matches, markdown, diff or log
    (`conversation.rs:702-765`).
  - Levels of detail: collapsed (header only), expanded, and Expand on a
    capped block (`uishell_rich_text.c:3622`).
- **Actions.**
  - `CopyAction` Message, ToolOutput and Command (`conversation.rs:1958-2032`),
    offered per style rule (`uishell_rich_text.c:835-837`).
  - Remove on a queued prompt (`:861-863`).
  - A subagent's header opens its thread (`:804, 875`).
- **Composes?** Yes, inside Rich Text. Containers nest, and embeds such as
  tables, code and A2UI surfaces are drawn by media type through Handlers
  (`conversation.rs:270, 666`; `uishell_renderers.h:232-233`). An Embedded
  View's state belongs to its parent (`CONTEXT.md:383-385`).
- **Lives in:** wheelhouse, `wheelhouse-rich-text` (model) and
  `native/src/uishell/uishell_rich_text.c` (rules, in C).

### Side Views shown by their own Renderers (#700, open, mostly built)

- **Items and their source.** Per-thread state documents (`StateSnapshot`,
  `StateDelta`) typed as Checklist or Tasks
  (`crates/wheelhouse-rich-text/src/documents.rs:25, 56-59`;
  `crates/wheelhouse-ffi/src/agent_documents.rs`).
- **Grouping, sort and filter.** A checklist keeps the agent's order. Tasks
  put running tasks first, then an "N finished" fold, collapsed by default
  (`native/src/uishell/uishell_agent_documents.c:230-272, 361-388`). The
  fold is the same idea as the sidebar's summary rows.
- **The view of one item.** One row:
  - a checklist row is a status icon plus `activeForm` or the text;
  - a task row is a kind icon, title, status and elapsed time
    (`uishell_agent_documents.c:260-265, 303-313, 390-401`).

  There is one level of detail.
- **Actions.** Open thread, Open output, Jump to tool call, and Stop
  (`uishell_agent_documents.c:402-441`).
- **Placement.** `Content::HostDocument { relative_to, key }` follows the
  host Slot (`crates/wheelhouse-core/src/suggested_layout.rs:115-200`).
  Renderers and Handlers are registered by media type
  (`uishell_renderers.h:157-165, 234-235`). One caveat: the media type is
  picked from the key's name (`uishell_workspace_store.c:802-809`).
- **Composes?** Not inside a row. Side Views compose beside the chat as Slots
  in the View Dock (#697; `CONTEXT.md:387-389`), deliberately outside the
  Rich Text flow (#692).
- **Lives in:** wheelhouse, in `wheelhouse-rich-text::documents`,
  `wheelhouse-ffi::agent_documents` and
  `native/src/uishell/uishell_agent_documents.c`.

## Summary of the axes

| | Items from | Hierarchy | Sort / filter | Item view, levels | Actions | Composes | Where |
|---|---|---|---|---|---|---|---|
| Overview | sidebar's live nodes | group, cluster, tile (fixed) | sidebar order; cluster collapse | preview and title; 1 level | camera and layout only | no (proposed) | wh core `overview` + C |
| Sidebar | described tables, git watcher, local records | KDL rule tree, any depth; roles | KDL-declared, stored `LevelView`; summary rows | KDL template + `Presented`; `tier` | intents, level menu, drag | rows nest; one renderer | wh core + C (+ web) |
| Cards | any catalog entity | fixed header/facts/related | none | `*/detail` template; compact, detailed, pinned-compact | cap; primary + copy-url | one level (related, preview) | wh core `detail` + C |
| binnacle | described tables (wire) | parent/facet keys; pivots | View Spec, `where` | typed cell + unit; hide/pin | `RowAction` Invoke/Open | no (proposed) | binnacle crates |
| rigging-verbs | `verbs`, `verbs_params` tables | by subject kind | `when` per row | label, confirm, params | envelope; invoke in binnacle | n/a | rigging |
| Conversation | conversation events | turn, section, tool run, nested threads | event order; C rule table | header/summary/body by kind; collapsed, expanded | copy, remove, open thread | yes (containers, embeds) | wh rich-text + C |
| Side Views | agent state documents | flat; "N finished" fold | running first | one row | open, jump, stop | beside, via View Dock | wh rich-text + C |

## Overlaps and clashes

| # | Topic | Versions involved | Overlap or clash | Evidence |
|---|---|---|---|---|
| 1 | The name "presentation" | wh core, binnacle, #505 | Clash. `wheelhouse_core::presentation` is the sidebar's placement tree; `PresentationState` is live-ness; binnacle's `presentation()` is a layered Layout; `Facet.presentation` is an open kind; #505's Presentation is a served catalogue entry. None is the map's "presentation". | `presentation.rs:1, 401`; binnacle `layout.rs:135`, `facet.rs:60`; #505 |
| 2 | Logical structure | overview, sidebar | Overlap, by derivation. The overview has no hierarchy of its own: it re-reads the sidebar's `SurfaceSnapshot` and flattens it to a fixed group > cluster > tile. Any sidebar change reshapes the overview, and the overview can't group differently from the sidebar. | `logical.rs:35-168`; `ffi/overview.rs:149-171` |
| 3 | Hierarchy source | sidebar, binnacle, overview | Clash. The sidebar declares parents in KDL rules over `subject.parent` and local records. binnacle has `Relation::Parent` foreign keys but builds no tree. The overview takes the sidebar's tree minus local sections. #505's later comment wants related tables from reference columns plus `under` (flotilla#4108), not foreign keys. | `template_config.rs:1165-1263`; binnacle `facet.rs:14-23`, `CONTEXT.md:101`; `overview-scene.md:56-58` |
| 4 | Grouping | overview, sidebar, binnacle | Overlap of concept, three implementations. Overview groups are the top placement entity; sidebar group-by nodes are proposed (#835); binnacle has real pivots (`Grouping`, `binnacle-group`). Group-by-as-query vs groups people drag between is open in both wh docs. | `logical.rs:59-81`; `sidebar-rules.md:114-122`; binnacle `grouping.rs:341`; `overview-scene.md:291-294` |
| 5 | Sort and filter | sidebar, binnacle, Side Views, overview | Overlap. The sidebar's `LevelView { show, sort }` is per parent and stored in the dashboard record; binnacle's View Spec has per-axis filter, sort and hidden items, stored in a layered Layout; Side Views hard-code running-first; the overview has none. Two stored formats for one idea. | `lib.rs:216-224`, `records.rs:63-77`; binnacle `view.rs:21-54`, `lib.rs:50-74` |
| 6 | "What's hidden" summaries | sidebar, Side Views, conversation | Overlap. Sidebar summary rows ("3 finished", "+N"), Tasks' "N finished" fold and the tool-run summary ("Ran 3 commands · …") are three versions of one aggregate-of-hidden-children item. | `state.rs:44-153`; `uishell_agent_documents.c:361-388`; `tree.rs:335-382` |
| 7 | Item view | sidebar, cards, overview, binnacle | Overlap, with a mismatch. Sidebar rows and cards are both KDL templates (`<kind>/…` and `<kind>/detail`) sharing `Presented`, which the overview also carries but doesn't draw. binnacle formats one cell at a time with no row template. There is no shared notion of an item view across wh and binnacle. | `presentation.rs:431-445`; `detail.rs:46-61`; `ffi/overview.rs:48-67`; binnacle `layout.rs:55-86` |
| 8 | Levels of detail | sidebar, cards, conversation, overview | Overlap, each ad hoc: `tier=` abbreviation; card compact/detailed (ⓘ) and pinned-compact; conversation collapsed/expanded; overview tile only. #270 profiles and "overview profiles" are two proposed versions of named detail sets, and the overview says it will reuse #270's. | `uishell_hover_cards.c:541-549`; `overview-scene.md:69-70, 272-276`; `drag-model.md:230-239` |
| 9 | Profiles and presets | cards #270, overview | Overlap, proposed only on both sides. Card profiles are planned as RAD preset tables; overview profiles name sets of scene options. Not designed together. | #270; `overview-scene.md:272-276` |
| 10 | Actions | sidebar, cards, binnacle, rigging-verbs, Side Views, conversation | Clash. Four action models: sidebar intents and level menus (core `sidebar.rs`); a card's primary plus copy-url (`card.rs`); binnacle `RowAction` from facets and verbs; per-renderer C menus (Side Views, conversation copy actions). Flotilla verbs reach none of the Wheelhouse surfaces: Wheelhouse never builds `Verbs`, and its table pump drops `ActionInvoked` and `FacetOpened`. | `sidebar.rs:52-145`; `ffi/card.rs:121-136`; binnacle `actions.rs:22-77`; `wheelhouse-tables/src/lib.rs:605-627` |
| 11 | Where verbs and invoke live | rigging-verbs, binnacle | Clash of plan and code. The plan (flotilla#4209) puts invoke in rigging-verbs over `rigging-http-client`; the code does it in `binnacle-described`. The `when` evaluator is marked legacy (flotilla#4215). | rigging `lib.rs:1-14`, `legacy.rs:1-5`; binnacle `source.rs:840-980` |
| 12 | Composition | all | Mostly unbuilt. Only Rich Text composes (containers nest, embeds by media type, including tables, #561). The sidebar nests rows of one kind; cards go one level deep; the overview, binnacle and Side Views don't compose. #505's "rich cells are embedded Views" and the overview's recursive cluster are proposals. Table-in-text exists; text-in-table and presentation-in-tile don't. | `uishell_renderers.h:232-235`; `CONTEXT.md:383-385`; #505; `overview-scene.md:268-271` |
| 13 | Where rules are declared vs stored | sidebar, binnacle, conversation, cards | Clash. Sidebar: KDL declares, the dashboard record and RAD layout store (#162). binnacle: JSON/CBOR `Layout`, layered default > server view > user. Conversation: hard-coded C table, View setting picks the set; #682 leaves the home open. Cards: KDL templates, pins as local `.ref` records, settings planned in RAD (#270). | `template_config.rs:458-488`; `records.rs:48-81`; binnacle `layout.rs:135-145`; `uishell_rich_text.c:854-889` |
| 14 | Core vs C | sidebar, cards, conversation, Side Views, overview | Clash of placement. The overview's model is pure Rust core; the sidebar's is core with C kind checks left (#837); the cards' cap and placements, the conversation's rules and the Side Views' sort and fold are all in C. Web and TUI can't share them. | #837; `uishell_hover_cards.c:812-934`; `uishell_rich_text.c:854-914`; `uishell_agent_documents.c` |
| 15 | Which items exist | overview, sidebar, cards | Overlap with a gap. The sidebar shows catalog, latent and live subjects; cards show any entity by identity; the overview shows only live workspaces. One item set filtered three ways, with the filter implicit in each. | `presentation.rs:401-416`; `logical.rs:39`; `ffi/card.rs:1-5` |
| 16 | Crate boundaries | wh, binnacle, rigging | Shared crates wait for the monorepo (#954). Today the item tree is in `wheelhouse-core`, tables and layout in binnacle, and verbs in rigging, all locked in Cargo. binnacle is pinned to a branch, not main. | `Cargo.toml:30-44`; flotilla#4659 |
