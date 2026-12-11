//! `GET /v1/observed/image` (#882; docs/protocol/automation-endpoint.md,
//! "Images"). A request waits in [`Automation::captures`] for the UI
//! thread, which serves the first one waiting on one of two paths:
//!
//! - **The window path** (a window and what it draws outside its
//!   workspaces): at a frame's end, the window's passes are read back once,
//!   while its camera is still, and cropped to the node's bounds in the
//!   Placement Tree.
//! - **The workspace path** (a workspace, its panels and Views): the next
//!   frame renders the workspace again offscreen, at the image's size, with
//!   placeholders for its sensitive Views. [`wanted`] says which workspace,
//!   and [`locate`] finds the node in the workspace's own walk and says what
//!   to render.
//!
//! The UI thread copies the pixels once, into a buffer reused from one
//! capture to the next; redacting (on the window path), scaling, marks and
//! encoding run on a blocking task.
use std::{
    collections::VecDeque,
    mem, slice,
    sync::{atomic::Ordering::SeqCst, Arc},
    time::{Duration, Instant},
};

use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{to_value, Value};
use tokio::{sync::oneshot, task, time::timeout};
use wheelhouse_core::automation::{Bounds, Node, ViewOwner};

use super::{
    cbor_wanted, encode, find,
    image::{
        blanks, covers, encode as encode_image, in_image, mark, plan, redact, scale, to_image, Blank, Cover, Format, Pixels, Plan, MAX_SIDE,
    },
    nest_workspaces, Automation, Held, FRAME_WAIT, SCHEMA,
};
use crate::AUTOMATION_OFF;

/// The most requests waiting at once; more get 503.
pub const MAX_WAITING: usize = 8;

/// The largest pixel buffer kept between captures, 2048² RGBA.
const KEPT_BYTES: usize = 2048 * 2048 * 4;

/// What `image` takes.
#[derive(Debug, Default, Deserialize)]
pub struct Params {
    pub id: Option<String>,
    pub max: Option<String>,
    pub format: Option<String>,
    pub marks: Option<String>,
}

/// Which path a node's image takes: the window's passes, or its
/// workspace rendered again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Window([u8; 16]),
    Workspace([u8; 16]),
}

impl Route {
    /// The path for the node with Automation ID `id`, by the owner its ID
    /// starts with: its first two segments, `window/<uuid>` or
    /// `workspace/<uuid>`. Any other is no route (404).
    pub fn of(id: &str) -> Option<Route> {
        let end = id.match_indices('/').nth(1).map_or(id.len(), |(i, _)| i);
        Some(match ViewOwner::from_automation_id(&id[..end])? {
            ViewOwner::Window(window) => Route::Window(window.to_bytes()),
            ViewOwner::Workspace(workspace) => Route::Workspace(workspace.to_bytes()),
        })
    }
}

/// An image asked for.
#[derive(Clone, Debug)]
pub struct Asked {
    pub id: String,
    pub route: Route,
    pub max: u32,
    pub format: Format,
    pub marks: bool,
}

impl Asked {
    /// The request `params` make; a status for one that can't be served.
    pub fn from_params(params: Params) -> Result<Asked, (StatusCode, &'static str)> {
        let id = params.id.filter(|id| !id.is_empty()).ok_or((StatusCode::BAD_REQUEST, "id is required"))?;
        let max = match params.max {
            None => MAX_SIDE,
            Some(max) => max.parse::<u32>().ok().filter(|&max| max > 0).ok_or((StatusCode::BAD_REQUEST, "max is a positive number"))?,
        };
        let format = match params.format {
            None => Format::Png,
            Some(format) => Format::parse(&format).ok_or((StatusCode::BAD_REQUEST, "format is png or webp"))?,
        };
        let marks = match params.marks.as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(_) => return Err((StatusCode::BAD_REQUEST, "marks is 0 or 1")),
        };
        let route = Route::of(&id).ok_or((StatusCode::NOT_FOUND, "no node has that ID"))?;
        Ok(Asked { id, route, max: max.min(MAX_SIDE), format, marks })
    }
}

pub struct Waiting {
    asked: Asked,
    deadline: Instant,
    /// The workspace path: what [`locate`] found in this frame's walk.
    located: Locating,
    reply: oneshot::Sender<Result<Shot, StatusCode>>,
}

/// Where the workspace path is with a request.
enum Locating {
    /// Not looked for yet, or looked for in a frame that rendered nothing.
    Not,
    /// Not in the workspace's walk: the frame's end says 409 or 404 by its
    /// Semantic Tree.
    Missing,
    /// Found, and rendered this frame.
    Found(Box<Located>),
}

