//- Images of windows and placed nodes (GET /v1/observed/image, #882;
// docs/protocol/automation-endpoint.md, "Images"; capture.rs).
//
// An image is a render of its own: at a frame's start Rust names the window
// or workspace to walk (wheelhouse_ingress_capture_wanted); a workspace is
// asked for as a preview, so the frame builds it through its wrapper
// surface. Once the window's draw walk is done, the walk's annotated boxes
// go to Rust, which finds the node and answers its crop and the image's
// size (wheelhouse_ingress_capture_locate); the walk then draws the window,
// or the workspace's wrapper, again into a texture of that size, framing
// that crop: the capture walk. The window's own frame is untouched. At the
// frame's end that is read back, with what the walk blanked, and the
// texture released.
//
// The capture walk asks one predicate of every box, uishell_sensitive,
// with what the image may read (uishell_access): a box it says is
// sensitive is drawn as its placeholder, and what it holds is never drawn.
// A preview (an overview tile, a hover card's, a View dragged) is drawn by
// walking its source's boxes in its place, under the same predicate, never
// by sampling its texture; one whose source can't be walked, or that a
// sensitive box holds, or the cover flow's cards, is a placeholder whole.

typedef struct UIShell_Capture UIShell_Capture;
struct UIShell_Capture
{
  // This frame walks `window`, or its workspace `workspace`, for an image
  // (WHEELHOUSE_CAPTURE_WINDOW or _WORKSPACE), able to read `access`.
  U32 wanted;
  CFG_ID window;
  CFG_ID workspace;
  UIShell_Access access;
  // What it rendered: a bucket that draws the image, at `size`, from
  // `texture`; the walk's layout scale.
  DR_Bucket *bucket;
  R_Handle texture;
  Vec2S32 size;
  F32 layout;
  // Holds the readback until Rust has copied it.
  Arena *arena;
  // What the walk blanked: placed nodes' records, and the rects of boxes
  // no node places, in the walk's points. Past the last record, a placed
  // node goes as a rect. Records are shallow copies of the annotations'
  // own (annotation->user): their strings and props are on the UI build
  // arena (uishell_placement_node, _copy), which outlasts the frame's end,
  // where uishell_capture_take hands them to Rust to copy.
  WheelhouseIngressPlacementNode blanked[256];
  U64 blanked_count;
  // The walked window's UI and its build then: a build before the take
  // would reuse the arena the records point into.
  UI_State *ui;
  U64 build_index;
  WheelhouseIngressCaptureRect covers[256];
  U64 cover_count;
  // Past the last rect: Rust lists the node asked for, as holding them.
  B32 overflowed;
  // Previews being walked in place: each maps its source's coordinates
  // into the walk's, `p*scale + offset`.
  Vec2F32 nest_scale[UISHELL_CAPTURE_NEST];
  Vec2F32 nest_offset[UISHELL_CAPTURE_NEST];
  U64 depth;
};

global UIShell_Capture uishell_capture = {0};

// A render no one read back (its request ended without a take: its client
// gone, its deadline past, or another went first): released.
internal void
uishell_capture_release(void)
{
  if(!r_handle_match(uishell_capture.texture, r_handle_zero())) { r_tex2d_release(uishell_capture.texture); }
  uishell_capture.texture = r_handle_zero();
  uishell_capture.bucket = 0;
}

