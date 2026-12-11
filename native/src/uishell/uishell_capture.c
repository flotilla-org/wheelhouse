//- Images of windows and placed nodes (GET /v1/observed/image, #882;
// docs/protocol/automation-endpoint.md, "Images"; capture.rs). Rust picks
// the path by where the node lives.
//
// The window path reads back the window's passes, as its frame drew them,
// at the frame's end (uishell_capture_take): never in a camera flight.
//
// The workspace path renders a workspace again, offscreen. At a frame's
// start Rust names the workspace (wheelhouse_ingress_capture_wanted), and it
// is asked for as a preview, so the frame builds it through its wrapper
// surface. Once the window's draw walk is done, the wrapper's annotated
// boxes go to Rust, which finds the node and answers its crop and the
// image's size (wheelhouse_ingress_capture_locate); the walk then draws the
// wrapper's subtree again into a texture of that size, framing that crop,
// with a placeholder where each sensitive box is: what it holds is never
// drawn. The window's own frame is untouched. At the frame's end that is
// read back, and the texture released.

typedef struct UIShell_Capture UIShell_Capture;
struct UIShell_Capture
{
  // This frame renders the workspace `workspace` of `window` for an image.
  B32 wanted;
  CFG_ID window;
  CFG_ID workspace;
  // What it rendered: a bucket that draws the image, at `size`, from
  // `texture`, with `scale` pixels per point.
  DR_Bucket *bucket;
  R_Handle texture;
  Vec2S32 size;
  F32 scale;
  // Holds the readback until Rust has copied it.
  Arena *arena;
  // This frame's covers: rects windows drew that no annotated box places
  // (uishell_capture_cover). Past the last, a window is blanked whole.
  CFG_ID cover_window[128];
  Rng2F32 cover_rect[128];
  U64 cover_count;
  CFG_ID cover_overflow;
};

global UIShell_Capture uishell_capture = {0};

// At a frame's start: whether an image wants a workspace rendered, and
// that workspace asked for as a preview, so this frame builds it. One not
// open in any window can't be built: Rust answers for it at once.
internal void
uishell_capture_frame_begin(void)
{
  // A render no one read back: its request went first.
  if(!r_handle_match(uishell_capture.texture, r_handle_zero())) { r_tex2d_release(uishell_capture.texture); }
  uishell_capture.texture = r_handle_zero();
  uishell_capture.wanted = 0;
  uishell_capture.bucket = 0;
  uishell_capture.cover_count = 0;
  uishell_capture.cover_overflow = 0;
  UIShell_WorkspaceId id = {0};
  if(uishell_ingress == 0 || !wheelhouse_ingress_capture_wanted(uishell_ingress, &id.v)) { return; }
  Temp scratch = scratch_begin(0, 0);
  for(RD_WindowState *ws = rd_state->first_window_state; ws != &rd_nil_window_state && !uishell_capture.wanted; ws = ws->order_next)
  {
    UIShell_ControlledSplit split = uishell_root_controlled_split_from_window(scratch.arena, cfg_node_from_id(ws->cfg_id));
    for(UIShell_MaterializedWorkspace *w = split.inventory.first; w != 0; w = w->next)
    {
      if(!MemoryMatch(w->workspace_id.v, id.v, sizeof(id.v)) || w->mount.owner_cfg == &cfg_nil_node) { continue; }
      uishell_capture.wanted = 1;
      uishell_capture.window = ws->cfg_id;
      uishell_capture.workspace = w->id;
      rd_workspace_preview_demand_push(ws, w->id, 1.f);
      break;
    }
  }
  if(!uishell_capture.wanted)
  {
    WheelhouseIngressCaptureCrop crop = {0};
    wheelhouse_ingress_capture_locate(uishell_ingress, 0, 0, 1.f, &crop);
  }
  scratch_end(scratch);
}

// Whether this frame renders `workspace` for an image: its views build
// what they draw, as for a preview the scheduler admitted.
internal B32
uishell_capture_renders(U64 workspace)
{
  return uishell_capture.wanted && uishell_capture.workspace == workspace;
}

// In `ws`'s draw walk: `rect` draws content no annotated box places, so an
// image of the window blanks it.
internal void
uishell_capture_cover(RD_WindowState *ws, Rng2F32 rect)
{
  if(uishell_capture.cover_count == ArrayCount(uishell_capture.cover_rect))
  {
    uishell_capture.cover_overflow = ws->cfg_id;
    return;
  }
  uishell_capture.cover_window[uishell_capture.cover_count] = ws->cfg_id;
  uishell_capture.cover_rect[uishell_capture.cover_count] = rect;
  uishell_capture.cover_count += 1;
}