struct Located {
    plan: Plan,
    crop: Bounds,
    subtree: Node,
    blanks: Vec<Blank>,
}

/// What the UI thread gives a request: the pixels it read back, copied,
/// still in the readback's order.
pub struct Shot {
    asked: Asked,
    pixels: Pixels,
    readback_format: u32,
    cursor: String,
    plan: Plan,
    /// The crop: its top left is the image's, in logical pixels.
    crop: Bounds,
    /// The pixels' own image pixels per logical pixel.
    scale: f64,
    /// The pixels' top left in the readback's pixels: where the crop was
    /// cut, rounded, which the blanks are placed from.
    pixel_origin: (i64, i64),
    subtree: Node,
    blanks: Vec<Blank>,
    /// The window path: the sensitive rects are still to be filled. The
    /// workspace path never drew them.
    redact: bool,
}

/// The image's JSON or CBOR part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    pub schema: u32,
    pub cursor: String,
    pub scale: f64,
    pub width: u32,
    pub height: u32,
    /// The node and what is under it, bounds in image pixels.
    pub nodes: Vec<Node>,
    /// The sensitive nodes blanked, in preorder.
    pub redacted: Vec<String>,
}

/// What the recorder keeps of an image's response: its metadata, never its
/// pixels.
#[derive(Clone, Debug)]
pub struct Recorded(pub Value);

/// A readback the host gives: its size, pixel order (`READBACK_*`), bytes,
/// and its pixels per logical pixel.
pub struct Readback<'a> {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub data: &'a [u8],
    pub scale: f64,
    /// A window's: content no node places, blanked whole.
    pub covers: Vec<Cover>,
}

/// What the host's capture does with a target.
pub enum Taken<'a> {
    Pixels(Readback<'a>),
    /// Not this frame: the window's camera is in a flight, or nothing was
    /// rendered.
    NotNow,
    /// No window has that ID.
    Gone,
}

/// What the host's capture is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Window([u8; 16]),
    /// The workspace rendered this frame for the first request.
    Workspace,
}

pub async fn image(State(automation): State<Arc<Automation>>, Query(params): Query<Params>, headers: HeaderMap) -> Response {
    // Off, the route isn't there at all: 404 before the query is read.
    if automation.mode.load(SeqCst) == AUTOMATION_OFF {
        return StatusCode::NOT_FOUND.into_response();
    }
    let cbor = cbor_wanted(&headers);
    let asked = match Asked::from_params(params) {
        Ok(asked) => asked,
        Err(refused) => return refused.into_response(),
    };
    // Boxes are annotated, so sensitive ones are known, while it waits.
    let _placement = Held::new(&automation, |a| &a.placement);
    let Some(shot) = queue(&automation, asked) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    (automation.wake)();
    let shot = match timeout(FRAME_WAIT + Duration::from_secs(1), shot).await {
        Ok(Ok(Ok(shot))) => shot,
        Ok(Ok(Err(status))) => return status.into_response(),
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let finishing = automation.clone();
    match task::spawn_blocking(move || finish(&finishing, shot, cbor)).await {
        Ok(Some((body, recorded))) => {
            let content_type = format!("multipart/mixed; boundary={BOUNDARY}");
            let mut response =
                ([(header::CACHE_CONTROL, "no-store".to_owned()), (header::CONTENT_TYPE, content_type)], body).into_response();
            response.extensions_mut().insert(recorded);
            response
        }
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "the image couldn't be encoded").into_response(),
    }
}

/// `asked` waiting for the UI thread: its answer, or `None` when too many
/// wait.
pub fn queue(automation: &Automation, asked: Asked) -> Option<oneshot::Receiver<Result<Shot, StatusCode>>> {
    let (reply, shot) = oneshot::channel();
    let mut queue = automation.captures.lock().unwrap_or_else(|e| e.into_inner());
    // Counted, not the queue's length: frame_end holds the queue apart
    // while the host reads back, and those requests still wait.
    if automation.capturing.load(SeqCst) >= MAX_WAITING {
        return None;
    }
    queue.push_back(Waiting { asked, deadline: Instant::now() + FRAME_WAIT, located: Locating::Not, reply });
    automation.capturing.fetch_add(1, SeqCst);
    Some(shot)
}

/// Never in the metadata, which has no `-` beside `=`. An image's bytes
/// could hold it only by chance; each part carries its Content-Length, so
/// a client reading by length doesn't depend on that.
pub const BOUNDARY: &str = "wheelhouse-image-7f3c9a";