// At a frame's start: whether an image wants a window or workspace walked;
// a workspace asked for as a preview, so this frame builds it. One no
// window has can't be walked: Rust answers for it at the frame's end.
internal void
uishell_capture_frame_begin(void)
{
  uishell_capture_release();
  uishell_capture.wanted = 0;
  uishell_capture.blanked_count = 0;
  uishell_capture.cover_count = 0;
  uishell_capture.overflowed = 0;
  uishell_capture.depth = 0;
  UIShell_WorkspaceId id = {0};
  U32 kind = uishell_ingress != 0 ? wheelhouse_ingress_capture_wanted(uishell_ingress, &id.v) : 0;
  if(kind == 0) { return; }
  uishell_capture.access = uishell_access();
  if(kind == WHEELHOUSE_CAPTURE_WINDOW)
  {
    RD_WindowState *ws = rd_window_state_from_cfg__existing(uishell_window_from_id(id));
    if(ws != &rd_nil_window_state)
    {
      uishell_capture.wanted = kind;
      uishell_capture.window = ws->cfg_id;
    }
  }
  Temp scratch = scratch_begin(0, 0);
  for(RD_WindowState *ws = rd_state->first_window_state; kind == WHEELHOUSE_CAPTURE_WORKSPACE && ws != &rd_nil_window_state && !uishell_capture.wanted; ws = ws->order_next)
  {
    UIShell_ControlledSplit split = uishell_root_controlled_split_from_window(scratch.arena, cfg_node_from_id(ws->cfg_id));
    for(UIShell_MaterializedWorkspace *w = split.inventory.first; w != 0; w = w->next)
    {
      if(!MemoryMatch(w->workspace_id.v, id.v, sizeof(id.v)) || w->mount.owner_cfg == &cfg_nil_node) { continue; }
      uishell_capture.wanted = kind;
      uishell_capture.window = ws->cfg_id;
      uishell_capture.workspace = w->id;
      rd_workspace_preview_demand_push(ws, w->id, 1.f);
      break;
    }
  }
  scratch_end(scratch);
  if(!uishell_capture.wanted)
  {
    WheelhouseIngressCaptureCrop crop = {0};
    wheelhouse_ingress_capture_locate(uishell_ingress, 0, 0, 1.f, &crop);
  }
}

// Whether this frame builds `workspace` whole in `ws` for an image, as for
// a preview the scheduler admitted: the workspace walked, or, walking a
// window, every one its previews draw; other windows build as they would.
internal B32
uishell_capture_renders(RD_WindowState *ws, U64 workspace)
{
  if(ws->cfg_id != uishell_capture.window) { return 0; }
  if(uishell_capture.wanted == WHEELHOUSE_CAPTURE_WINDOW) { return 1; }
  return uishell_capture.wanted == WHEELHOUSE_CAPTURE_WORKSPACE && uishell_capture.workspace == workspace;
}

// `rect` in the walk's coordinates, from those of the preview's source
// being walked.
internal Rng2F32
uishell_capture_map(Rng2F32 rect)
{
  if(uishell_capture.depth == 0) { return rect; }
  Vec2F32 scale = uishell_capture.nest_scale[uishell_capture.depth-1];
  Vec2F32 offset = uishell_capture.nest_offset[uishell_capture.depth-1];
  return r2f32p(rect.x0*scale.x + offset.x, rect.y0*scale.y + offset.y, rect.x1*scale.x + offset.x, rect.y1*scale.y + offset.y);
}

// The box a preview's texture holds, built this frame, for the walk to
// draw in its place; nil when it can't be: not built, the preview inside
// it, or previews too deep.
internal UI_Box *
uishell_capture_source(UI_Box *box, U64 depth)
{
  RD_WorkspacePreviewDraw *draw = (RD_WorkspacePreviewDraw *)box->custom_draw_user_data;
  if(box->custom_draw != rd_workspace_preview_box_draw || draw == 0 || depth >= UISHELL_CAPTURE_NEST ||
     ui_key_match(draw->source, ui_key_zero())) { return &ui_nil_box; }
  UI_Box *source = ui_box_from_key(draw->source);
  // The draw follows ui_end_build, which has counted on to the next build.
  if(ui_box_is_nil(source) || source->last_touched_build_index + 1 != ui_state->build_index) { return &ui_nil_box; }
  for(UI_Box *b = box; !ui_box_is_nil(b); b = b->parent) { if(b == source) { return &ui_nil_box; } }
  return source;
}

// Whether the walk draws `box`'s placeholder in place of it and all under
// it: the predicate says it is sensitive, or it is a preview the walk
// can't draw through, or one of what a sensitive box holds (a dragged
// terminal's floater): walking the source alone would never meet the
// sensitive box above it.
internal B32
uishell_capture_blanks(UI_Box *box, U64 depth)
{
  if(uishell_sensitive(box->flags, uishell_capture.access)) { return 1; }
  if(box->custom_draw == rd_workspace_coverflow_box_draw) { return 1; }
  if(box->custom_draw != rd_workspace_preview_box_draw) { return 0; }
  UI_Box *source = uishell_capture_source(box, depth);
  if(ui_box_is_nil(source)) { return 1; }
  // The chain to the root is a UI tree's depth, once per preview box.
  for(UI_Box *b = source->parent; !ui_box_is_nil(b); b = b->parent)
  {
    if(uishell_sensitive(b->flags, uishell_capture.access)) { return 1; }
  }
  return 0;
}

