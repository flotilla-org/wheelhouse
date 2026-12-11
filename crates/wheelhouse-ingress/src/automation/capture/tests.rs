use std::{io::Cursor, str, sync::atomic::Ordering::SeqCst, time::Instant};

use axum::http::StatusCode;
use png::Decoder;
use serde_json::{from_slice, to_value};
use tokio::sync::oneshot::{self, error::TryRecvError};
use uuid::Uuid;
use wheelhouse_core::automation::{Bounds, Kind, Node, Placeholder, State};

use crate::automation::image::Cover;

use super::{
    finish, frame_end, locate, queue, wanted, Asked, Format, Metadata, Params, Readback, Route, Shot, Taken, Target, BOUNDARY, MAX_SIDE,
};
use crate::automation::{Automation, Published};
use crate::{AUTOMATION_FULL, AUTOMATION_OFF, READBACK_BGRA8, READBACK_RGBA8};

const WINDOW: &str = "window/01a26286-0118-7346-8498-3f6dbbae3a97";
const WORKSPACE: &str = "workspace/50c1641f-4c80-4f20-8ab6-98de65127107";

extern "C" fn wake() {}

fn automation() -> Automation {
    let automation = Automation::new(wake);
    automation.mode.store(AUTOMATION_FULL, SeqCst);
    automation
}

fn asked(query: &[(&str, &str)]) -> Result<Asked, StatusCode> {
    let get = |key: &str| query.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
    Asked::from_params(Params { id: get("id"), max: get("max"), format: get("format"), marks: get("marks") }).map_err(|(status, _)| status)
}

/// Queues an image of `id`: what it is answered.
fn ask(automation: &Automation, id: &str) -> oneshot::Receiver<Result<Shot, StatusCode>> {
    queue(automation, asked(&[("id", id)]).unwrap()).unwrap()
}

fn node(id: &str, kind: Kind, bounds: Bounds) -> Node {
    let mut node = Node::new(id.to_owned(), kind);
    node.bounds = Some(bounds);
    node.state = vec![State::Visible];
    node
}

fn at(x: i64, y: i64, width: i64, height: i64) -> Bounds {
    Bounds { x, y, width, height }
}

/// A 40×30 window: a card, and a terminal View that is sensitive.
fn window() -> Vec<Node> {
    let mut window = node(WINDOW, Kind::Window, at(0, 0, 40, 30));
    window.children.push(node(&format!("{WINDOW}/card/a"), Kind::Card, at(0, 0, 40, 10)));
    let mut terminal = node(&format!("{WINDOW}/view/u:1"), Kind::View, at(10, 12, 20, 10));
    terminal.state.push(State::Sensitive);
    terminal.props.placeholder = Some(Placeholder { label: String::new(), color: [1, 2, 3, 255] });
    window.children.push(terminal);
    vec![window]
}

/// A BGRA readback of a 40×30 window at scale 2: pixel (x, y) is
/// (x, y, 200) in RGBA.
fn readback() -> Vec<u8> {
    (0..60_u8).flat_map(|y| (0..80_u8).flat_map(move |x| [200, y, x, 255])).collect()
}