/// The shot redacted, scaled, marked and encoded: the response's body and
/// what is recorded of it. Its pixel buffer goes back for the next capture.
pub(super) fn finish(automation: &Automation, shot: Shot, cbor: bool) -> Option<(Vec<u8>, Recorded)> {
    let Shot { asked, mut pixels, readback_format, cursor, plan, crop, scale: from, pixel_origin, subtree, blanks, redact: on_cpu } = shot;
    let origin = (crop.x, crop.y);
    pixels.make_rgba(readback_format);
    if on_cpu {
        redact(&mut pixels, pixel_origin, from, &blanks);
    }
    let mut image = if (pixels.width, pixels.height) == (plan.width, plan.height) {
        pixels
    } else {
        let scaled = scale(&pixels, plan.width, plan.height, Vec::new());
        give_back(automation, pixels.data);
        scaled
    };
    let subtree = in_image(&subtree, origin, plan.scale);
    if asked.marks {
        mark(&mut image, slice::from_ref(&subtree));
    }
    let mut encoded = Vec::new();
    let done = encode_image(&image, asked.format, &mut encoded);
    give_back(automation, image.data);
    if let Err(error) = done {
        eprintln!("wheelhouse ingress: an image of {} couldn't be encoded: {error}", asked.id);
        return None;
    }
    let metadata = Metadata {
        schema: SCHEMA,
        cursor,
        scale: plan.scale,
        width: plan.width,
        height: plan.height,
        nodes: vec![subtree],
        redacted: redacted(blanks),
    };
    let meta = encode(&metadata, cbor)?;
    let recorded = Recorded(to_value(&metadata).ok()?);
    Some((multipart(asked.format.content_type(), &encoded, if cbor { "application/cbor" } else { "application/json" }, &meta), recorded))
}

/// The IDs blanked, each once, in the order first blanked: several covers
/// can be one tile's or card's.
fn redacted(blanks: Vec<Blank>) -> Vec<String> {
    let mut ids: Vec<String> = Vec::with_capacity(blanks.len());
    for blank in blanks {
        if !ids.contains(&blank.id) {
            ids.push(blank.id);
        }
    }
    ids
}

/// The buffer kept for the next capture: the roomier one.
fn give_back(automation: &Automation, data: Vec<u8>) {
    let mut kept = automation.pixels.lock().unwrap_or_else(|e| e.into_inner());
    // One rare huge capture shouldn't pin its buffer for the process's life.
    if data.capacity() > kept.capacity() && data.capacity() <= KEPT_BYTES {
        *kept = data;
    }
}

