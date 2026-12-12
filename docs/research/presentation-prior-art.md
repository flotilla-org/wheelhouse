# Presentations: prior art for composable views over one data model (researched 2026-12-12)

Research for #956, part of the map "the way to one composable presentation
model is clear" (#954). The question: what prior art separates a logical
structure (items, grouping, sort, filter) from presentations and item views,
and composes them recursively? What should Wheelhouse borrow, and what should
it avoid?

The model this is written for:

- The sidebar, the overview scene (rows, grid, and later 3D surfaces such as a
  globe), and server-described binnacle tables and charts are all
  presentations of one structure.
- An item view can itself be a presentation of the item's children, such as
  the overview as a scatter plot of projects where each point is a small globe
  of that project's agents.
- The implementation is native and incremental: snapshots plus deltas, a Rust
  core, a C renderer drawing through a camera.

**Sources.** Facts were read on 2026-12-12 from official docs, papers and
source code. Apple's docs were read through their DocC JSON
(`developer.apple.com/tutorials/data/documentation/...json`); the URLs below
are the human pages. Claims marked **[memory]** are prior knowledge that I
could not re-read today, because the source was unreachable (Observable's
site rate-limited, the Airbnb post returned 403, Pawson's thesis PDF would
not extract, the Reactive Vega paper's page 404s). Treat those as leads, not
citations.

---

## Summary

Every system that composes well splits the same three things apart:

1. **Structure:** data, plus transforms that filter, group, sort and
   aggregate it. Vega-Lite's `transform`, Tableau's shelves, Notion's view
   settings, `d3.hierarchy` plus `stratify`.
2. **Presentation (layout):** a function from the structure and a size or
   viewport to positions. Vega-Lite's facet and concat, compositional layout's
   sections and groups, SwiftUI `Layout`, slivers, d3's `treemap` and `pack`.
3. **Item view:** what draws one item. Marks, cells, cards, GT's `<gtView>`
   methods, Eagle Mode panels.

They differ in **where recursion is allowed**. The charting grammars and the
"views over a database" products limit nesting on purpose. Vega-Lite layers
can't hold facets. Airtable groups stop at three levels. Tableau's viz in
tooltip is one level deep and a static image. The systems that recurse without
limit are the layout and zoom systems: compositional layout (a group *is* an
item), d3 hierarchies, Eagle Mode panels, and Pad++ portals. Those that
recurse *and* stay cheap gate each level on on-screen size. Eagle Mode
creates a panel's children only when the panel is big enough, and deletes
them when it shrinks. That is the piece Wheelhouse's "point is a small globe"
example needs most.

They differ again in **how updates flow**. Vega's dataflow and Apple's
diffable snapshots are the two good models: changes are keyed by stable
identity, split into add, remove and modify, and only touched parts are
re-rendered. Observable Plot and d3 recompute everything and leave animation
to the caller.

---

## 1. Grammar of graphics: Vega-Lite / Vega and Observable Plot

### Vega-Lite and Vega

**Data, grouping, presentation, item views.**
- Data is a table. An encoding maps a field to a channel such as `x`, `y`,
  `color`, `size`, `row`, `column` or `facet`, each with its own `scale`,
  `axis` and `legend` ([encoding](https://vega.github.io/vega-lite/docs/encoding.html)).
- Grouping is transforms: a view-level `transform` array, then inline field
  transforms. "the view-level transforms are executed first... Then the inline
  transforms are executed in this order: bin, timeUnit, aggregate, sort, and
  stack" ([transform](https://vega.github.io/vega-lite/docs/transform.html)).
- The item view is a **mark**, and a mark is a leaf: it cannot contain a
  chart. Nesting happens only between views.

**Composition.** Views compose with `layer`, `hconcat`/`vconcat`, `facet` and
`repeat`. "Through this hierarchical composition, you can create a whole
dashboard as a single specification"
([composition](https://vega.github.io/vega-lite/docs/composition.html)). The
rules are restrictive:
- "you can only layer single or layered views"; "layering facet
  specifications is not allowed. Instead, use the facet operator and place a
  layer inside a facet" ([layer](https://vega.github.io/vega-lite/docs/layer.html)).
- A facet's `spec` is typed "LayerSpec | UnitSpec"
  ([facet](https://vega.github.io/vega-lite/docs/facet.html)).
- `repeat` "allows full replication of a data set in each view", where facet
  partitions it ([repeat](https://vega.github.io/vega-lite/docs/repeat.html)).
- **Scale resolution** is explicit. Composed views union scale domains by
  default, and `resolve` makes a scale, axis or legend `shared` or
  `independent` per channel. Facet and layer default to shared; repeat
  defaults to independent position scales
  ([composition](https://vega.github.io/vega-lite/docs/composition.html)).

**Live updates.** Vega-Lite compiles to Vega, which is a reactive dataflow.
- `view.change(name, changeset)` queues a change; `runAsync` evaluates it.
  "Any scenegraph elements modified during dataflow evaluation will
  automatically be re-rendered", and `view.dirty(item)` populates "a dirty
  list for incremental rendering"
  ([View API](https://vega.github.io/vega/docs/api/view/)).
- The changeset in source has `insert`, `remove` and `modify`, each by tuple
  or by predicate
  ([ChangeSet.js](https://github.com/vega/vega/blob/main/packages/vega-dataflow/src/ChangeSet.js)).
  A `Pulse` carries "a change-set of added, removed or modified data tuples",
  with visit flags `ADD`, `REM`, `MOD`, and tracks per-field modification so
  that operators can skip work when their inputs did not change
  ([Pulse.js](https://github.com/vega/vega/blob/main/packages/vega-dataflow/src/Pulse.js)).
- Operators are incremental where they can be. `Aggregate` keeps its cells
  and applies `aggr.rem(t)` for removed tuples and `aggr.add(t)` for added
  ones, falling back to a full pass from `SOURCE` only when its parameters
  change ([Aggregate.js](https://github.com/vega/vega/blob/main/packages/vega-transforms/src/Aggregate.js)).
- One cost to note: `changeset.pulse` begins by building a lookup over all
  current tuples (`cur[tupleid(tuples[i])] = 1`), which is O(n) at the source
  for every change, however small (ChangeSet.js, above).
- The design is from the Reactive Vega paper (Satyanarayan et al., InfoVis
  2015) **[memory]**: streaming dataflow with the scenegraph as operators,
  so data and interaction updates share one propagation.

**Carries over.** The pipeline shape (transforms, then layout, then marks),
explicit shared or independent scales across composed views, add/remove/
modify pulses with field-level dirty flags, and incremental aggregates. Vega's
dataflow is close to what Wheelhouse's core wants.

**Doesn't.** The nesting grammar is not uniform. A mark can't be a chart, and
the allowed nesting of layer, facet and concat is a fixed table. Source
ingestion is O(n) per change.

### Observable Plot

Read from the docs' source on GitHub, as the site rate-limited.
- Faceting "partitions data by ordinal or categorical value and then repeats a
  plot for each partition", through the `fx` and `fy` channels. It needs
  discrete data: quantitative data has to be binned or given an `interval`
  ([facets.md](https://github.com/observablehq/plot/blob/main/docs/features/facets.md)).
- Facet channels can be set per mark, and are "computed prior to the mark’s
  transform" (same page).
- Plot's argument is that marks beat chart types: "you can compose multiple
  marks of different types into a single plot", and you "can even use
  *array*.map to create multiple marks from nested data"
  ([marks.md](https://github.com/observablehq/plot/blob/main/docs/features/marks.md)).
  Scales are shared: changing one "affects the appearance of all marks that
  use the scale" (same page).
- **Updates:** none. `Plot.plot(options)` "Renders a new plot... returning a
  SVG or HTML figure element"
  ([plots.md](https://github.com/observablehq/plot/blob/main/docs/features/plots.md)).
  A change means a new plot.

**Carries over.** Facet as a channel on a mark, rather than a wrapper around
a chart, is a neat way to say "group these items into small multiples".
**Doesn't.** Whole re-render per change, and one level of facets (`fx` by
`fy`).

---

## 2. Tableau (VizQL / Polaris)

- Polaris "extends the well-known Pivot Table interface" and generates "a
  precise set of relational queries from the visual specifications"
  ([Polaris](https://graphics.stanford.edu/papers/polaris/), InfoVis 2000).
  The visual spec is the query; VizQL is its commercial descendant (Tableau's
  own VizQL page refused the fetch).
- Structure is built on shelves: "When you place a dimension on the Rows or
  Columns shelves, headers for the members of that dimension are created"
  ([shelves](https://help.tableau.com/current/pro/desktop/en-us/buildmanual_shelves.htm)).
  Small multiples are therefore what dimensions on rows and columns do; the
  Pages shelf adds a paged dimension.
- The item view is a mark, encoded by the Marks card (color, size, shape,
  label, detail, tooltip). Each mark "corresponds to a row (or a group of
  rows) in your data source", and the order of dimensions on the Marks card
  "is hierarchical from top to bottom, and affects sorting in the view"
  ([marks](https://help.tableau.com/current/pro/desktop/en-us/viewparts_marks_markproperties.htm)).
- **Nested view per mark:** Viz in Tooltip embeds another sheet, filtered to
  the hovered mark. But it "is a static image of a target view, not an
  interactive sheet", and a tooltip view "cannot have its own Viz in Tooltip"
  ([viz in tooltip](https://help.tableau.com/current/pro/desktop/en-us/viz_in_tooltip.htm)).
- Per-sheet versus shared: tooltips are "specified on a per-sheet basis", but
  shape encodings "are shared across multiple worksheets that use the same
  data source" (marks page).
- Live updates: not covered by the pages read. Tableau's model is re-query
  on change (live connection) or extract refresh **[memory]**.

**Carries over.** Viz in Tooltip is exactly "an item view is a presentation
of the item's data, filtered to the item". Its filter rule (target filtered
on "All Fields" or "Selected Fields") is the parent-to-child binding. Shared
encodings across sheets argue for a status color defined once per structure.
**Doesn't.** One level, as a static image. Wheelhouse wants recursion and
live nested views.

---

## 3. Several views over one database: Notion, Airtable, Datasette

### Notion
- A database has views (Table, Board, Timeline, Calendar, List, Gallery,
  Chart). Each has Layout, Property visibility, Filter, Sort, Group and
  Sub-group ("a second layer of grouping within your existing groups")
  ([views, filters and sorts](https://www.notion.com/help/views-filters-and-sorts)).
- "Each database view has its own settings" (same page).
- A linked database is a view of another database placed on a page: "filters
  and views only apply to the linked instance"
  ([linked databases](https://www.notion.com/help/guides/using-linked-databases)).
- The Views API (from version 2025-09-03) makes views "first-class
  resources". Top-level `filter`, `sorts` and `quick_filters` sit beside a
  `configuration` that "is a discriminated union keyed on type", holding
  `group_by`, property visibility and layout
  ([working with views](https://developers.notion.com/guides/data-apis/working-with-views.md)).
- Live updates: not in the pages read.

### Airtable
- "a view is a particular way to look at and organize the underlying data in
  a table": grid, form, calendar, gallery, kanban, timeline, list, gantt
  ([views](https://support.airtable.com/docs/getting-started-with-airtable-views)).
- Grouping: "a maximum of 3 levels of grouping (1 main group and 2
  subgroups)", only in some view types. Grouping by a multi-valued field makes
  a group per exact combination of values. Grouping also changes creation: a
  record added in a group takes the group's value
  ([grouping](https://support.airtable.com/docs/grouping-records-in-airtable)).
- In the Extensions SDK, field order is a property of the view, not the
  table: "fields are only ordered in the context of a specific view". Tables'
  `views`, `fields` and `name` "Can be watched"
  ([Table model](https://airtable.com/developers/extensions/api/models/Table)).
- Webhook payloads are cursor-based deltas: `payloads`, `cursor`,
  `mightHaveMore`, then `changedTablesById`, `createdTablesById`,
  `destroyedTableIds`
  ([webhooks payload](https://airtable.com/developers/web/api/model/webhooks-payload)).

### Datasette
- Facets are "a faceted browse interface to any database table", showing the
  most common values of chosen columns
  ([facets](https://docs.datasette.io/en/stable/facets.html)).
- **The URL is the view state:** `_facet=`, `column__exact=`, `_sort`,
  `_size`, `_search`, `_shape` are query parameters, and each facet value
  carries a `toggle_url`
  ([JSON API](https://docs.datasette.io/en/stable/json_api.html)). Metadata can
  pin facets that "will always be shown... regardless of the _facet arguments"
  (facets page).
- Item views by plugin: `render_cell` hooks run in turn and "the first one
  that does not return None" wins; `register_output_renderer` adds formats
  ([plugin hooks](https://docs.datasette.io/en/stable/plugin_hooks.html)).
  Templates resolve most-specific first, `table-mydatabase-mytable.html` then
  `table.html` ([templates](https://docs.datasette.io/en/stable/custom_templates.html)).
- Live updates: none; each request is a snapshot.

**Carries over.**
- A view is plain data stored apart from the items: filter, sort, group,
  visible fields, plus a layout-specific config as a union keyed on the layout
  type (Notion). That matches #954's "a presentation is plain data".
- View state as a serializable, shareable address (Datasette), which is what
  an agent sharing "a pointer to what to open" needs.
- Grouping writes back: adding into a group sets the group's field
  (Airtable). Drag between sidebar groups is the same rule.
- Most-specific-first resolution for item views (Datasette's `render_cell`
  chain and template names).
- Cursor-based change payloads (Airtable webhooks).

**Doesn't.** Each product caps grouping (Notion two levels, Airtable three)
and has no nested presentations; a card shows properties, not a view of
children.

---

## 4. Layout systems

### UIKit compositional layout and diffable data sources
- "A compositional layout is composed of one or more sections... Each section
  is composed of groups of individual items." You build "from items into a
  group, from groups into a section, and finally into a full layout"
  ([UICollectionViewCompositionalLayout](https://developer.apple.com/documentation/uikit/uicollectionviewcompositionallayout)).
- **A group is an item.** "Because a group is a subclass of
  NSCollectionLayoutItem, it behaves like an item. You can combine a group
  with other items and groups into more complex layouts." A group "determines
  the rules for how items are rendered in relation to each other, but in
  itself doesn’t render any content." Sizes are relative to the container,
  absolute, or estimated
  ([NSCollectionLayoutGroup](https://developer.apple.com/documentation/uikit/nscollectionlayoutgroup)).
- A section can scroll orthogonally to the main axis
  ([orthogonalScrollingBehavior](https://developer.apple.com/documentation/uikit/nscollectionlayoutsection/orthogonalscrollingbehavior)),
  which is the overview's rows mode: groups stacked, each sliding sideways.
- **Snapshots.** A snapshot is "A representation of the state of the data in
  a view at a specific point in time", made of sections and items in order,
  each with a unique `Hashable` identifier. Applying one diffs it against the
  last and animates the difference
  ([NSDiffableDataSourceSnapshot](https://developer.apple.com/documentation/uikit/nsdiffabledatasourcesnapshot-swift.struct),
  [UICollectionViewDiffableDataSource](https://developer.apple.com/documentation/uikit/uicollectionviewdiffabledatasource-9tqpa)).
- Section snapshots hold one section, can come "from different sources", and
  can "represent data with a hierarchical structure, such as an outline with
  expandable items"
  ([NSDiffableDataSourceSectionSnapshot](https://developer.apple.com/documentation/uikit/nsdiffabledatasourcesectionsnapshot-swift.struct)).
- **Identity versus content:** `reconfigureItems` updates an item "preserving
  the existing cells", where reload replaces the cell; reconfigure is
  preferred "unless you have an explicit need to replace the existing cell"
  ([reconfigureItems](https://developer.apple.com/documentation/uikit/nsdiffabledatasourcesnapshot-swift.struct/reconfigureitems(_:))).

### SwiftUI `Layout`, `AnyLayout`, `ForEach`
- A custom `Layout` implements `sizeThatFits` and `placeSubviews`. It "can’t
  interact directly with its subviews"; it sees proxies, can "measure
  subviews before you commit to placing them", and then assigns positions
  ([Layout](https://developer.apple.com/documentation/swiftui/layout)).
- Caching is optional because "SwiftUI automatically reuses both the results
  of calls into the layout and the values that the layout reads from its
  subviews"; a cache must hold only derived data, so SwiftUI can "recreate the
  cache without changing the layout result"
  ([makeCache](https://developer.apple.com/documentation/swiftui/layout/makecache(subviews:))).
- **`AnyLayout`** changes "the type of a layout container without destroying
  the state of the subviews"
  ([AnyLayout](https://developer.apple.com/documentation/swiftui/anylayout)).
  Switching layout keeps the children and animates them to new places.
- `ForEach` "computes views on demand from an underlying collection of
  identified data", by `Identifiable` or an explicit `id`. Lazy containers
  want each element to produce "a constant number of views"
  ([ForEach](https://developer.apple.com/documentation/swiftui/foreach)).

### Flutter slivers
- A `RenderSliver` is the "Base class for the render objects that implement
  scroll effects in viewports"; `CustomScrollView` "combines multiple slivers
  in one scrollable view"
  ([RenderSliver](https://api.flutter.dev/flutter/rendering/RenderSliver-class.html),
  [CustomScrollView](https://api.flutter.dev/flutter/widgets/CustomScrollView-class.html)).
- The protocol is constraints in, geometry out: `SliverConstraints`
  (`scrollOffset`, `remainingPaintExtent`) to `SliverGeometry`
  (`paintExtent`, `layoutExtent`). A list sliver "is judicious in which
  children it actually lays out", and "Many slivers lazily construct their box
  children to avoid creating more children than are visible". But "Every
  sliver is laid out each time, including those that have zero extent"
  (RenderSliver page).
- Slivers nest (`RenderSliverPadding`, `RenderSliverMainAxisGroup`).
  `findChildIndexCallback` finds "the new index of a child based on its key in
  case of reordering"
  ([SliverChildBuilderDelegate](https://api.flutter.dev/flutter/widgets/SliverChildBuilderDelegate-class.html)).

### d3-hierarchy
- `d3.hierarchy(data, children)` builds nodes with `data`, `depth`, `height`,
  `parent`, `children`, `value`; it accepts the output of `d3.group` or
  `rollup`, so grouping makes a hierarchy directly
  ([hierarchy](https://d3js.org/d3-hierarchy/hierarchy)). `stratify` builds one
  from `id`/`parentId` rows ([stratify](https://d3js.org/d3-hierarchy/stratify)).
- A layout is a function of the whole root: `treemap` "Lays out the specified
  root hierarchy" assigning `x0, y0, x1, y1`; pack and partition likewise.
  "You must call *node*.sum or count before invoking a hierarchical layout"
  ([treemap](https://d3js.org/d3-hierarchy/treemap)).
- **Stability as a layout property:** `treemapResquarify` "preserves the
  topology (node adjacencies) of the previous layout... good for animating
  changes to treemaps because it only changes node sizes and not their
  relative positions" (treemap page).
- Updates: none built in. Recompute the root; animate with a data join.

**Carries over.**
- A group is an item (compositional layout): the rule that makes recursion
  free. A project in the scatter plot is an item whose view is a layout of
  its agents.
- Snapshots of sections and items keyed by stable ids, diffed on apply, with
  reconfigure (same identity, new content) kept apart from reload (new
  identity or new kind of view). This maps onto Wheelhouse's snapshot plus
  deltas directly.
- Layout as a pure function that measures then places, with caches that are
  derived and disposable (SwiftUI). A layout switch that keeps children
  (`AnyLayout`) is the surface switch in #953.
- Viewport-aware layout with lazy children (slivers) for long sidebars and
  tables.
- Stability as a stated property of a layout (`treemapResquarify`), so live
  updates don't reshuffle the scene.

**Doesn't.** All four are in-process UI frameworks with callbacks into user
code. d3 and SwiftUI `Layout` are eager over all children. Slivers lay out
every sliver each pass. Compositional layout has a
`visibleItemsInvalidationHandler`, a closure called "before each layout cycle
to allow modification of the items"
([docs](https://developer.apple.com/documentation/uikit/nscollectionlayoutsection/visibleitemsinvalidationhandler));
mutation inside layout is the thing to keep out of a pure core.

---

## 5. Moldable tools: Glamorous Toolkit and naked objects

### Glamorous Toolkit
- A view is a method marked `<gtView>`, defined "in either the class of the
  object, or in one of the superclasses". Builders include `list`
  (`items:`, `itemText:`), `columnedList`, `tree` (`items:`, `children:`),
  `mondrian` (`painting:`), `textEditor`, `explicit`. Each has a `priority:`,
  and a view can hide itself with `aView empty`
  ([inspector views](https://book.gtoolkit.com/inspector-views-59974yxnj0txylwrjryp4uc1b),
  [phlow views by example](https://book.gtoolkit.com/inspector-phlow-views-by-example-bt6uv44lv306f9pgemv7eaot5)).
  Every object "can be shown multiple ways".
- **Live updates are declared on the view:** `updateWhen: Announcement in: [
  self announcer ]` re-renders the view when the object announces a change
  (e.g. [AutomaticCounter.class.st](https://github.com/feenkcom/lepiter/blob/main/src/Lepiter-Snippet-Shell/AutomaticCounter.class.st)).
- Composition: selecting an item in a view opens the next inspector pane on
  that object, with its own views, so drill-down is object-to-object
  **[memory]**. Views don't embed other objects' views inline, except through
  `explicit` stencils.

### Naked objects (Pawson) and Apache Causeway
- Causeway: "The core of an Apache Causeway™ application are the domain
  objects", and the UI is "inferred from the underlying domain objects", both
  "behaviour and structure"
  ([Causeway](https://causeway.apache.org/)). Viewers include Wicket, GraphQL
  and Restful Objects ([about](https://causeway.apache.org/docs/latest/about.html)).
- Pawson's thesis argues that the user interface should be a direct, generic
  rendering of behaviourally complete domain objects, with no hand-written
  screens **[memory]**; Causeway later added layout files and annotations to
  curate it **[memory]**.

**Carries over.** Item views registered per item type, several per type,
ordered by priority, inheriting a default, and able to opt out (GT). A view
names what it subscribes to (`updateWhen:`), so its update set is known. A
generic fallback rendering for any item (naked objects' central idea) means a
new kind of item is never invisible.
**Doesn't.** GT's views are Smalltalk code run in-image on every refresh.
Fully inferred UIs need curation layered back on, which Causeway did.

---

## 6. HATEOAS and server-described UIs

- **Fielding:** REST includes "hypermedia as the engine of application state"
  ([dissertation ch. 5](https://ics.uci.edu/~fielding/pubs/dissertation/rest_arch_style.htm)).
  Hypertext is "the simultaneous presentation of information and controls",
  and "The client (user or agent) has to decide what transition to take, not
  what interface to use"
  ([REST APIs must be hypertext-driven](https://roy.gbiv.com/untangled/2008/rest-apis-must-be-hypertext-driven)).
- **HAL:** `_links` and `_embedded`; embedded resources "MAY be a full,
  partial, or inconsistent version" of the target, so a server can inline
  children to save a request. "Omitting forms from HAL was an intentional
  design decision" ([draft-kelly-json-hal](https://datatracker.ietf.org/doc/html/draft-kelly-json-hal)).
- **Siren:** an entity has `class`, `properties`, `entities` (sub-entities,
  embedded or linked), `links`, `actions` with typed fields; "Sub-entities
  exist to communicate a relationship between entities, in context"
  ([Siren](https://github.com/kevinswiber/siren)).
- **Hyperview:** server-sent XML screens (`<view>`, `<list>`,
  `<section-list>`, `<item>`). Behaviors with triggers (`load`, `visible`,
  `refresh`, `on-event`) fetch XML and apply `replace`, `replace-inner`,
  `append`, `prepend` to a `target` that is "the id of an element on the
  current screen"; a missing id makes "the action... a no-op"
  ([behavior attributes](https://hyperview.org/docs/reference_behavior_attributes),
  [introduction](https://hyperview.org/docs/guide_introduction)).
- **Adaptive Cards templating** "enables the separation of data from the
  layout": `${...}` bindings, `"$data"` to repeat over arrays,
  `template.expand({ $root })`
  ([templating](https://learn.microsoft.com/en-us/adaptive-cards/templating/)).
  Elements can declare a `fallback` for hosts that don't support them
  **[memory]**.
- **Airbnb Ghost Platform** (post returned 403): screens of typed sections
  sent from the server, rendered by native section components on each
  platform **[memory]**.

**Carries over.**
- The binnacle line already taken in #505: the server describes data,
  presentation hints and actions as links; Wheelhouse has no per-table code.
- Embedded children with links for the rest (HAL), so a server can send a
  project with its agents inline, and a nested presentation can follow a link
  when it expands.
- Targeted updates by stable id (Hyperview), the hypermedia form of a delta.
- Data separate from template (Adaptive Cards), and a declared fallback for
  unknown element kinds.
**Doesn't.** Server-sent layout trees (Hyperview, Ghost) put layout on the
server. Wheelhouse's scene layout needs the viewport, the camera and
animation, which only the client has. HAL and Siren say nothing about push
updates; they assume re-fetch.

---

## 7. Zoomable and semantic-zoom UIs

### Pad and Pad++
- Pad++ "adds scale as a first class parameter to all items". An item can
  show "a different representation" at different sizes; visibility can be
  bounded by on-screen size (`-minsize 20 -maxsize 100`)
  ([Pad++, JVLC 1996](https://www.cs.umd.edu/hcil/pad++/papers/jvlc-96-pad/index.html),
  sections [description](https://www.cs.umd.edu/hcil/pad++/papers/jvlc-96-pad/zoom-4.html)
  and [implementation](https://www.cs.umd.edu/hcil/pad++/papers/jvlc-96-pad/zoom-9.html)).
- "Portals are special items that provide views onto other areas of the Pad++
  surface, or even other surfaces", and lenses "alter appearance and behavior
  of components seen through them" (same).
- Cost is bounded by on-screen size, not data size:
  - "Spatial Indexing: Objects are stored internally in a hierarchy based on
    bounding boxes", so render cost is "roughly proportional to the number of
    visible objects".
  - "Level-Of-Detail: Render items differently depending on how large they
    appear on the screen."
  - "Ephemeral Objects" are dropped when not rendered for a while and
    reloaded when visible.
  - Refinement: draw coarse while moving, refine when idle.
  - Zoom callbacks fire when an item crosses a size threshold.
- The render path was native: "Render scene: Fast -- C++ or byte-compiled
  languages only" (implementation section).
- Successors: Jazz, then Piccolo2D, a scene graph of `PNode`, `PLayer`,
  `PCamera` where a camera views layers and render quality drops while
  animating ([Piccolo2D release notes](https://github.com/piccolo2d/piccolo2d.java/blob/master/ReleaseNotes.txt)).

### Eagle Mode
- "Panels are in the Eagle Mode API what widgets are in classic APIs"; "each
  tree node graphically contains its child nodes as its details"
  ([C++ API tutorial](https://eaglemode.sourceforge.net/CppApiTutorial.html),
  [philosophy](https://eaglemode.sourceforge.net/philosophy.html)).
  Children are clipped by the parent and laid out in units of the parent's
  width.
- From `emPanel.h` (read from the
  [ackalker/eaglemode](https://github.com/ackalker/eaglemode/blob/master/include/emCore/emPanel.h)
  mirror of the SourceForge release):
  - `GetViewCondition(VCT_AREA | VCT_WIDTH | ...)` "can be used to decide
    whether the panel should show a detail or not (through painting or
    through existence of a child panel)... compared against a threshold".
  - `AutoExpand()` is "called when the view condition reaches a threshold
    value. As soon as the view condition falls below again, the child panels
    are deleted through calling AutoShrink()". `SetAutoExpansionThreshold`
    sets the value and type.
  - `IsViewed()`: "the viewed panels are making up a tree", topped by one
    "supreme viewed panel".
  - `GetUpdatePriority()` (0.0 to 1.0) and `GetMemoryLimit()`, the bytes a
    panel and its descendants may use.
  - `Notice(flags)` delivers coalesced change flags such as
    `NF_CHILD_LIST_CHANGED`, `NF_LAYOUT_CHANGED`, `NF_VIEWING_CHANGED`, and
    `LayoutChildren()` runs after the child list or layout changes.
- The philosophy page names the real cost: "quickly loading and preparing the
  objects, and of the memory for holding them".

### Microsoft SemanticZoom
- It "lets the user switch between two different views of the same content":
  items zoomed in, group headers zoomed out, as two controls over one
  `CollectionViewSource`
  ([SemanticZoom](https://learn.microsoft.com/en-us/windows/apps/design/controls/semantic-zoom)).
- Guidance worth keeping: keep "the item layout and panning direction" the
  same across levels, and "Avoid using semantic zoom to change the scope of
  the content" (same page).

### Fisheye views (Furnas, CHI 1986)
- Not reached. The idea **[memory]**: a degree-of-interest function, a priori
  importance minus distance from focus, decides what to show. It is the
  general form of a size threshold.

### The cpp-3d-styles browsing UI
- The fetched page shows "Filter styles", "Group by", "Shuffle", "Browse as
  index", "Change surface", "Zoom or fit canvas" and "Back to canvas"
  ([site](https://cpp-3d-styles.petergostev.chatgpt.site)). The bundle was not
  inspected. #953 records its surfaces (globe, bubbles, drift wall, index),
  and its separation of group-by from sort.
- What it shows for this question: one item set, several surfaces, group and
  sort as separate inputs, and the index as one more presentation.

**Carries over.** This family is the closest to Wheelhouse: a native renderer,
one camera over one scene, items nested in items.
- Detail gated by on-screen size: Pad++'s min/max size and Eagle Mode's view
  condition thresholds.
- Child presentations created on expansion and destroyed on shrink, under a
  memory limit and an update priority (Eagle Mode).
- A bounding-box hierarchy so that drawing and updates cost what is visible
  (Pad++).
- Coarse rendering while the camera moves.
- Portals as nested cameras: a small globe inside a scatter point is a portal
  onto that project's sub-scene.
**Doesn't.** Pad++'s Tcl callbacks and Eagle Mode's virtual-method panels
mix the model with drawing. Eagle Mode's `AutoExpand` decides structure from
inside the panel tree. Wheelhouse should decide expansion in the core, from
the camera, and send the result as deltas. SemanticZoom's two fixed levels
are too few.

---

## What carries over to a native, incremental system

Putting the pieces in Wheelhouse's terms (Rust core, C renderer, snapshots
plus deltas):

1. **Structure** (core): items with stable ids, from the store's snapshot and
   deltas. Filter, group and sort are operators that take add, remove and
   modify sets and keep their own state, as Vega's `Aggregate` keeps cells.
   Each emits a delta of groups and orderings, not a new list. Index the
   current set by id, so applying a change does not scan everything, which
   Vega's `changeset.pulse` does.
2. **Presentation** (core): a pure layout from the structure plus a viewport
   or camera to node positions, written to measure then place, with caches
   that can be rebuilt (SwiftUI). A presentation is data: a layout kind, its
   config (a union keyed by kind, as in Notion) and the structure's settings.
   Stability under updates is part of each layout's contract
   (`treemapResquarify`).
3. **Item view**: chosen per item type and size, most specific first, with a
   generic fallback (GT, Datasette, naked objects). An item view may be a
   presentation of the item's children: the group-is-an-item rule. Each
   nested presentation is created only when its item's on-screen size passes
   a threshold, and destroyed below it (Eagle Mode), within a budget.
4. **Scales and encodings** are resolved across nesting, shared or
   independent per channel (Vega-Lite `resolve`). Status color is shared
   across all the small globes; each globe's positions are independent.
5. **Deltas to the renderer** are keyed by scene node id, split into
   reconfigure (same node, new content) and replace (new node or new kind of
   view), as `reconfigureItems` is kept apart from reload. A surface switch
   keeps node ids and animates positions (`AnyLayout`).
6. **Server-described presentations** (binnacle) arrive as data plus links,
   with children embedded or linked (HAL) and updates targeted by id
   (Hyperview). The server never sends scene geometry.

---

## Borrow / avoid

**Borrow**
- Three stages, kept apart: structure (filter, group, sort), presentation
  (layout), item view. Vega-Lite, Polaris and the overview's own logical
  layout, then scene layout, all do this.
- A group is an item (compositional layout), so any item view can be a
  presentation of the item's children, at any depth.
- Stable ids on every item and group, with changes as add, remove and
  modify, and field-level dirty flags (Vega pulses, diffable snapshots).
- Incremental operators that keep state: group counts and aggregates updated
  by add and remove (Vega `Aggregate`).
- Reconfigure versus replace as two kinds of delta (`reconfigureItems`).
- Layout switch that keeps identities and animates (`AnyLayout`), plus a
  stated stability contract per layout (`treemapResquarify`).
- Expand children on on-screen size and shrink them back, under a memory
  limit and update priority (Eagle Mode `AutoExpand`/`AutoShrink`; Pad++
  min/max size, ephemeral objects, spatial index).
- Presentation as plain, serializable data: per-view filter, sort, group,
  visible fields and a layout config keyed by kind (Notion, Airtable); the
  whole state as a shareable address (Datasette).
- Shared or independent scales across nested views (Vega-Lite `resolve`).
- Item views per type with priority, opt-out and a generic fallback (GT,
  Datasette's `render_cell` chain, naked objects); each declares what it
  updates on (GT `updateWhen:`).
- Viewport-lazy children for long lists (slivers' constraints in, geometry
  out).
- Hypermedia for binnacle: data plus links, children embedded or linked
  (HAL), updates targeted by id (Hyperview).
- Group write-back: dropping into a group sets its field (Airtable).

**Avoid**
- Fixed nesting tables (Vega-Lite's layer, facet and concat rules) and fixed
  depth caps (Airtable's three levels, Notion's two, Tableau's one).
- Nested views as static images (Tableau Viz in Tooltip). Nested
  presentations should be live but budgeted.
- Re-render on every change (Observable Plot, d3), and O(n) work per change
  at the source (Vega's `changeset.pulse` lookup).
- Layout trees sent by the server (Hyperview, Ghost Platform). The server
  describes structure and meaning; the client owns geometry, camera and
  motion.
- Callbacks into item code during layout (`visibleItemsInvalidationHandler`,
  Pad++ render callbacks, Eagle Mode virtual panels). Keep layout and
  expansion pure in the core.
- Two fixed zoom levels (SemanticZoom). Use continuous, threshold-based level
  of detail, but keep its rules: same item layout and pan direction across
  levels, and don't change scope by zooming.
- A UI fully inferred from the model with no curation (early naked objects).
  Give each type a declared default view, then let presentations override it.