fn decode(body: &[u8]) -> ((u32, u32, Vec<u8>), Metadata) {
    let delimiter = format!("--{BOUNDARY}\r\n");
    let mut parts = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.windows(delimiter.len()).position(|w| w == delimiter.as_bytes()) {
        rest = &rest[start + delimiter.len()..];
        let head_end = rest.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = str::from_utf8(&rest[..head_end]).unwrap();
        let length: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
        let kind = head.lines().find_map(|l| l.strip_prefix("Content-Type: ")).unwrap().to_owned();
        parts.push((kind, rest[head_end + 4..head_end + 4 + length].to_vec()));
        rest = &rest[head_end + 4 + length..];
    }
    assert!(rest.ends_with(format!("--{BOUNDARY}--\r\n").as_bytes()));
    assert_eq!(parts.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["image/png", "application/json"]);
    let mut reader = Decoder::new(Cursor::new(&parts[0].1)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    ((info.width, info.height, pixels), from_slice(&parts[1].1).unwrap())
}

#[test]
fn a_request_is_its_id_and_options_or_refused() {
    assert_eq!(Route::of(WINDOW), Some(Route::Window(*Uuid::parse_str(&WINDOW[7..]).unwrap().as_bytes())));
    assert!(matches!(Route::of(&format!("{WORKSPACE}/panel/1")), Some(Route::Workspace(_))));
    assert_eq!(Route::of("tile/x"), None);
    let a = asked(&[("id", WORKSPACE), ("max", "100"), ("format", "webp"), ("marks", "1")]).unwrap();
    assert_eq!((a.max, a.format, a.marks), (100, Format::Webp, true));
    assert_eq!(asked(&[("id", WORKSPACE), ("max", "999999")]).unwrap().max, MAX_SIDE);
    for bad in [
        &[][..],
        &[("id", "")],
        &[("id", WORKSPACE), ("max", "0")],
        &[("id", WORKSPACE), ("format", "gif")],
        &[("id", WORKSPACE), ("marks", "yes")],
    ] {
        assert_eq!(asked(bad).err(), Some(StatusCode::BAD_REQUEST), "{bad:?}");
    }
    assert_eq!(asked(&[("id", "nothing")]).err(), Some(StatusCode::NOT_FOUND));
}

// The window path: the node's crop of the window's readback, at the
// readback's scale, its sensitive rect filled and listed, the rest as read.
#[test]
fn a_windows_node_is_cropped_from_its_readback_and_blanked() {
    let automation = automation();
    let placement = window();
    let data = readback();
    assert!(!automation.read_pending());
    let mut answer = ask(&automation, WINDOW);
    // Queued, it asks for frames, so an idle window builds one; while the
    // camera flies the host has nothing: it waits, and still asks.
    assert!(automation.read_pending());
    frame_end(&automation, 1, Some(&placement), |_| Taken::NotNow);
    assert!(matches!(answer.try_recv(), Err(TryRecvError::Empty)));
    assert!(automation.read_pending());
    let mut asked_for = None;
    frame_end(&automation, 2, Some(&placement), |target| {
        asked_for = Some(target);
        Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers: Vec::new() })
    });
    assert!(matches!(asked_for, Some(Target::Window(_))));
    assert!(!automation.read_pending());
    let shot = answer.try_recv().unwrap().unwrap();
    let (body, recorded) = finish(&automation, shot, false).unwrap();
    let ((width, height, pixels), meta) = decode(&body);
    assert_eq!((width, height, meta.width, meta.height, meta.scale), (80, 60, 80, 60, 2.0));
    assert!(meta.cursor.ends_with(":2"));
    assert_eq!(meta.redacted, [format!("{WINDOW}/view/u:1")]);
    assert_eq!(meta.nodes[0].children[1].bounds, Some(at(20, 24, 40, 20)));
    assert_eq!(recorded.0, to_value(&meta).unwrap());
    for y in 0..60_u32 {
        for x in 0..80_u32 {
            let i = ((y * 80 + x) * 4) as usize;
            // The terminal and a logical pixel round it, as its bounds
            // were rounded to the nearest.
            let blanked = (18..62).contains(&x) && (22..46).contains(&y);
            let want = if blanked { [1, 2, 3, 255] } else { [x as u8, y as u8, 200, 255] };
            assert_eq!(pixels[i..i + 4], want, "({x},{y})");
        }
    }
    // A card's image: only its rows, scaled down to max; the preview drawn
    // in it, which no node places, blanked under the card's ID, once for
    // its two rects, and one outside the card not at all.
    let mut answer = queue(&automation, asked(&[("id", &format!("{WINDOW}/card/a")), ("max", "20")]).unwrap()).unwrap();
    let preview = |bounds| Cover { bounds, placeholder: Placeholder { label: String::new(), color: [4, 5, 6, 255] } };
    frame_end(&automation, 2, Some(&placement), |_| {
        let covers = vec![preview(at(2, 2, 6, 6)), preview(at(9, 2, 6, 6)), preview(at(2, 20, 6, 6))];
        Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers })
    });
    let ((width, height, pixels), meta) = decode(&finish(&automation, answer.try_recv().unwrap().unwrap(), false).unwrap().0);
    assert_eq!((width, height, meta.scale), (20, 5, 0.5));
    assert_eq!(meta.redacted, [format!("{WINDOW}/card/a")]);
    // Scaled by half, the cover's middle pixel is all placeholder.
    let i = (2 * 20 + 2) * 4;
    assert_eq!(pixels[i..i + 4], [4, 5, 6, 255]);
}