// Whether the walk leaves out `box` and all under it: a workspace built
// only for its previews, never drawn where it was built.
internal B32
uishell_capture_skips(RD_WindowState *ws, UI_Box *box, UI_Box *walk_root)
{
  RD_WorkspaceSurfaceEntry *entry = rd_workspace_surface_entry_from_box_key(ws, box->key.u64[0]);
  return box != walk_root && entry != 0 && !entry->composite;
}

// Walking a preview: its source to draw in its place, its transform and
// clip pushed (uishell_capture_nest_end pops them); nil when it has none.
internal UI_Box *
uishell_capture_nest_begin(RD_WindowState *ws, UI_Box *box, U64 depth)
{
  UI_Box *source = uishell_capture_source(box, depth);
  if(ui_box_is_nil(source)) { return source; }
  RD_WorkspacePreviewDraw *draw = (RD_WorkspacePreviewDraw *)box->custom_draw_user_data;
  // As the texture was rendered: the source's rect, padded, a wrapper's
  // cropped to its workspace's content.
  Rng2F32 from = pad_2f32(source->rect, 2.f);
  if(draw->source_is_workspace)
  {
    Vec2F32 dim = dim_2f32(from);
    Rng2F32 uv = ws->workspace_content_uv;
    from = r2f32p(from.x0 + uv.x0*dim.x, from.y0 + uv.y0*dim.y, from.x0 + uv.x1*dim.x, from.y0 + uv.y1*dim.y);
  }
  Vec2F32 from_dim = dim_2f32(from);
  Rng2F32 dst = pad_2f32(box->rect, -1.f);
  if(draw->keep_aspect && from_dim.x > 0 && from_dim.y > 0)
  {
    Vec2F32 available = dim_2f32(dst);
    F32 aspect = from_dim.x/from_dim.y;
    Vec2F32 size = v2f32(Min(available.x, available.y*aspect), Min(available.y, available.x/aspect));
    dst.p0 = add_2f32(dst.p0, scale_2f32(sub_2f32(available, size), 0.5f));
    dst.p1 = add_2f32(dst.p0, size);
  }
  Vec2F32 dst_dim = dim_2f32(dst);
  // uishell_capture_source refused anything deeper; nest_* is indexed by it.
  Assert(depth < UISHELL_CAPTURE_NEST && depth == uishell_capture.depth);
  if(from_dim.x <= 0 || from_dim.y <= 0 || dst_dim.x <= 0 || dst_dim.y <= 0) { return &ui_nil_box; }
  Vec2F32 scale = v2f32(dst_dim.x/from_dim.x, dst_dim.y/from_dim.y);
  Vec2F32 offset = v2f32(dst.x0 - from.x0*scale.x, dst.y0 - from.y0*scale.y);
  // Every return is above: from here on the pushes are paired with
  // uishell_capture_nest_end's pops, so they stay last.
  Rng2F32 clip = uishell_capture_map(dst);
  Rng2F32 top_clip = dr_top_clip();
  // An empty top clip is the bucket's "none", as in the draw walk.
  if(top_clip.x1 != 0 || top_clip.y1 != 0) { clip = intersect_2f32(clip, top_clip); }
  dr_push_clip(clip);
  dr_push_xform2d(mul_3x3f32(dr_top_xform2d(), mul_3x3f32(make_translate_3x3f32(offset), make_scale_3x3f32(scale))));
  Vec2F32 outer_scale = depth ? uishell_capture.nest_scale[depth-1] : v2f32(1, 1);
  Vec2F32 outer_offset = depth ? uishell_capture.nest_offset[depth-1] : v2f32(0, 0);
  uishell_capture.nest_scale[depth] = v2f32(outer_scale.x*scale.x, outer_scale.y*scale.y);
  uishell_capture.nest_offset[depth] = v2f32(outer_scale.x*offset.x + outer_offset.x, outer_scale.y*offset.y + outer_offset.y);
  uishell_capture.depth = depth + 1;
  return source;
}

internal void
uishell_capture_nest_end(void)
{
  dr_pop_xform2d();
  dr_pop_clip();
  uishell_capture.depth -= 1;
}

