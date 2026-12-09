// SPIKE (#830): one tab list renderer. Throwaway: this answers whether the
// design in #825 holds in native code. It is not the build.
//
// The renderer draws a record and never looks anything up: the host makes a
// RD_TabItem per View, picks an edge and a style, and gets back what was
// pressed. Layout is a pure function (rd_tab_list_layout) so the dock's
// prepass can place the selected tab's notch (ADR 0007) before anything is
// built, and the build uses the same numbers.

////////////////////////////////
//~ Types

typedef enum RD_TabEdge
{
  RD_TabEdge_Top,
  RD_TabEdge_Bottom,
  RD_TabEdge_Left,
  RD_TabEdge_Right,
  RD_TabEdge_COUNT
}
RD_TabEdge;

typedef enum RD_TabTreatment
{
  RD_TabTreatment_Body,       // the selected tab opens into the panel body
  RD_TabTreatment_Underline,  // Line: an accent bar on the body side
  RD_TabTreatment_Filled,     // a filled selection, like a list row
  RD_TabTreatment_Raised,     // a raised segment, no notch
}
RD_TabTreatment;

typedef enum RD_TabSideText
{
  RD_TabSideText_Upright,
  RD_TabSideText_Rotated,
}
RD_TabSideText;

typedef enum RD_TabDensity
{
  RD_TabDensity_Full,
  RD_TabDensity_Compact,
  RD_TabDensity_Icon,
  RD_TabDensity_Stripe,
  RD_TabDensity_COUNT
}
RD_TabDensity;

read_only global String8 rd_tab_density_names[] =
{
  str8_lit_comp("full"), str8_lit_comp("compact"), str8_lit_comp("icon"), str8_lit_comp("stripe"),
};

typedef enum RD_TabLifecycle
{
  RD_TabLifecycle_Live,
  RD_TabLifecycle_Latent,
  RD_TabLifecycle_Opening,
  RD_TabLifecycle_Ended,
}
RD_TabLifecycle;

typedef enum RD_TabTone
{
  RD_TabTone_Neutral,
  RD_TabTone_Active,
  RD_TabTone_Attention,
  RD_TabTone_Error,
  RD_TabTone_Success,
}
RD_TabTone;

typedef enum RD_TabOverflow
{
  RD_TabOverflow_Scroll,  // the strip scrolls along its edge
  RD_TabOverflow_Hide,    // items past the end are reported hidden (the host's "+N")
}
RD_TabOverflow;

typedef struct RD_TabStyle RD_TabStyle;
struct RD_TabStyle
{
  String8 name;
  RD_TabTreatment treatment;
  F32 corner_radius_em;
  B32 separators;
  F32 gap_em;          // < 0: the tab_gap setting
  F32 max_len_em;
  F32 min_len_em;
  B32 label_upper;
  B32 label_weak;      // unselected labels draw weak
  F32 label_scale;
  RD_TabSideText side_text;
  B32 show_grip;
  B32 show_close;
  B32 recessed_unselected; // unselected tabs take the body × 0.7 (a theme colour, later)
  B32 crowd_to_icons;  // crowding turns unselected tabs into icons before overflowing
  B32 single_plain;    // one item draws as a plain title, with no selected mark
};

// The presets. Today's two looks are the first two.
read_only global RD_TabStyle rd_tab_style_presets[] =
{
  // The workspace strip: the selected tab opens into the body.
  {str8_lit_comp("body"),      RD_TabTreatment_Body,      0.6f, 0, -1.f, 20.f, 6.f, 0, 0, 1.f,   RD_TabSideText_Upright, 1, 1, 1, 1, 0},
  // The sidebar section header: uppercase, 0.82em, weak; the selected one full over an accent underline.
  {str8_lit_comp("line"),      RD_TabTreatment_Underline, 0.f,  1, 0.45f,10.f, 3.f, 1, 1, 0.82f, RD_TabSideText_Upright, 0, 0, 0, 0, 1},
  // A side list: rows with a filled selection.
  {str8_lit_comp("side_list"), RD_TabTreatment_Filled,    0.3f, 0, 0.15f,20.f, 4.f, 0, 0, 1.f,   RD_TabSideText_Upright, 0, 1, 0, 1, 0},
  // Rotated: the body look, text along the edge (JetBrains reading direction).
  {str8_lit_comp("rotated"),   RD_TabTreatment_Body,      0.6f, 0, -1.f, 20.f, 6.f, 0, 0, 1.f,   RD_TabSideText_Rotated, 0, 1, 1, 1, 0},
  // Mac segmented: a raised segment, no notch.
  {str8_lit_comp("segmented"), RD_TabTreatment_Raised,    0.4f, 0, 0.1f, 14.f, 4.f, 0, 0, 0.9f,  RD_TabSideText_Upright, 0, 1, 0, 1, 0},
};

internal RD_TabStyle *
rd_tab_style_from_name(String8 name)
{
  for EachElement(i, rd_tab_style_presets)
  {
    if(str8_match(rd_tab_style_presets[i].name, name, StringMatchFlag_CaseInsensitive)) { return &rd_tab_style_presets[i]; }
  }
  return 0;
}

typedef struct RD_TabItem RD_TabItem;
struct RD_TabItem
{
  RD_ViewAddress view;     // identity
  U64 key;
  DR_FStrList title;       // rich title fragments
  String8 short_title;
  RD_IconKind icon;        // by View kind
  RD_TabLifecycle lifecycle;
  RD_TabTone tone;         // the one live signal
  U64 count;
  B32 selected;
  B32 transient;
  B32 closable;
};