// Asked for what can't be served: refused, and the queue goes on.
#[test]
fn what_cant_be_served_is_refused() {
    let automation = automation();
    let placement = window();
    let mut gone = ask(&automation, &format!("{WINDOW}/card/none"));
    frame_end(&automation, 1, Some(&placement), |_| unreachable!());
    assert_eq!(gone.try_recv().unwrap().err(), Some(StatusCode::NOT_FOUND));
    let mut closed = ask(&automation, WINDOW);
    frame_end(&automation, 1, Some(&placement), |_| Taken::Gone);
    assert_eq!(closed.try_recv().unwrap().err(), Some(StatusCode::NOT_FOUND));
    // A readback whose size isn't the window's at its scale would put the
    // blanks over the wrong pixels; one shorter than its size is cut. Both
    // are refused, not served.
    let data = readback();
    for (width, height, bytes) in [(40, 30, &data[..40 * 30 * 4]), (80, 60, &data[..80 * 59 * 4])] {
        let mut bad = ask(&automation, WINDOW);
        frame_end(&automation, 1, Some(&placement), |_| {
            Taken::Pixels(Readback { width, height, format: READBACK_BGRA8, data: bytes, scale: 2.0, covers: Vec::new() })
        });
        assert_eq!(bad.try_recv().unwrap().err(), Some(StatusCode::INTERNAL_SERVER_ERROR), "{width}×{height}");
    }
    let mut late = ask(&automation, WINDOW);
    automation.captures.lock().unwrap()[0].deadline = Instant::now();
    frame_end(&automation, 1, Some(&placement), |_| unreachable!());
    assert_eq!(late.try_recv().unwrap().err(), Some(StatusCode::SERVICE_UNAVAILABLE));
    let mut off = ask(&automation, WINDOW);
    automation.mode.store(AUTOMATION_OFF, SeqCst);
    frame_end(&automation, 1, Some(&placement), |_| unreachable!());
    assert_eq!(off.try_recv().unwrap().err(), Some(StatusCode::NOT_FOUND));
    assert_eq!(automation.capturing.load(SeqCst), 0);
}

// The workspace path: found in the workspace's own walk, rendered at the
// plan's size, the whole render its image; a View not built is 409, a node
// no tree has 404.
#[test]
fn a_workspaces_node_is_located_in_its_walk_and_rendered() {
    let automation = automation();
    let mut workspace = node(WORKSPACE, Kind::Workspace, at(0, 0, 900, 600));
    let mut view = node(&format!("{WORKSPACE}/view/u:1"), Kind::View, at(100, 50, 400, 200));
    view.state.push(State::Sensitive);
    workspace.children.push(view);
    let mut semantic = Node::new(WORKSPACE.to_owned(), Kind::Workspace);
    semantic.children.push(Node::new(format!("{WORKSPACE}/view/u:2"), Kind::View));
    automation.published.send_replace(Published { tree: Some(vec![semantic].into()), ..Published::default() }.into());

    let mut answer = ask(&automation, &format!("{WORKSPACE}/view/u:1"));
    assert!(wanted(&automation).is_some());
    let (crop, plan) = locate(&automation, vec![workspace.clone()], 1.0).unwrap();
    assert_eq!((crop, plan.width, plan.height), (at(100, 50, 400, 200), 400, 200));
    assert_eq!(wanted(&automation), None, "located: rendered this frame");
    let data = vec![9; 400 * 200 * 4];
    // A frame that built no trees serves nothing.
    frame_end(&automation, 3, None, |_| unreachable!());
    assert!(matches!(answer.try_recv(), Err(TryRecvError::Empty)));
    frame_end(&automation, 3, Some(&[]), |target| {
        assert_eq!(target, Target::Workspace);
        Taken::Pixels(Readback { width: 400, height: 200, format: READBACK_RGBA8, data: &data, scale: 1.0, covers: Vec::new() })
    });
    let ((width, height, pixels), meta) = decode(&finish(&automation, answer.try_recv().unwrap().unwrap(), false).unwrap().0);
    assert_eq!((width, height), (400, 200));
    // Never drawn, so nothing to fill: listed, the pixels as rendered.
    assert_eq!(meta.redacted, [format!("{WORKSPACE}/view/u:1")]);
    assert!(pixels.iter().all(|&b| b == 9));
    assert_eq!(meta.nodes[0].bounds, Some(at(0, 0, 400, 200)));

    // Not in the walk: answered at the frame's end, by the Semantic Tree
    // that frame built.
    let mut unbuilt = ask(&automation, &format!("{WORKSPACE}/view/u:2"));
    assert_eq!(locate(&automation, vec![workspace.clone()], 1.0), None);
    assert!(matches!(unbuilt.try_recv(), Err(TryRecvError::Empty)));
    frame_end(&automation, 4, Some(&[]), |_| unreachable!());
    assert_eq!(unbuilt.try_recv().unwrap().err(), Some(StatusCode::CONFLICT));
    let mut unknown = ask(&automation, &format!("{WORKSPACE}/view/u:9"));
    assert_eq!(locate(&automation, vec![workspace], 1.0), None);
    frame_end(&automation, 4, Some(&[]), |_| unreachable!());
    assert_eq!(unknown.try_recv().unwrap().err(), Some(StatusCode::NOT_FOUND));
    assert_eq!(automation.capturing.load(SeqCst), 0);
}