// What an image shows of a sensitive box: its placeholder, the colour and
// label its annotation gave; one without, the theme's background.
internal void
uishell_capture_placeholder(UI_Box *box)
{
  B32 sensitive = (box->annotation != 0 && box->annotation->flags & UI_AnnotationFlag_Sensitive);
  WheelhouseIngressPlacementNode *node = sensitive ? (WheelhouseIngressPlacementNode *)box->annotation->user : 0;
  const WheelhouseIngressPlacementProps *props = node != 0 ? node->props : 0;
  Vec4F32 color = props != 0 ? rgba_from_u32(props->placeholder_color) : ui_color_from_name(str8_lit("background"));
  color.w = 1.f;
  dr_rect(box->rect, color, 0, 0, 0);
  if(props == 0 || props->placeholder.len == 0) { return; }
  String8 label = str8((U8 *)props->placeholder.data, props->placeholder.len);
  FNT_Tag font = rd_font_from_slot(RD_FontSlot_Main);
  F32 size = rd_font_size();
  Vec2F32 dim = fnt_dim_from_tag_size_string(font, size, 0, 0, label);
  FNT_Metrics metrics = fnt_metrics_from_tag_size(font, size);
  Vec2F32 center = center_2f32(box->rect);
  Vec2F32 at = v2f32(floor_f32(center.x - dim.x/2), floor_f32(center.y + metrics.ascent/2 - metrics.descent/2));
  F32 luminance = 0.2126f*color.x + 0.7152f*color.y + 0.0722f*color.z;
  Vec4F32 ink = luminance > 0.5f ? v4f32(0.125f, 0.125f, 0.125f, 1) : v4f32(0.88f, 0.88f, 0.88f, 1);
  DR_ClipScope(box->rect)
  {
    dr_text(font, size, 0, 0, rd_raster_flags_from_slot(RD_FontSlot_Main), at, ink, label);
  }
}