typedef struct RD_TabListParams RD_TabListParams;
struct RD_TabListParams
{
  UI_Key key;
  Rng2F32 rect;          // the strip, in the parent's coordinates
  B32 inline_layout;     // size from rect's dims but sit in the parent's autolayout
  RD_TabEdge edge;
  RD_TabStyle *style;
  RD_TabItem *items;
  U64 count;
  RD_TabOverflow overflow;
  F32 overflow_reserve;  // run length kept for the host's "+N" when hiding
  F32 scroll_off;        // along the run, from last frame
  // Body treatment: the body the selected tab opens into.
  Rng2F32 body_rect;
  Vec4F32 body_bg;
  Vec4F32 frame_color;
  F32 border_px;
};

typedef struct RD_TabListLayout RD_TabListLayout;
struct RD_TabListLayout
{
  Axis2 across;          // the strip's thickness is on this axis
  Axis2 run;             // items run along this one
  Side side;             // which end of `across` the edge is
  F32 thickness;
  F32 run_len;
  F32 gap;
  F32 step;              // between two items
  RD_TabDensity density; // the strip's; crowding may lower an item's
  RD_TabDensity *item_density;
  F32 *len;
  Rng1F32 *span;         // along the run, strip-local, before scroll
  B32 *hidden;
  U64 hidden_count;
  F32 total;
  U64 selected;
  B32 rotated;
  B32 plain;             // one item, drawn as a title
};

typedef struct RD_TabListSignal RD_TabListSignal;
struct RD_TabListSignal
{
  UI_Box *strip;
  UI_Box **boxes;        // per item; nil when hidden
  U64 pressed;           // indices; count when none
  U64 clicked;
  U64 right_clicked;
  U64 middle_clicked;
  U64 close_clicked;
  U64 drag_started;
  B32 strip_right_clicked;
  F32 content_end;       // along the run, screen space
};

////////////////////////////////
//~ Edges

internal Axis2
rd_tab_edge_across(RD_TabEdge edge)
{
  return (edge == RD_TabEdge_Left || edge == RD_TabEdge_Right) ? Axis2_X : Axis2_Y;
}

internal Side
rd_tab_edge_side(RD_TabEdge edge)
{
  return (edge == RD_TabEdge_Bottom || edge == RD_TabEdge_Right) ? Side_Max : Side_Min;
}

internal RD_TabEdge
rd_tab_edge_from_axis_side(Axis2 across, Side side)
{
  if(across == Axis2_X) { return side == Side_Min ? RD_TabEdge_Left : RD_TabEdge_Right; }
  return side == Side_Min ? RD_TabEdge_Top : RD_TabEdge_Bottom;
}

internal B32
rd_tab_edge_is_side(RD_TabEdge edge)
{
  return rd_tab_edge_across(edge) == Axis2_X;
}

// A side strip's width, set by its divider. Spike: kept per panel key here,
// not persisted (the real one is the panel's Presentation State).
typedef struct RD_TabSideWidth RD_TabSideWidth;
struct RD_TabSideWidth { U64 key; F32 em; };
global RD_TabSideWidth rd_tab_side_widths[64];

internal F32
rd_tab_side_width_em(U64 key, F32 fallback_em)
{
  for EachElement(i, rd_tab_side_widths) { if(rd_tab_side_widths[i].key == key && key != 0) { return rd_tab_side_widths[i].em; } }
  return fallback_em;
}

internal void
rd_tab_side_width_set(U64 key, F32 em)
{
  U64 slot = ArrayCount(rd_tab_side_widths);
  for EachElement(i, rd_tab_side_widths)
  {
    if(rd_tab_side_widths[i].key == key) { slot = i; break; }
    if(slot == ArrayCount(rd_tab_side_widths) && rd_tab_side_widths[i].key == 0) { slot = i; }
  }
  if(slot == ArrayCount(rd_tab_side_widths)) { slot = key % ArrayCount(rd_tab_side_widths); }
  rd_tab_side_widths[slot].key = key;
  rd_tab_side_widths[slot].em = em;
}

////////////////////////////////
//~ Labels

// The title as the style draws it: case, size and weight.
internal DR_FStrList
rd_tab_label_fstrs(Arena *arena, RD_TabStyle *style, RD_TabItem *item, B32 compact, B32 plain)
{
  DR_FStrList result = {0};
  Vec4F32 weak = {0};
  UI_TagF("weak") { weak = ui_color_from_name(str8_lit("text")); }
  // A lone item in a weak style reads as a weak title (the sidebar header's).
  B32 draw_weak = (style->label_weak && (!item->selected || plain)) || item->lifecycle == RD_TabLifecycle_Latent || item->lifecycle == RD_TabLifecycle_Ended;
  if(compact)
  {
    DR_FStrParams params = {ui_top_font(), ui_top_text_raster_flags(), ui_color_from_name(str8_lit("text")), ui_top_font_size()};
    String8 s = item->short_title;
    if(style->label_upper) { s = upper_from_str8(arena, s); }
    params.size *= style->label_scale;
    if(draw_weak) { params.color = weak; }
    dr_fstrs_push_new(arena, &result, &params, s);
    return result;
  }
  for(DR_FStrNode *n = item->title.first; n != 0; n = n->next)
  {
    DR_FStr fstr = n->v;
    B32 is_icon = (fstr.params.font.u64[0] == rd_font_from_slot(RD_FontSlot_Icons).u64[0] &&
                   fstr.params.font.u64[1] == rd_font_from_slot(RD_FontSlot_Icons).u64[1]);
    // The Line look has no icons.
    if(is_icon && style->label_upper) { continue; }
    if(style->label_upper && !is_icon) { fstr.string = upper_from_str8(arena, fstr.string); }
    fstr.params.size = (fstr.params.size ? fstr.params.size : ui_top_font_size())*style->label_scale;
    if(draw_weak) { fstr.params.color = weak; }
    DR_FStrNode *dst = push_array(arena, DR_FStrNode, 1);
    dst->v = fstr;
    SLLQueuePush(result.first, result.last, dst);
    result.node_count += 1;
    result.total_size += fstr.string.size;
  }
  return result;
}