// What an image shows of a box the walk blanks: its placeholder, the
// colour and label its annotation gave; one without, the theme's
// background. Noted for the image's `redacted`: a placed node by its
// record, any other box by its rect.
internal void
uishell_capture_placeholder(UI_Box *box)
{
  // A preview of what a sensitive box holds stands for that box: its
  // placeholder, and its ID.
  UI_Box *holder = box;
  if(box->custom_draw == rd_workspace_preview_box_draw && box->annotation == 0)
  {
    UI_Box *source = uishell_capture_source(box, uishell_capture.depth);
    for(UI_Box *b = source; !ui_box_is_nil(b); b = b->parent)
    {
      if(b->annotation != 0 && b->annotation->flags & UI_AnnotationFlag_Sensitive) { holder = b; break; }
    }
  }
  B32 placed = (holder->annotation != 0 && holder->annotation->flags & UI_AnnotationFlag_Sensitive && holder->annotation->user != 0);
  WheelhouseIngressPlacementNode *node = placed ? (WheelhouseIngressPlacementNode *)holder->annotation->user : 0;
  if(node != 0 && uishell_capture.blanked_count < ArrayCount(uishell_capture.blanked))
  {
    WheelhouseIngressPlacementNode *record = &uishell_capture.blanked[uishell_capture.blanked_count++];
    *record = *node;
    record->parent = WHEELHOUSE_PLACEMENT_ROOT;
  }
  else if(uishell_capture.cover_count < ArrayCount(uishell_capture.covers))
  {
    Rng2F32 rect = uishell_capture_map(box->rect);
    F32 layout = uishell_capture.layout;
    uishell_capture.covers[uishell_capture.cover_count++] = (WheelhouseIngressCaptureRect){rect.x0/layout, rect.y0/layout, rect.x1/layout, rect.y1/layout};
  }
  else
  {
    uishell_capture.overflowed = 1;
  }
  const WheelhouseIngressPlacementProps *props = node != 0 ? node->props : 0;
  Vec4F32 color = props != 0 ? rgba_from_u32(props->placeholder_color) : ui_color_from_name(str8_lit("background"));
  color.w = 1.f;
  dr_rect(box->rect, color, 0, 0, 0);
  String8 label = props != 0 ? str8((U8 *)props->placeholder.data, props->placeholder.len) : str8_zero();
  if(node == 0 && (box->custom_draw == rd_workspace_preview_box_draw || box->custom_draw == rd_workspace_coverflow_box_draw))
  { label = str8_lit("workspace preview"); }
  if(label.size == 0) { return; }
  FNT_Tag font = rd_font_from_slot(RD_FontSlot_Main);
  F32 size = rd_font_size();
  Vec2F32 dim = fnt_dim_from_tag_size_string(font, size, 0, 0, label);
  FNT_Metrics metrics = fnt_metrics_from_tag_size(font, size);
  Vec2F32 center = center_2f32(box->rect);
  Vec2F32 at = v2f32(floor_f32(center.x - dim.x/2), floor_f32(center.y + metrics.ascent/2 - metrics.descent/2));
  F32 luminance = 0.2126f*color.x + 0.7152f*color.y + 0.0722f*color.z;
  Vec4F32 ink = luminance > 0.5f ? v4f32(0.125f, 0.125f, 0.125f, 1) : v4f32(0.88f, 0.88f, 0.88f, 1);
  // Clips are in the target's pixels: mapped as a nested box draws, and
  // within the clip it is drawn in.
  Rng2F32 clip = uishell_capture_map(box->rect);
  Rng2F32 top_clip = dr_top_clip();
  if(top_clip.x1 != 0 || top_clip.y1 != 0) { clip = intersect_2f32(clip, top_clip); }
  DR_ClipScope(clip)
  {
    dr_text(font, size, 0, 0, rd_raster_flags_from_slot(RD_FontSlot_Main), at, ink, label);
  }
}