// The host's readback can be slow: a request arriving while it runs is
// queued at once, not held up on it, and waits behind the others.
#[test]
fn a_request_can_be_queued_while_the_host_reads_back() {
    let automation = automation();
    let placement = window();
    let data = readback();
    let mut first = ask(&automation, WINDOW);
    let mut second = None;
    frame_end(&automation, 1, Some(&placement), |_| {
        second = Some(ask(&automation, WINDOW));
        Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers: Vec::new() })
    });
    assert!(first.try_recv().unwrap().is_ok());
    let mut second = second.unwrap();
    assert!(matches!(second.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(automation.capturing.load(SeqCst), 1);
    frame_end(&automation, 2, Some(&placement), |_| {
        Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers: Vec::new() })
    });
    assert!(second.try_recv().unwrap().is_ok());
}

// A request that can't be served yet, its window's camera in a flight,
// doesn't hold up those behind it; one image is served a frame.
#[test]
fn a_request_waiting_holds_up_no_other() {
    let automation = automation();
    let mut placement = window();
    let mut other = node("window/01a26286-0118-7346-8498-3f6dbbae3a98", Kind::Window, at(0, 0, 40, 30));
    other.children.clear();
    placement.push(other);
    let data = readback();
    let mut flying = ask(&automation, WINDOW);
    let mut still = ask(&automation, "window/01a26286-0118-7346-8498-3f6dbbae3a98");
    let mut later = ask(&automation, "window/01a26286-0118-7346-8498-3f6dbbae3a98");
    let first = Uuid::parse_str(&WINDOW[7..]).unwrap().into_bytes();
    let pixels = |target| match target {
        Target::Window(w) if w == first => Taken::NotNow,
        _ => Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers: Vec::new() }),
    };
    frame_end(&automation, 1, Some(&placement), pixels);
    assert!(matches!(flying.try_recv(), Err(TryRecvError::Empty)));
    assert!(still.try_recv().unwrap().is_ok());
    assert!(matches!(later.try_recv(), Err(TryRecvError::Empty)), "one image a frame");
    frame_end(&automation, 2, Some(&placement), pixels);
    assert!(later.try_recv().unwrap().is_ok());
    assert!(matches!(flying.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(automation.capturing.load(SeqCst), 1);
}

// A window node partly outside its window: only what the window shows.
#[test]
fn a_node_is_cropped_to_its_window() {
    let automation = automation();
    let mut placement = window();
    placement[0].children.push(node(&format!("{WINDOW}/card/wide"), Kind::Card, at(30, 20, 100, 100)));
    placement[0].children.push(node(&format!("{WINDOW}/card/off"), Kind::Card, at(50, 50, 10, 10)));
    let data = readback();
    let take = |_| Taken::Pixels(Readback { width: 80, height: 60, format: READBACK_BGRA8, data: &data, scale: 2.0, covers: Vec::new() });
    let mut wide = ask(&automation, &format!("{WINDOW}/card/wide"));
    frame_end(&automation, 1, Some(&placement), take);
    let ((width, height, _), meta) = decode(&finish(&automation, wide.try_recv().unwrap().unwrap(), false).unwrap().0);
    assert_eq!((width, height, meta.width, meta.height), (20, 20, 20, 20));
    let mut off = ask(&automation, &format!("{WINDOW}/card/off"));
    frame_end(&automation, 1, Some(&placement), take);
    assert_eq!(off.try_recv().unwrap().err(), Some(StatusCode::CONFLICT));
}