internal Vec4F32
rd_tab_tone_color(RD_TabTone tone)
{
  Vec4F32 c = rd_accent_color();
  switch(tone)
  {
    default:{}break;
    case RD_TabTone_Neutral:   { c = ui_color_from_name(str8_lit("text")); c.w = 0.35f; }break;
    case RD_TabTone_Active:    { c = rd_accent_color(); }break;
    case RD_TabTone_Attention: { c = v4f32(0.95f, 0.70f, 0.20f, 1.f); }break;
    case RD_TabTone_Error:     { c = v4f32(0.92f, 0.32f, 0.30f, 1.f); }break;
    case RD_TabTone_Success:   { c = v4f32(0.35f, 0.80f, 0.45f, 1.f); }break;
  }
  return c;
}

////////////////////////////////
//~ Layout: a pure function of the params, so the dock's prepass and the
// build agree.

internal RD_TabListLayout
rd_tab_list_layout(Arena *arena, RD_TabListParams *p)
{
  RD_TabListLayout l = {0};
  RD_TabStyle *style = p->style;
  F32 em = ui_top_font_size();
  l.across = rd_tab_edge_across(p->edge);
  l.run = axis2_flip(l.across);
  l.side = rd_tab_edge_side(p->edge);
  l.thickness = dim_2f32(p->rect).v[l.across];
  l.run_len = dim_2f32(p->rect).v[l.run];
  l.gap = floor_f32(em*(style->gap_em < 0 ? Clamp(0.f, rd_setting_f32_from_name(str8_lit("tab_gap")), 1.f) : style->gap_em));
  l.item_density = push_array(arena, RD_TabDensity, p->count+1);
  l.len = push_array(arena, F32, p->count+1);
  l.span = push_array(arena, Rng1F32, p->count+1);
  l.hidden = push_array(arena, B32, p->count+1);
  l.selected = p->count;
  l.plain = (style->single_plain && p->count == 1);
  // Between items: the gap, or a hairline with the gap either side.
  l.step = (style->separators && !l.plain) ? 2*l.gap + 1.f : l.gap;
  B32 side = rd_tab_edge_is_side(p->edge);
  l.rotated = side && style->side_text == RD_TabSideText_Rotated;

  //- The strip's density. A side strip's width decides it; a top or bottom
  // strip is always full, and crowding lowers items below.
  // Thresholds are em defaults; they'd be theme parameters.
  F32 t_em = l.thickness/em;
  l.density = RD_TabDensity_Full;
  if(side && !l.rotated)
  {
    l.density = (t_em >= 9.f ? RD_TabDensity_Full : t_em >= 5.f ? RD_TabDensity_Compact : t_em >= 1.8f ? RD_TabDensity_Icon : RD_TabDensity_Stripe);
  }
  else if(l.rotated)
  {
    l.density = (t_em >= 1.8f ? RD_TabDensity_Full : t_em >= 1.2f ? RD_TabDensity_Icon : RD_TabDensity_Stripe);
  }

  //- Natural lengths along the run.
  F32 close_len = style->show_close ? em*2.5f : 0;
  F32 grip_len = style->show_grip ? em*UIShell_GripWidthEM : 0;
  // What the build puts around the label: the grip and its padding, or a
  // lead spacer and the text padding either side.
  F32 pad = style->show_grip ? em : (em*(style->label_upper ? 0.3f : 0.5f) + 2*(style->label_upper ? 2.f : ui_top_text_padding()));
  F32 row_len = floor_f32(em*2.4f);
  F32 icon_len = side ? row_len : floor_f32(em*2.6f);
  F32 stripe_len = floor_f32(em*1.6f);
  Temp scratch = scratch_begin(&arena, 1);
  for(U64 i = 0; i < p->count; i++)
  {
    RD_TabItem *item = &p->items[i];
    if(item->selected) { l.selected = i; }
    l.item_density[i] = l.density;
    F32 len = 0;
    switch(l.density)
    {
      case RD_TabDensity_Full:
      {
        if(side && !l.rotated) { len = row_len; }
        else
        {
          DR_FStrList fstrs = rd_tab_label_fstrs(scratch.arena, style, item, 0, l.plain);
          len = dr_dim_from_fstrs(ui_top_tab_size(), &fstrs).x + pad + (l.plain ? 0 : close_len) + grip_len;
          if(item->count) { len += em*1.6f; }
          len = Min(len, em*style->max_len_em);
        }
      }break;
      case RD_TabDensity_Compact: { len = row_len; }break;
      case RD_TabDensity_Icon:    { len = icon_len; }break;
      default:
      case RD_TabDensity_Stripe:  { len = stripe_len; }break;
    }
    l.len[i] = floor_f32(len);
  }
  scratch_end(scratch);

  //- Crowding along the run: tabs shrink to their minimum, then unselected
  // tabs go to icons, then the strip scrolls (or hides, for a "+N").
  F32 avail = l.run_len - 2*l.gap - (p->overflow == RD_TabOverflow_Hide ? 0 : 0);
  F32 total = 0;
  for(U64 i = 0; i < p->count; i++) { total += l.len[i] + (i ? l.step : 0); }
  B32 runs_by_text = (!side || l.rotated) && l.density == RD_TabDensity_Full;
  if(runs_by_text && total > avail && p->count > 0)
  {
    // Water-fill a cap down toward the minimum.
    F32 min_len = em*style->min_len_em;
    F32 gaps = l.step*(p->count-1);
    F32 lo = min_len, hi = em*style->max_len_em;
    for(int iter = 0; iter < 24; iter++)
    {
      F32 cap = (lo+hi)*0.5f, sum = gaps;
      for(U64 i = 0; i < p->count; i++) { sum += Min(l.len[i], Max(cap, min_len)); }
      if(sum > avail) { hi = cap; } else { lo = cap; }
    }
    F32 cap = lo;
    for(U64 i = 0; i < p->count; i++)
    {
      // The selected tab keeps its full length while it fits.
      if(i == l.selected) { continue; }
      l.len[i] = floor_f32(Min(l.len[i], cap));
    }
    total = 0;
    for(U64 i = 0; i < p->count; i++) { total += l.len[i] + (i ? l.step : 0); }
    if(total > avail && style->crowd_to_icons)
    {
      for(U64 i = 0; i < p->count; i++)
      {
        if(i == l.selected) { continue; }
        l.item_density[i] = RD_TabDensity_Icon;
        l.len[i] = icon_len;
      }
      total = 0;
      for(U64 i = 0; i < p->count; i++) { total += l.len[i] + (i ? l.step : 0); }
    }
  }
  if(p->overflow == RD_TabOverflow_Hide && total > avail)
  {
    // Hide unselected items from the end until the rest and the host's chip fit.
    F32 budget = avail - p->overflow_reserve;
    F32 used = (l.selected < p->count ? l.len[l.selected] : 0);
    U64 shown = (l.selected < p->count);
    for(U64 i = 0; i < p->count; i++)
    {
      if(i == l.selected) { continue; }
      F32 need = l.len[i] + (shown ? l.step : 0);
      if(used + need <= budget) { used += need; shown += 1; }
      else { l.hidden[i] = 1; l.hidden_count += 1; }
    }
  }

  //- Spans.
  F32 at = l.gap;
  for(U64 i = 0; i < p->count; i++)
  {
    if(l.hidden[i]) { continue; }
    l.span[i] = r1f32(at, at + l.len[i]);
    at += l.len[i] + l.step;
  }
  l.total = at - l.step + l.gap;
  return l;
}