// After `ws`'s draw walk: if this frame walks it or a workspace of its for
// an image, the box to walk again, the window's root or the workspace's
// wrapper, drawing into the capture's texture (uishell_capture_end closes
// it); else nil. `background` is the window's.
internal UI_Box *
uishell_capture_begin(RD_WindowState *ws, Vec4F32 background)
{
  if(!uishell_capture.wanted || uishell_capture.window != ws->cfg_id || uishell_capture.bucket != 0 || !uishell_placement_annotating)
  { return &ui_nil_box; }
  B32 window = (uishell_capture.wanted == WHEELHOUSE_CAPTURE_WINDOW);
  UI_Box *root = &ui_nil_box;
  if(window)
  {
    // A flight's frames place the window as it was before it: walked once
    // it lands. Rust lets the requests behind it go first meanwhile.
    if(ws->sidebar != 0 && ws->sidebar->overview_flying)
    {
      return &ui_nil_box;
    }
    root = ui_root_from_state(ws->ui);
  }
  else
  {
    UI_Key key = rd_workspace_surface_key(uishell_capture.workspace);
    root = ui_box_from_key(key);
    if(rd_workspace_surface_entry_from_box_key(ws, key.u64[0]) == 0) { root = &ui_nil_box; }
  }
  if(ui_box_is_nil(root)) { return root; }
  // One try a frame: Rust answers, or asks again next frame.
  uishell_capture.wanted = 0;
  Temp scratch = scratch_begin(0, 0);
  F32 layout = wm_layout_scale_from_window(ws->os);
  layout = layout > 0 ? layout : 1.f;
  UI_AnnotatedNodeArray walked = window ? ui_annotated_nodes_from_root(scratch.arena, root) : ui_annotated_nodes_from_subtree(scratch.arena, root);
  WheelhouseIngressPlacementNode *nodes = uishell_placement_records(scratch.arena, walked, layout);
  WheelhouseIngressCaptureCrop crop = {0};
  F32 backing = wm_backing_scale_from_window(ws->os);
  backing = backing > 0 ? backing : 1.f;
  B32 located = wheelhouse_ingress_capture_locate(uishell_ingress, nodes, walked.count, layout*backing, &crop);
  scratch_end(scratch);
  if(!located || crop.width == 0 || crop.height == 0) { return &ui_nil_box; }
  Rng2F32 rect = r2f32p(crop.x0*layout, crop.y0*layout, crop.x1*layout, crop.y1*layout);
  uishell_capture.size = v2s32((S32)crop.width, (S32)crop.height);
  uishell_capture.layout = layout;
  uishell_capture.ui = ws->ui;
  uishell_capture.build_index = ws->ui->build_index;
  uishell_capture.texture = r_tex2d_alloc_render_target(uishell_capture.size);
  uishell_capture.bucket = dr_bucket_make();
  dr_push_bucket(uishell_capture.bucket);
  dr_surface_begin(uishell_capture.texture, rect);
  dr_rect(rect, background, 0, 0, 0);
  return root;
}

// The capture's walk is done: the texture, drawn to the image's size, is
// what is read back.
internal void
uishell_capture_end(void)
{
  dr_surface_end();
  dr_surface_img(uishell_capture.texture, r2f32p(0, 0, (F32)uishell_capture.size.x, (F32)uishell_capture.size.y), v4f32(1, 1, 1, 1), 0, 0, 0);
  dr_pop_bucket();
}

// A window's UI released: window states are collected at the end of the
// frame, after its walk and before the take, so a capture of one closing
// mustn't read its records through it.
internal void
uishell_capture_forget(UI_State *ui)
{
  if(uishell_capture.ui == ui) { uishell_capture.ui = 0; }
}

// The ingress's capture, at a frame's end: what this frame rendered for an
// image, and what its walk blanked. The first parameter is the host
// callbacks' context, which this one doesn't need.
internal U32
uishell_capture_take(void *unused, WheelhouseIngressReadback *out)
{
  if(uishell_capture.bucket == 0) { return WHEELHOUSE_CAPTURE_NOT_NOW; }
  if(uishell_capture.arena == 0) { uishell_capture.arena = arena_alloc(); }
  arena_clear(uishell_capture.arena);
  R_Readback image = r_pass_list_readback(uishell_capture.arena, uishell_capture.size, &uishell_capture.bucket->passes);
  r_tex2d_release(uishell_capture.texture);
  uishell_capture.texture = r_handle_zero();
  uishell_capture.bucket = 0;
  // A build since the walk reuses the arena the records point into: drawn
  // again next frame rather than read through it, even in a release build.
  if(image.data.size == 0 || uishell_capture.ui == 0 || uishell_capture.ui->build_index != uishell_capture.build_index) { return WHEELHOUSE_CAPTURE_NOT_NOW; }
  out->width = (U32)image.size.x;
  out->height = (U32)image.size.y;
  out->format = image.format == R_Tex2DFormat_RGBA8 ? WHEELHOUSE_READBACK_RGBA8 : WHEELHOUSE_READBACK_BGRA8;
  out->data = image.data.str;
  out->len = image.data.size;
  out->blanked = uishell_capture.blanked;
  out->blanked_count = uishell_capture.blanked_count;
  out->covers = uishell_capture.covers;
  out->cover_count = uishell_capture.cover_count;
  out->overflowed = uishell_capture.overflowed;
  return WHEELHOUSE_CAPTURED;
}