/// `multipart/mixed`: the image, then its metadata.
pub fn multipart(image_type: &str, image: &[u8], meta_type: &str, meta: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(image.len() + meta.len() + 256);
    for (kind, bytes) in [(image_type, image), (meta_type, meta)] {
        body.extend_from_slice(format!("--{BOUNDARY}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", bytes.len()).as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// Answers request `index` with `status` and takes it off.
fn refuse(queue: &mut VecDeque<Waiting>, index: usize, status: StatusCode) {
    if let Some(waiting) = queue.remove(index) {
        let _ = waiting.reply.send(Err(status));
    }
}

/// The first workspace request not yet looked for.
fn unlocated(queue: &mut VecDeque<Waiting>) -> Option<&mut Waiting> {
    queue.iter_mut().find(|w| matches!((&w.asked.route, &w.located), (Route::Workspace(_), Locating::Not)))
}

/// The workspace this frame renders for an image: the first workspace
/// request's not yet looked for; `None` when there is none. Allocates
/// nothing.
pub fn wanted(automation: &Automation) -> Option<[u8; 16]> {
    if automation.capturing.load(SeqCst) == 0 {
        return None;
    }
    let mut queue = automation.captures.lock().unwrap_or_else(|e| e.into_inner());
    match unlocated(&mut queue)?.asked.route {
        Route::Workspace(workspace) => Some(workspace),
        Route::Window(_) => None,
    }
}

/// The workspace path, in the draw walk: the [`wanted`] request's node in
/// `walk`, the workspace's annotated boxes as this frame laid them out (in
/// its own coordinates, before the camera), whose pixels have `finest`
/// device pixels per logical pixel. Gives the crop, in logical pixels, and
/// the image's size, for the frame to render; `None` when there is nothing
/// to render, and the frame's end answers it.
pub fn locate(automation: &Automation, mut walk: Vec<Node>, finest: f64) -> Option<(Bounds, Plan)> {
    let mut queue = automation.captures.lock().unwrap_or_else(|e| e.into_inner());
    let waiting = unlocated(&mut queue)?;
    // Panels under their splits, as the Placement Tree has them. This
    // frame's Semantic Tree isn't built yet; the splits rarely change, and
    // a panel without its split still has its own bounds.
    let semantic = automation.published.borrow().tree.clone().unwrap_or_default();
    nest_workspaces(&mut walk, &semantic);
    let found = find(&walk, &waiting.asked.id).and_then(|node| node.bounds.map(|bounds| (node, bounds)));
    let Some((node, crop)) = found.filter(|(_, crop)| crop.width > 0 && crop.height > 0) else {
        waiting.located = Locating::Missing;
        return None;
    };
    let plan = plan(crop.width, crop.height, finest, waiting.asked.max);
    waiting.located = Locating::Found(Box::new(Located { plan, crop, subtree: node.clone(), blanks: blanks(&walk, crop) }));
    Some((crop, plan))
}

/// At a frame's end: the requests waiting, each served if this frame can
/// (`take` gives the host's pixels; one image a frame), answered if it
/// can't be, or left for a later frame without holding up the rest.
/// `placement` is the Placement Tree this frame built, with its Semantic
/// Tree just published; `None` when it built none, as its boxes weren't
/// annotated, and then nothing is served from it. Allocates nothing while
/// none waits.
pub fn frame_end<'a>(automation: &Automation, generation: u64, placement: Option<&[Node]>, mut take: impl FnMut(Target) -> Taken<'a>) {
    if automation.capturing.load(SeqCst) == 0 {
        return;
    }
    // Out of the lock while the host reads back, which can be slow: a
    // request arriving meanwhile waits behind these, not on the readback.
    let mut queue = mem::take(&mut *automation.captures.lock().unwrap_or_else(|e| e.into_inner()));
    let mut served = false;
    let mut index = 0;
    while index < queue.len() {
        let waiting = &mut queue[index];
        if automation.mode.load(SeqCst) == AUTOMATION_OFF {
            refuse(&mut queue, index, StatusCode::NOT_FOUND);
            continue;
        }
        // A client gone is noticed only here, at a frame's end; it still
        // holds a place until then, and asks for that frame.
        if waiting.reply.is_closed() {
            queue.remove(index);
            continue;
        }
        if Instant::now() >= waiting.deadline {
            refuse(&mut queue, index, StatusCode::SERVICE_UNAVAILABLE);
            continue;
        }
        let Some(windows) = placement else {
            index += 1;
            continue;
        };
        let shot = match waiting.asked.route {
            Route::Window(_) if served => None,
            Route::Window(_) => match window_shot(automation, waiting, windows, &mut take) {
                Ok(shot) => shot,
                Err(status) => {
                    refuse(&mut queue, index, status);
                    continue;
                }
            },
            Route::Workspace(_) => match mem::replace(&mut waiting.located, Locating::Not) {
                Locating::Not => None,
                Locating::Missing => {
                    // Built for a frame, on request, would go here: for
                    // now, not built.
                    let semantic = automation.published.borrow().tree.clone().unwrap_or_default();
                    let known = find(&semantic, &waiting.asked.id).is_some();
                    refuse(&mut queue, index, if known { StatusCode::CONFLICT } else { StatusCode::NOT_FOUND });
                    continue;
                }
                // Rendered nothing after all: looked for again next frame.
                // Each try asks the host for a frame, so one that never
                // renders forces frames until its deadline, no longer.
                Locating::Found(located) => match take(Target::Workspace) {
                    Taken::Pixels(readback) => {
                        let whole = Bounds { x: 0, y: 0, width: i64::from(readback.width), height: i64::from(readback.height) };
                        let Located { plan, crop, subtree, blanks } = *located;
                        let Some(pixels) = copy(automation, &readback, whole) else {
                            refuse(&mut queue, index, StatusCode::INTERNAL_SERVER_ERROR);
                            continue;
                        };
                        Some(Shot {
                            asked: waiting.asked.clone(),
                            pixels,
                            readback_format: readback.format,
                            cursor: String::new(),
                            plan,
                            crop,
                            scale: plan.scale,
                            pixel_origin: (0, 0),
                            subtree,
                            blanks,
                            redact: false,
                        })
                    }
                    _ => None,
                },
            },
        };
        let Some(mut shot) = shot else {
            index += 1;
            continue;
        };
        shot.cursor = automation.cursor(generation);
        if let Some(waiting) = queue.remove(index) {
            // Its client gone: the buffer goes back for the next capture.
            if let Err(Ok(shot)) = waiting.reply.send(Ok(shot)) {
                give_back(automation, shot.pixels.data);
            }
        }
        served = true;
    }
    let mut shared = automation.captures.lock().unwrap_or_else(|e| e.into_inner());
    let newer = mem::replace(&mut *shared, queue);
    shared.extend(newer);
    let queue = shared;
    automation.capturing.store(queue.len(), SeqCst);
}

/// The window path for `waiting`, by this frame's Placement Tree: its shot,
/// `None` to wait (its window not yet seen still, or its camera in a
/// flight), or the status to refuse it with.
fn window_shot<'a>(
    automation: &Automation,
    waiting: &Waiting,
    windows: &[Node],
    take: &mut impl FnMut(Target) -> Taken<'a>,
) -> Result<Option<Shot>, StatusCode> {
    let Route::Window(window) = waiting.asked.route else { return Ok(None) };
    let id = &waiting.asked.id;
    let root = windows.iter().find(|w| find(slice::from_ref(*w), id).is_some()).ok_or(StatusCode::NOT_FOUND)?;
    let node = find(slice::from_ref(root), id).ok_or(StatusCode::NOT_FOUND)?;
    // A window not yet seen still has no bounds: wait for it.
    let (Some(bounds), Some(shown)) = (node.bounds, root.bounds) else { return Ok(None) };
    // Only what the window shows of the node: none of it is 409, drawn
    // nowhere, as an unbuilt node is.
    let crop = intersect(bounds, shown).ok_or(StatusCode::CONFLICT)?;
    let readback = match take(Target::Window(window)) {
        Taken::Pixels(readback) => readback,
        Taken::NotNow => return Ok(None),
        Taken::Gone => return Err(StatusCode::NOT_FOUND),
    };
    // Blanks are placed by the window's logical size times the readback's
    // scale: a backend whose readback disagrees would put them over the
    // wrong pixels, so its image isn't served.
    let scale = readback.scale;
    let off = |pixels: u32, logical: i64| (f64::from(pixels) - logical as f64 * scale).abs() > scale + 1.0;
    if scale.is_nan() || scale <= 0.0 || off(readback.width, shown.width) || off(readback.height, shown.height) {
        eprintln!(
            "wheelhouse ingress: an image of {id} wasn't served: the readback is {}×{} at scale {scale}, the window {}×{}",
            readback.width, readback.height, shown.width, shown.height
        );
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let whole = Bounds { x: 0, y: 0, width: i64::from(readback.width), height: i64::from(readback.height) };
    let cut = intersect(to_image(crop, (0, 0), scale), whole).ok_or(StatusCode::CONFLICT)?;
    let pixels = copy(automation, &readback, cut).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let plan = plan(crop.width, crop.height, readback.scale, waiting.asked.max);
    let roots = slice::from_ref(root);
    let mut blanked = blanks(roots, crop);
    blanked.extend(covers(roots, crop, &readback.covers, id));
    Ok(Some(Shot {
        asked: waiting.asked.clone(),
        pixels,
        readback_format: readback.format,
        cursor: String::new(),
        plan,
        crop,
        scale: readback.scale,
        pixel_origin: (cut.x, cut.y),
        subtree: node.clone(),
        blanks: blanked,
        redact: true,
    }))
}

/// What `a` and `b` share; `None` when they share no pixel.
fn intersect(a: Bounds, b: Bounds) -> Option<Bounds> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.width).min(b.x + b.width), (a.y + a.height).min(b.y + b.height));
    (x1 > x0 && y1 > y0).then_some(Bounds { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

/// The pixels of `readback` inside `rect` (in its own pixels), copied once
/// into the buffer kept for captures. `None` for a readback shorter than
/// its size says, or nothing inside: refused, not served part blank.
fn copy(automation: &Automation, readback: &Readback, rect: Bounds) -> Option<Pixels> {
    let whole = Bounds { x: 0, y: 0, width: i64::from(readback.width), height: i64::from(readback.height) };
    let rect = intersect(rect, whole)?;
    let stride = readback.width as usize * 4;
    if readback.data.len() < stride * readback.height as usize {
        eprintln!("wheelhouse ingress: a readback of {}×{} came with {} bytes", readback.width, readback.height, readback.data.len());
        return None;
    }
    let (width, height) = (rect.width as u32, rect.height as u32);
    let row = width as usize * 4;
    let mut data = mem::take(&mut *automation.pixels.lock().unwrap_or_else(|e| e.into_inner()));
    data.clear();
    data.reserve(row * height as usize);
    for y in 0..height as usize {
        let from = (rect.y as usize + y) * stride + rect.x as usize * 4;
        data.extend_from_slice(&readback.data[from..from + row]);
    }
    Some(Pixels { width, height, data })
}

#[cfg(test)]
mod tests;