// The selected item's rect on screen, from the layout: what the prepass
// notches the body edge with.
internal Rng2F32
rd_tab_list_item_rect(RD_TabListParams *p, RD_TabListLayout *l, U64 i)
{
  Rng2F32 r = p->rect;
  F32 origin = p->rect.p0.v[l->run] - floor_f32(p->scroll_off);
  r.p0.v[l->run] = origin + l->span[i].min;
  r.p1.v[l->run] = origin + l->span[i].max;
  return r;
}

////////////////////////////////
//~ Drawing

typedef struct RD_TabRotatedLabel RD_TabRotatedLabel;
struct RD_TabRotatedLabel
{
  DR_FStrList fstrs;
  B32 bottom_to_top;  // the left edge reads bottom to top, the right top to bottom
};

// Rotated text: the label is laid out as a horizontal run in its own frame,
// then turned 90° about the box. The box itself stays axis-aligned, so
// hit-testing and the clip (a screen-space scissor) need nothing new.
internal UI_BOX_CUSTOM_DRAW(rd_tab_rotated_label_draw)
{
  RD_TabRotatedLabel *data = (RD_TabRotatedLabel *)user_data;
  Temp scratch = scratch_begin(0, 0);
  DR_FRunList fruns = dr_fruns_from_fstrs(scratch.arena, ui_top_tab_size(), &data->fstrs);
  Vec2F32 dim = dim_2f32(box->rect);
  F32 len = dim.y, thick = dim.x;
  FNT_Tag font = ui_top_font();
  F32 size = data->fstrs.first ? data->fstrs.first->v.params.size : ui_top_font_size();
  if(size == 0) { size = ui_top_font_size(); }
  FNT_Metrics m = fnt_metrics_from_tag_size(font, size);
  F32 pad = floor_f32(ui_top_font_size()*0.5f);
  // In the label's own frame: u along the reading direction, v down the glyphs.
  F32 baseline_v = floor_f32(thick/2.f + m.ascent/2.f - m.descent/2.f);
  Mat3x3F32 rot = mat_3x3f32(1.f);
  if(data->bottom_to_top)
  {
    // u -> -y, v -> +x; the origin at the box's bottom-left.
    rot.v[0][0] = 0;  rot.v[0][1] = -1;
    rot.v[1][0] = 1;  rot.v[1][1] = 0;
    rot.v[2][0] = round_f32(box->rect.x0); rot.v[2][1] = round_f32(box->rect.y1);
  }
  else
  {
    // u -> +y, v -> -x; the origin at the box's top-right.
    rot.v[0][0] = 0;  rot.v[0][1] = 1;
    rot.v[1][0] = -1; rot.v[1][1] = 0;
    rot.v[2][0] = round_f32(box->rect.x1); rot.v[2][1] = round_f32(box->rect.y0);
  }
  FNT_Run trailer = dr_fnt_run_from_string(font, size, 0, ui_top_tab_size(), ui_top_text_raster_flags(), str8_lit("…"));
  DR_XForm2DScope(mul_3x3f32(dr_top_xform2d(), rot))
  {
    dr_truncated_fancy_run_list(v2f32(pad, baseline_v), &fruns, Max(0.f, len - 2*pad), trailer);
  }
  scratch_end(scratch);
}

typedef struct RD_TabBodyFrame RD_TabBodyFrame;
struct RD_TabBodyFrame
{
  Rng2F32 clip_rect;
  Vec4F32 color;
  F32 border_px;
  Axis2 across;
  Side side;
  F32 body_edge_p;
};