// After `ws`'s draw walk: if this frame renders a workspace of its for an
// image, the wrapper box to walk again, drawing into the capture's texture
// (uishell_capture_end closes it); else nil. `background` is the window's.
internal UI_Box *
uishell_capture_begin(RD_WindowState *ws, Vec4F32 background)
{
  if(!uishell_capture.wanted || uishell_capture.window != ws->cfg_id || uishell_capture.bucket != 0 || !uishell_placement_annotating)
  { return &ui_nil_box; }
  UI_Key key = ui_key_from_stringf(ui_key_zero(), "###workspace_surface_%I64u", uishell_capture.workspace);
  UI_Box *wrapper = ui_box_from_key(key);
  if(rd_workspace_surface_entry_from_box_key(ws, key.u64[0]) == 0 || ui_box_is_nil(wrapper)) { return &ui_nil_box; }
  // One try a frame: Rust answers, or asks again next frame.
  uishell_capture.wanted = 0;
  Temp scratch = scratch_begin(0, 0);
  F32 layout = wm_layout_scale_from_window(ws->os);
  layout = layout > 0 ? layout : 1.f;
  UI_AnnotatedNodeArray walked = ui_annotated_nodes_from_subtree(scratch.arena, wrapper);
  WheelhouseIngressPlacementNode *nodes = uishell_placement_records(scratch.arena, walked, layout);
  WheelhouseIngressCaptureCrop crop = {0};
  F32 backing = wm_backing_scale_from_window(ws->os);
  backing = backing > 0 ? backing : 1.f;
  B32 located = wheelhouse_ingress_capture_locate(uishell_ingress, nodes, walked.count, layout*backing, &crop);
  scratch_end(scratch);
  if(!located || crop.width == 0 || crop.height == 0) { return &ui_nil_box; }
  Rng2F32 rect = r2f32p(crop.x0*layout, crop.y0*layout, crop.x1*layout, crop.y1*layout);
  uishell_capture.size = v2s32((S32)crop.width, (S32)crop.height);
  uishell_capture.scale = (F32)crop.width/Max(1.f, crop.x1 - crop.x0);
  uishell_capture.texture = r_tex2d_alloc_render_target(uishell_capture.size);
  uishell_capture.bucket = dr_bucket_make();
  dr_push_bucket(uishell_capture.bucket);
  dr_surface_begin(uishell_capture.texture, rect);
  dr_rect(rect, background, 0, 0, 0);
  return wrapper;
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

internal void
uishell_capture_readback(R_Readback image, F32 scale, WheelhouseIngressReadback *out)
{
  out->width = (U32)image.size.x;
  out->height = (U32)image.size.y;
  out->format = image.format == R_Tex2DFormat_RGBA8 ? WHEELHOUSE_READBACK_RGBA8 : WHEELHOUSE_READBACK_BGRA8;
  out->data = image.data.str;
  out->len = image.data.size;
  out->scale = scale;
}

// The ingress's capture, at a frame's end: a window's passes as this frame
// drew them, or the workspace this frame rendered for an image.
internal U32
uishell_capture_take(void *unused, const WheelhouseIngressCaptureTarget *target, WheelhouseIngressReadback *out)
{
  if(uishell_capture.arena == 0) { uishell_capture.arena = arena_alloc(); }
  arena_clear(uishell_capture.arena);
  if(target->kind == WHEELHOUSE_CAPTURE_WORKSPACE)
  {
    if(uishell_capture.bucket == 0) { return WHEELHOUSE_CAPTURE_NOT_NOW; }
    R_Readback image = r_pass_list_readback(uishell_capture.arena, uishell_capture.size, &uishell_capture.bucket->passes);
    r_tex2d_release(uishell_capture.texture);
    uishell_capture.texture = r_handle_zero();
    uishell_capture.bucket = 0;
    if(image.data.size == 0) { return WHEELHOUSE_CAPTURE_NOT_NOW; }
    uishell_capture_readback(image, uishell_capture.scale, out);
    return WHEELHOUSE_CAPTURED;
  }
  UIShell_WorkspaceId id = {0};
  MemoryCopy(id.v, target->window, sizeof(id.v));
  RD_WindowState *ws = rd_window_state_from_cfg__existing(uishell_window_from_id(id));
  if(ws == &rd_nil_window_state) { return WHEELHOUSE_CAPTURE_GONE; }
  // A flight's frames place the window as it was before it; wait it out.
  B32 flying = ws->sidebar != 0 && ws->sidebar->overview_flying;
  if(flying || !ws->render_ready || ws->draw_bucket == 0)
  {
    rd_request_frame();
    return WHEELHOUSE_CAPTURE_NOT_NOW;
  }
  // At the window's pixels, as it presents them: its passes are in its
  // client rect's units, the backing scale beyond that.
  Vec2F32 dim = dim_2f32(wm_client_rect_from_window(ws->os));
  F32 backing = wm_backing_scale_from_window(ws->os);
  backing = backing > 0 ? backing : 1.f;
  Vec2S32 size = v2s32((S32)ceil_f32(dim.x*backing), (S32)ceil_f32(dim.y*backing));
  R_Readback image = r_pass_list_readback_scaled(uishell_capture.arena, size, backing, &ws->draw_bucket->passes);
  if(image.data.size == 0) { return WHEELHOUSE_CAPTURE_NOT_NOW; }
  F32 layout = wm_layout_scale_from_window(ws->os);
  layout = layout > 0 ? layout : 1.f;
  uishell_capture_readback(image, layout*backing, out);
  // Its covers, in points, on the theme's background.
  WheelhouseIngressCaptureCover *covers = push_array(uishell_capture.arena, WheelhouseIngressCaptureCover, uishell_capture.cover_count + 1);
  U64 count = 0;
  U32 color = u32_from_rgba(ui_color_from_name(str8_lit("background")));
  String8 label = str8_lit("workspace preview");
  for(U64 i = 0; i < uishell_capture.cover_count + 1; i += 1)
  {
    Rng2F32 rect = {0};
    if(i < uishell_capture.cover_count && uishell_capture.cover_window[i] == ws->cfg_id) { rect = uishell_capture.cover_rect[i]; }
    else if(i == uishell_capture.cover_count && uishell_capture.cover_overflow == ws->cfg_id) { rect = r2f32p(0, 0, dim.x, dim.y); }
    else { continue; }
    covers[count] = (WheelhouseIngressCaptureCover){rect.x0/layout, rect.y0/layout, rect.x1/layout, rect.y1/layout,
                                                    {label.str, label.size}, color};
    count += 1;
  }
  out->covers = covers;
  out->cover_count = count;
  return WHEELHOUSE_CAPTURED;
}