// The selected tab's open outline, joined to the body edge: the edge-relative
// rd_selected_tab_frame_draw.
internal UI_BOX_CUSTOM_DRAW(rd_tab_body_frame_draw)
{
  RD_TabBodyFrame *d = (RD_TabBodyFrame *)user_data;
  Rng2F32 top_clip = dr_top_clip();
  Rng2F32 clip = d->clip_rect, cap_clip = clip;
  F32 t = d->border_px;
  Axis2 a = d->across, run = axis2_flip(a);
  if(d->side == Side_Max) { cap_clip.p0.v[a] = Max(cap_clip.p0.v[a], d->body_edge_p + t); }
  else                    { cap_clip.p1.v[a] = Min(cap_clip.p1.v[a], d->body_edge_p - t); }
  if(top_clip.x1 != 0 || top_clip.y1 != 0) { clip = intersect_2f32(clip, top_clip); cap_clip = intersect_2f32(cap_clip, top_clip); }
  DR_ClipScope(cap_clip)
  {
    F32 rounded = rd_setting_f32_from_name(str8_lit("rounded_corner_amount"));
    R_Rect2DInst *inst = dr_rect(pad_2f32(box->rect, 1.f), d->color, 0, t, 1.f);
    for EachIndex(c, Corner_COUNT) { inst->corner_radii[c] = box->corner_radii[c]*rounded; }
  }
  DR_ClipScope(clip)
  {
    Rng2F32 j0 = box->rect, j1 = box->rect;
    j0.p0.v[a] = j1.p0.v[a] = d->body_edge_p - t;
    j0.p1.v[a] = j1.p1.v[a] = d->body_edge_p + t;
    j0.p1.v[run] = box->rect.p0.v[run] + t;
    j1.p0.v[run] = box->rect.p1.v[run] - t;
    dr_rect(j0, d->color, 0, 0, 0);
    dr_rect(j1, d->color, 0, 0, 0);
  }
}

// A round dot in the tone's colour.
internal void
rd_tab_dot(RD_TabTone tone, F32 size, String8 key)
{
  UI_PrefWidth(ui_px(size*2, 1)) UI_PrefHeight(ui_pct(1, 0)) UI_ChildLayoutAxis(Axis2_Y)
  {
    UI_Box *slot = ui_build_box_from_key(0, ui_key_zero());
    UI_Parent(slot)
    {
      ui_spacer(ui_pct(1, 0));
      UI_PrefWidth(ui_px(size, 1)) UI_PrefHeight(ui_px(size, 1)) UI_CornerRadius(size*0.5f) UI_BackgroundColor(rd_tab_tone_color(tone))
      { ui_build_box_from_key(UI_BoxFlag_DrawBackground, ui_key_zero()); }
      ui_spacer(ui_pct(1, 0));
    }
    (void)key;
  }
}

internal UI_Signal uishell_sidebar_grip(String8 key, String8 description);

// Builds the strip. The host turns what comes back into commands.
internal RD_TabListSignal
rd_tab_list_ui(Arena *arena, RD_TabListParams *p, RD_TabListLayout *l)
{
  RD_TabListSignal result = {0};
  RD_TabStyle *style = p->style;
  F32 em = ui_top_font_size();
  result.boxes = push_array(arena, UI_Box *, p->count+1);
  result.pressed = result.clicked = result.right_clicked = result.middle_clicked = result.close_clicked = result.drag_started = p->count;
  for(U64 i = 0; i < p->count; i++) { result.boxes[i] = &ui_nil_box; }
  Axis2 across = l->across, run = l->run;
  Side side = l->side;
  B32 side_edge = rd_tab_edge_is_side(p->edge);

  //- The strip: items run along it and it scrolls that way.
  UI_BoxFlags strip_flags = (UI_BoxFlag_Clip|UI_BoxFlag_Clickable|
                             (UI_BoxFlag_AllowOverflowX<<across)|
                             (UI_BoxFlag_ViewScrollX<<run)|(UI_BoxFlag_ViewClampX<<run));
  UI_Box *strip;
  if(p->inline_layout)
  {
    UI_PrefWidth(ui_px(dim_2f32(p->rect).x, 1)) UI_PrefHeight(ui_px(dim_2f32(p->rect).y, 1)) UI_ChildLayoutAxis(run)
    { strip = ui_build_box_from_key(strip_flags, p->key); }
  }
  else
  {
    UI_Rect(p->rect) UI_ChildLayoutAxis(run) UI_CornerRadius(0)
    { strip = ui_build_box_from_key(strip_flags, p->key); }
  }
  result.strip = strip;
  F32 radius = floor_f32(em*style->corner_radius_em);
  // The corners away from the body round.
  F32 radii[Corner_COUNT] = {0};
  for EachIndex(c, Corner_COUNT)
  {
    U64 bit = across == Axis2_X ? (c >> 1) : (c & 1);
    B32 far = (side == Side_Min) ? (bit == 0) : (bit == 1);
    radii[c] = (style->treatment == RD_TabTreatment_Body) ? (far ? radius : 0) : radius;
  }

  UI_Parent(strip) UI_Focus(UI_FocusKind_Off)
  {
    ui_set_next_pref_size(run, ui_px(l->gap, 1));
    ui_set_next_pref_size(across, ui_px(l->thickness, 1));
    ui_build_box_from_key(0, ui_key_zero());
    B32 any = 0;
    for(U64 i = 0; i < p->count; i++)
    {
      if(l->hidden[i]) { continue; }
      RD_TabItem *item = &p->items[i];
      RD_TabDensity density = l->item_density[i];
      B32 selected = item->selected;
      //- A separator between entries.
      if(any && style->separators && !l->plain)
      {
        // A hairline, centred in the step, half the strip's thickness.
        Vec4F32 color = ui_color_from_name(str8_lit("text")); color.w = 0.25f;
        UI_Box *slot;
        ui_set_next_pref_size(run, ui_px(l->step, 1));
        ui_set_next_pref_size(across, ui_px(l->thickness, 1));
        slot = ui_build_box_from_key(0, ui_key_zero());
        Rng2F32 line = {0};
        line.p0.v[run] = l->gap; line.p1.v[run] = l->gap + 1.f;
        line.p0.v[across] = floor_f32(l->thickness*0.25f); line.p1.v[across] = floor_f32(l->thickness*0.75f);
        UI_Parent(slot) UI_Rect(line) UI_BackgroundColor(color)
        { ui_build_box_from_key(UI_BoxFlag_DrawBackground, ui_key_zero()); }
      }
      else if(any)
      {
        ui_set_next_pref_size(run, ui_px(l->gap, 1));
        ui_set_next_pref_size(across, ui_px(l->thickness, 1));
        ui_build_box_from_key(0, ui_key_zero());
      }
      any = 1;

      //- The item's slot: a hairline off the far edge, then the tab.
      UI_Box *column;
      ui_set_next_pref_size(run, ui_px(l->len[i], 1));
      ui_set_next_pref_size(across, ui_px(l->thickness, 1));
      UI_ChildLayoutAxis(across) { column = ui_build_box_from_stringf(0, "tab_column_%I64x", item->key); }
      UI_Box *tab = &ui_nil_box;
      UI_Parent(column)
      {
        F32 far_gap = (style->treatment == RD_TabTreatment_Body) ? 1.f : 0.f;
        if(side == Side_Min && far_gap > 0) { ui_spacer(ui_px(far_gap, 1)); }
        UI_BoxFlags flags = UI_BoxFlag_Clickable|UI_BoxFlag_DrawHotEffects|UI_BoxFlag_DisableFocusBorder|UI_BoxFlag_DisableFocusOverlay;
        Vec4F32 bg = {0};
        B32 has_bg = 0;
        switch(style->treatment)
        {
          case RD_TabTreatment_Body:
          {
            if(selected) { bg = p->body_bg; has_bg = 1; flags |= UI_BoxFlag_DrawDropShadow; }
            else if(style->recessed_unselected)
            {
              bg = p->body_bg; bg.x *= 0.7f; bg.y *= 0.7f; bg.z *= 0.7f; has_bg = 1;
              flags |= UI_BoxFlag_DrawBorder;
            }
          }break;
          case RD_TabTreatment_Filled:
          {
            if(selected) { bg = ui_color_from_name(str8_lit("selection")); has_bg = 1; }
          }break;
          case RD_TabTreatment_Raised:
          {
            if(selected) { bg = p->body_bg; has_bg = 1; flags |= UI_BoxFlag_DrawBorder|UI_BoxFlag_DrawDropShadow; }
          }break;
          default:{}break;
        }
        if(density == RD_TabDensity_Stripe) { has_bg = 0; flags &= ~(UI_BoxFlag_DrawBorder|UI_BoxFlag_DrawDropShadow); }
        if(has_bg) { flags |= UI_BoxFlag_DrawBackground; ui_set_next_background_color(bg); }
        ui_set_next_pref_size(run, ui_px(l->len[i], 1));
        ui_set_next_pref_size(across, ui_px(l->thickness - far_gap, 1));
        // A rotated tab or a side row lays its parts out along the run;
        // otherwise across it.
        Axis2 content_axis = (l->rotated ? Axis2_Y : Axis2_X);
        UI_CornerRadius00(radii[Corner_00]) UI_CornerRadius01(radii[Corner_01]) UI_CornerRadius10(radii[Corner_10]) UI_CornerRadius11(radii[Corner_11])
          UI_ChildLayoutAxis(content_axis)
          UI_TagF(selected ? "" : "inactive")
          UI_TagF(item->transient ? "auto" : "")
        { tab = ui_build_box_from_stringf(flags, "tab_%I64x", item->key); }
        if(side == Side_Max && far_gap > 0) { ui_spacer(ui_px(far_gap, 1)); }

        if(selected && style->treatment == RD_TabTreatment_Body && p->border_px >= 1.f && density != RD_TabDensity_Stripe)
        {
          RD_TabBodyFrame *frame = push_array(ui_build_arena(), RD_TabBodyFrame, 1);
          frame->clip_rect = p->inline_layout ? strip->rect : p->rect;
          frame->color = p->frame_color;
          frame->border_px = p->border_px;
          frame->across = across;
          frame->side = side;
          frame->body_edge_p = p->body_rect.v[side_flip(side)].v[across];
          if(side == Side_Max) { frame->clip_rect.p0.v[across] = frame->body_edge_p - p->border_px; }
          else                 { frame->clip_rect.p1.v[across] = frame->body_edge_p + p->border_px; }
          ui_box_equip_custom_draw(tab, rd_tab_body_frame_draw, frame);
        }
      }
      result.boxes[i] = tab;

      //- The tab's parts, by density.
      UI_Parent(tab)
      {
        switch(density)
        {
          case RD_TabDensity_Full:
          {
            DR_FStrList fstrs = rd_tab_label_fstrs(ui_build_arena(), style, item, 0, l->plain);
            if(l->rotated)
            {
              B32 btt = (p->edge == RD_TabEdge_Left);
              UI_Box *close_slot = &ui_nil_box;
              // The close sits where reading ends.
              if(btt && style->show_close && item->closable) UI_PrefWidth(ui_pct(1, 0)) UI_PrefHeight(ui_em(2.5f, 1)) RD_Font(RD_FontSlot_Icons) UI_FontSize(em*0.75f) UI_TextAlignment(UI_TextAlign_Center) UI_TagF("weak")
              { close_slot = ui_build_box_from_stringf(UI_BoxFlag_Clickable|UI_BoxFlag_DrawText|UI_BoxFlag_DrawHotEffects, "%S###close_%I64x", rd_icon_kind_text_table[RD_IconKind_X], item->key); }
              UI_PrefWidth(ui_pct(1, 0)) UI_PrefHeight(ui_pct(1, 0))
              {
                UI_Box *label = ui_build_box_from_stringf(0, "label_%I64x", item->key);
                RD_TabRotatedLabel *data = push_array(ui_build_arena(), RD_TabRotatedLabel, 1);
                data->fstrs = fstrs;
                data->bottom_to_top = btt;
                ui_box_equip_custom_draw(label, rd_tab_rotated_label_draw, data);
              }
              if(!btt && style->show_close && item->closable) UI_PrefWidth(ui_pct(1, 0)) UI_PrefHeight(ui_em(2.5f, 1)) RD_Font(RD_FontSlot_Icons) UI_FontSize(em*0.75f) UI_TextAlignment(UI_TextAlign_Center) UI_TagF("weak")
              { close_slot = ui_build_box_from_stringf(UI_BoxFlag_Clickable|UI_BoxFlag_DrawText|UI_BoxFlag_DrawHotEffects, "%S###close_%I64x", rd_icon_kind_text_table[RD_IconKind_X], item->key); }
              if(!ui_box_is_nil(close_slot))
              {
                if(ui_clicked(ui_signal_from_box(close_slot))) { result.close_clicked = i; }
              }
            }
            else
            {
              if(style->show_grip && !l->plain) UI_PrefWidth(ui_em(UIShell_GripWidthEM, 1))
              {
                UI_Signal grip = uishell_sidebar_grip(str8_lit("tab_drag"), str8_lit("Drag tab"));
                if(ui_pressed(grip)) { result.pressed = i; }
                if(ui_dragging(grip) && !rd_drag_is_active() && length_2f32(ui_drag_delta()) > UIShell_DragThresholdPT) { result.drag_started = i; }
              }
              else if(!style->show_grip) { ui_spacer(ui_em(style->label_upper ? 0.3f : 0.5f, 1)); }
              UI_PrefWidth(ui_pct(1, 0)) UI_TextPadding(style->label_upper ? 2.f : ui_top_text_padding())
              {
                UI_Box *name = ui_build_box_from_key(UI_BoxFlag_DrawText, ui_key_zero());
                ui_box_equip_display_fstrs(name, &fstrs);
              }
              if(item->count) UI_PrefWidth(ui_em(1.6f, 1)) UI_TagF("weak") UI_FontSize(em*0.8f)
              { ui_label(push_str8f(ui_build_arena(), "%I64u", item->count)); }
              if(style->show_close && !l->plain)
              {
                F32 close_w = em*2.5f;
                F32 mx = ceil_f32(em*0.5f), inner = Max(0.f, close_w - 2*mx);
                F32 my = Max(0.f, floor_f32((l->thickness - inner)*0.5f));
                if(side_edge) { my = Max(0.f, floor_f32((l->len[i] - inner)*0.5f)); }
                UI_PrefWidth(ui_px(close_w, 1)) UI_TextAlignment(UI_TextAlign_Center) RD_Font(RD_FontSlot_Icons) UI_FontSize(em*0.75f)
                  UI_TagF(".") UI_TagF("tab") UI_TagF("weak") UI_TagF("implicit") UI_VisualMarginX(mx) UI_VisualMarginY(my) UI_CornerRadius(inner*0.5f)
                {
                  UI_Box *close = ui_build_box_from_stringf((item->closable ? 0 : UI_BoxFlag_Disabled)|UI_BoxFlag_Clickable|UI_BoxFlag_DrawBorder|UI_BoxFlag_DrawBackground|
                                                            UI_BoxFlag_DrawText|UI_BoxFlag_DrawHotEffects|UI_BoxFlag_DrawActiveEffects,
                                                            "%S###close_view_%I64x", rd_icon_kind_text_table[RD_IconKind_X], item->key);
                  UI_Signal sig = ui_signal_from_box(close);
                  if(ui_clicked(sig) || ui_middle_clicked(sig)) { result.close_clicked = i; }
                }
              }
            }
          }break;
          case RD_TabDensity_Compact:
          {
            ui_spacer(ui_em(0.5f, 1));
            RD_Font(RD_FontSlot_Icons) UI_FontSize(em*0.85f) UI_PrefWidth(ui_em(1.6f, 1))
            { ui_label(rd_icon_kind_text_table[item->icon]); }
            DR_FStrList fstrs = rd_tab_label_fstrs(ui_build_arena(), style, item, 1, l->plain);
            UI_PrefWidth(ui_pct(1, 0))
            {
              UI_Box *name = ui_build_box_from_key(UI_BoxFlag_DrawText, ui_key_zero());
              ui_box_equip_display_fstrs(name, &fstrs);
            }
            if(item->tone != RD_TabTone_Neutral) { rd_tab_dot(item->tone, floor_f32(em*0.5f), str8_zero()); }
            ui_spacer(ui_em(0.4f, 1));
          }break;
          case RD_TabDensity_Icon:
          {
            UI_PrefWidth(ui_pct(1, 0)) UI_PrefHeight(ui_pct(1, 0)) UI_TextAlignment(UI_TextAlign_Center) RD_Font(RD_FontSlot_Icons) UI_FontSize(em*0.95f)
              UI_TagF(selected ? "" : "weak")
            {
              UI_Box *icon = ui_build_box_from_key(UI_BoxFlag_DrawText, ui_key_zero());
              ui_box_equip_display_string(icon, rd_icon_kind_text_table[item->icon]);
            }
            if(item->tone != RD_TabTone_Neutral)
            {
              F32 dot = floor_f32(em*0.45f);
              UI_Parent(tab) UI_FixedX(dim_2f32(tab->rect).x - dot - 3.f) UI_FixedY(3.f) UI_PrefWidth(ui_px(dot, 1)) UI_PrefHeight(ui_px(dot, 1))
                UI_CornerRadius(dot*0.5f) UI_BackgroundColor(rd_tab_tone_color(item->tone))
              { ui_build_box_from_key(UI_BoxFlag_DrawBackground|UI_BoxFlag_Floating, ui_key_zero()); }
            }
          }break;
          default:
          case RD_TabDensity_Stripe:
          {
            // A 4px bar along the edge, accent when selected, tone otherwise.
            Vec4F32 c = selected ? rd_accent_color() : rd_tab_tone_color(item->tone);
            F32 w = Min(4.f, l->thickness);
            Rng2F32 bar = {0};
            bar.p0.v[across] = side == Side_Min ? 1.f : l->thickness - w - 1.f;
            bar.p1.v[across] = bar.p0.v[across] + w;
            bar.p0.v[run] = 2.f;
            bar.p1.v[run] = l->len[i] - 2.f;
            UI_Rect(bar) UI_CornerRadius(w*0.5f) UI_BackgroundColor(c)
            { ui_build_box_from_key(UI_BoxFlag_DrawBackground|UI_BoxFlag_Floating, ui_key_zero()); }
          }break;
        }
      }

      //- Line: the selected one sits over an accent bar on the body side.
      if(style->treatment == RD_TabTreatment_Underline && selected && !l->plain && density != RD_TabDensity_Stripe)
      {
        Rng2F32 bar = {0};
        F32 pad = (side_edge ? 0 : ui_top_text_padding());
        bar.p0.v[run] = pad;
        bar.p1.v[run] = Max(pad, l->len[i] - pad);
        Side body_side = side_flip(side);
        bar.p0.v[across] = body_side == Side_Max ? l->thickness - 2.f : 0;
        bar.p1.v[across] = bar.p0.v[across] + 2.f;
        UI_Parent(tab) UI_Rect(bar) UI_BackgroundColor(rd_drop_accent(1.f)) UI_CornerRadius(1.f)
        { ui_build_box_from_key(UI_BoxFlag_DrawBackground|UI_BoxFlag_Floating, ui_key_from_stringf(tab->key, "selected_mark")); }
      }

      //- Events. Close is the renderer's only action; the rest are reported.
      UI_Signal sig = ui_signal_from_box(tab);
      if(ui_pressed(sig)) { result.pressed = i; }
      if(ui_clicked(sig)) { result.clicked = i; }
      if(ui_dragging(sig) && !rd_drag_is_active() && length_2f32(ui_drag_delta()) > UIShell_DragThresholdPT) { result.drag_started = i; }
      if(ui_right_clicked(sig)) { result.right_clicked = i; }
      if(ui_middle_clicked(sig)) { result.middle_clicked = i; }
      result.content_end = Max(result.content_end, tab->rect.p1.v[run]);
    }
  }
  if(ui_right_clicked(ui_signal_from_box(strip))) { result.strip_right_clicked = 1; }
  return result;
}

////////////////////////////////
//~ SPIKE screenshots: the window's own stage, read back, so modes can be
// captured from a test profile without the window server.

global String8 rd_tab_spike_shot_dir = {0};
global U64 rd_tab_spike_shot_frames = 0;
global U64 rd_tab_spike_shot_index = 0;
global String8 rd_tab_spike_shot_name = {0};
global U8 rd_tab_spike_shot_name_buf[64];

internal R_Readback uishell_overview_benchmark_readback(Arena *arena, RD_WindowState *ws);

internal void
rd_tab_spike_screenshot(RD_WindowState *ws)
{
#if OS_MAC
  if(rd_tab_spike_shot_dir.size == 0) { return; }
  Temp scratch = scratch_begin(0, 0);
  // The frame's own passes, rendered offscreen at 2x (as the border
  // diagnostics do), so it works with no drawable (a locked screen).
  F32 scale = 2.f;
  Rng2F32 client = wm_client_rect_from_window(ws->os);
  typedef struct Saved Saved;
  struct Saved { Saved *next; R_BatchGroup2DNode *g; R_BatchGroup2DParams params; };
  Saved *saved = 0;
  for(R_PassNode *p = ws->draw_bucket->passes.first; p; p = p->next)
  {
    if(p->v.kind != R_PassKind_UI) { continue; }
    for(R_BatchGroup2DNode *g = p->v.params_ui->rects.first; g; g = g->next)
    {
      Saved *s = push_array(scratch.arena, Saved, 1);
      s->g = g; s->params = g->params;
      SLLStackPush(saved, s);
      g->params.xform = mul_3x3f32(make_scale_3x3f32(v2f32(scale, scale)), g->params.xform);
      g->params.clip.p0 = scale_2f32(g->params.clip.p0, scale);
      g->params.clip.p1 = scale_2f32(g->params.clip.p1, scale);
    }
  }
  R_Readback rb = r_pass_list_readback(scratch.arena, v2s32((S32)ceil_f32(client.x1*scale), (S32)ceil_f32(client.y1*scale)), &ws->draw_bucket->passes);
  for(Saved *s = saved; s; s = s->next) { s->g->params = s->params; }
  if(rb.format == R_Tex2DFormat_BGRA8 && rb.data.size >= (U64)rb.size.x*rb.size.y*4)
  {
    U64 count = (U64)rb.size.x*rb.size.y;
    U8 *rgb = push_array_no_zero(scratch.arena, U8, count*3);
    for(U64 i = 0; i < count; i += 1) { rgb[3*i] = rb.data.str[4*i+2]; rgb[3*i+1] = rb.data.str[4*i+1]; rgb[3*i+2] = rb.data.str[4*i]; }
    String8List output = {0};
    str8_list_push(scratch.arena, &output, push_str8f(scratch.arena, "P6\n%i %i\n255\n", rb.size.x, rb.size.y));
    str8_list_push(scratch.arena, &output, str8(rgb, count*3));
    String8 path = push_str8f(scratch.arena, "%S/shot_%02I64u%s%S.ppm", rd_tab_spike_shot_dir, rd_tab_spike_shot_index,
                              rd_tab_spike_shot_name.size ? "_" : "", rd_tab_spike_shot_name);
    rd_tab_spike_shot_index += 1;
    B32 ok = write_data_list_to_file_path(path, output);
    fprintf(stderr, "spike screenshot %.*s: %s\n", str8_varg(path), ok ? "ok" : "failed");
  }
  else { fprintf(stderr, "spike screenshot: no readback\n"); }
  scratch_end(scratch);
#endif
}
