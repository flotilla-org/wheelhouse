use std::io::Cursor;

use hegel::generators as gs;
use hegel::TestCase;
use image_webp::WebPDecoder;
use png::Decoder;
use wheelhouse_core::automation::{Bounds, Kind, Node, Placeholder, State};

use super::{blanks, covers, encode, plan, redact, scale, to_image, Blank, Cover, Format, Pixels, MAX_SIDE};

/// `bounds` in an image back in logical pixels: the inverse of `to_image`.
fn to_logical(bounds: Bounds, origin: (i64, i64), scale: f64) -> Bounds {
    let back = |v: i64, o: i64| (v as f64 / scale).round() as i64 + o;
    let (x0, y0) = (back(bounds.x, origin.0), back(bounds.y, origin.1));
    let (x1, y1) = (back(bounds.x + bounds.width, origin.0), back(bounds.y + bounds.height, origin.1));
    Bounds { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
}

fn bounds(tc: &TestCase, within: i64) -> Bounds {
    let x = tc.draw(gs::integers::<i64>().min_value(-within).max_value(within));
    let y = tc.draw(gs::integers::<i64>().min_value(-within).max_value(within));
    let width = tc.draw(gs::integers::<i64>().min_value(0).max_value(within));
    let height = tc.draw(gs::integers::<i64>().min_value(0).max_value(within));
    Bounds { x, y, width, height }
}

#[hegel::test(test_cases = 500)]
fn a_plan_keeps_the_aspect_within_max_and_never_finer_than_its_source(tc: TestCase) {
    let width = tc.draw(gs::integers::<i64>().min_value(1).max_value(20_000));
    let height = tc.draw(gs::integers::<i64>().min_value(1).max_value(20_000));
    let finest = f64::from(tc.draw(gs::integers::<u8>().min_value(1).max_value(4)));
    let max = tc.draw(gs::integers::<u32>().min_value(1).max_value(MAX_SIDE * 2));
    let p = plan(width, height, finest, max);
    let max = max.min(MAX_SIDE);
    assert!(p.width.max(p.height) <= max && p.width >= 1 && p.height >= 1, "{p:?}");
    assert!(p.scale <= finest);
    // Unless the source runs out of pixels first, the longer side is max.
    if p.scale < finest {
        assert_eq!(p.width.max(p.height), max, "{p:?}");
    }
    // Each side is its logical length at the scale, to a pixel.
    for (side, logical) in [(p.width, width), (p.height, height)] {
        assert!((f64::from(side) - logical as f64 * p.scale).abs() <= 1.0 || side == 1, "{p:?}");
    }
}

#[hegel::test(test_cases = 500)]
fn bounds_map_into_an_image_and_back(tc: TestCase) {
    let b = bounds(&tc, 10_000);
    let origin = (
        tc.draw(gs::integers::<i64>().min_value(-10_000).max_value(10_000)),
        tc.draw(gs::integers::<i64>().min_value(-10_000).max_value(10_000)),
    );
    // Downscaled, each image pixel spans 1/scale logical ones: back to within
    // that.
    let scale = f64::from(tc.draw(gs::integers::<u32>().min_value(1).max_value(400))) / 100.0;
    let image = to_image(b, origin, scale);
    let back = to_logical(image, origin, scale);
    let slack = (1.0 / scale).ceil() as i64;
    for (a, z) in [(back.x, b.x), (back.y, b.y), (back.x + back.width, b.x + b.width), (back.y + back.height, b.y + b.height)] {
        assert!((a - z).abs() <= slack, "{b:?} -> {image:?} -> {back:?}");
    }
    // At a whole scale up, exactly.
    let whole = f64::from(tc.draw(gs::integers::<u8>().min_value(1).max_value(3)));
    assert_eq!(to_logical(to_image(b, origin, whole), origin, whole), b);
    // The origin is the image's top left.
    assert_eq!(to_image(Bounds { x: origin.0, y: origin.1, width: 0, height: 0 }, origin, scale).x, 0);
}

fn sensitive(id: &str, bounds: Bounds, color: [u8; 4]) -> Node {
    let mut node = Node::new(id.to_owned(), Kind::View);
    node.bounds = Some(bounds);
    node.state = vec![State::Visible, State::Sensitive];
    node.props.placeholder = Some(Placeholder { label: "terminal · ~/dev · 80×24".into(), color });
    node
}

// Encoding appends: what the buffer held stays, the image after it.
#[test]
fn encoding_appends_to_its_buffer() {
    let pixels = Pixels { width: 2, height: 1, data: vec![1, 2, 3, 255, 4, 5, 6, 255] };
    for (format, magic) in [(Format::Png, &b"\x89PNG"[..]), (Format::Webp, &b"RIFF"[..])] {
        let mut out = b"kept".to_vec();
        encode(&pixels, format, &mut out).unwrap();
        assert_eq!(&out[..4], b"kept");
        assert_eq!(&out[4..8], magic);
    }
}

// A sensitive node with no bounds could be drawn anywhere: it blanks the
// whole crop, and is listed.
#[test]
fn a_sensitive_node_with_no_bounds_blanks_the_whole_crop() {
    let mut window = Node::new("window/w".into(), Kind::Window);
    window.bounds = Some(Bounds { x: 0, y: 0, width: 40, height: 30 });
    let mut lost = sensitive("window/w/view/x", Bounds::default(), [9, 9, 9, 255]);
    lost.bounds = None;
    window.children.push(lost);
    let crop = Bounds { x: 10, y: 5, width: 20, height: 10 };
    let found = blanks(&[window], crop);
    assert_eq!(found.iter().map(|b| (b.id.as_str(), b.bounds)).collect::<Vec<_>>(), [("window/w/view/x", crop)]);
}

// At any scale, whole or not, and wherever the crop was cut: every pixel
// any of a sensitive rect falls in is blanked, so no sliver of it shows.
#[hegel::test(test_cases = 300)]
fn redaction_fills_every_sensitive_rect_and_nothing_else(tc: TestCase) {
    let (width, height) =
        (tc.draw(gs::integers::<u32>().min_value(1).max_value(64)), tc.draw(gs::integers::<u32>().min_value(1).max_value(64)));
    // Where the pixels were cut from the readback, in its pixels: at a
    // fractional scale, not on a logical pixel's edge.
    let origin = (tc.draw(gs::integers::<i64>().min_value(-20).max_value(20)), tc.draw(gs::integers::<i64>().min_value(-20).max_value(20)));
    // The scale in quarters, so overlap is exact integer arithmetic.
    let quarters = tc.draw(gs::integers::<i64>().min_value(1).max_value(12));
    let scale = quarters as f64 / 4.0;
    // The logical pixels the cut shows any of.
    let (x0, y0) = ((origin.0 * 4).div_euclid(quarters), (origin.1 * 4).div_euclid(quarters));
    let (x1, y1) =
        (-((-(origin.0 + i64::from(width)) * 4).div_euclid(quarters)), -((-(origin.1 + i64::from(height)) * 4).div_euclid(quarters)));
    let crop = Bounds { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
    // A window whose children are sensitive or not, nested or not.
    let mut window = Node::new("window/w".into(), Kind::Window);
    window.bounds = Some(Bounds { x: -100, y: -100, width: 300, height: 300 });
    let count = tc.draw(gs::integers::<usize>().max_value(5));
    for i in 0..count {
        let b = bounds(&tc, 60);
        let mut node = if tc.draw(gs::booleans()) {
            sensitive(&format!("window/w/view/{i}"), b, [10, 20, 30, tc.draw(gs::integers::<u8>())])
        } else {
            let mut n = Node::new(format!("window/w/card/{i}"), Kind::Card);
            n.bounds = Some(b);
            n
        };
        if tc.draw(gs::booleans()) {
            node.children.push(sensitive(&format!("window/w/view/{i}x"), bounds(&tc, 60), [200, 210, 220, 255]));
        }
        window.children.push(node);
    }
    let nodes = [window];
    // The source: every pixel distinct from any placeholder colour or ink.
    let source: Vec<u8> = (0..width * height).flat_map(|i| [1, (i % 251) as u8, 99, 77]).collect();
    let mut pixels = Pixels { width, height, data: source.clone() };
    let found: Vec<Blank> = blanks(&nodes, crop);
    redact(&mut pixels, origin, scale, &found);

    let shows = |b: Bounds| {
        b.width > 0
            && b.height > 0
            && b.x < crop.x + crop.width
            && crop.x < b.x + b.width
            && b.y < crop.y + crop.height
            && crop.y < b.y + b.height
    };
    let expected: Vec<&str> = nodes
        .iter()
        .flat_map(Node::preorder)
        .filter(|n| {
            n.state.contains(&State::Sensitive)
                && n.bounds
                    .is_some_and(|b| shows(Bounds { x: b.x - 1, y: b.y - 1, width: b.width.max(0) + 2, height: b.height.max(0) + 2 }))
        })
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(found.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), expected);
    let inks = [[0x20, 0x20, 0x20, 0xff], [0xe0, 0xe0, 0xe0, 0xff]];
    for y in 0..height {
        for x in 0..width {
            // Pixel x spans logical [4(origin + x), 4(origin + x + 1)) / quarters.
            let spans = |p: u32, o: i64, start: i64, length: i64| {
                let p = i64::from(p);
                4 * (o + p) < quarters * (start + length) && quarters * start < 4 * (o + p + 1)
            };
            let inside = |b: Bounds| b.width > 0 && b.height > 0 && spans(x, origin.0, b.x, b.width) && spans(y, origin.1, b.y, b.height);
            let now = pixels.get(x, y);
            let i = ((y * width + x) * 4) as usize;
            match found.iter().rev().find(|b| inside(b.bounds)) {
                // The last drawn of those over it: its colour, opaque, or ink.
                Some(top) => {
                    let mut color = top.placeholder.color;
                    color[3] = 255;
                    assert!(now == color || inks.contains(&now), "({x},{y}) is {now:?}");
                }
                None => assert_eq!(&now[..], &source[i..i + 4], "({x},{y}) changed outside every rect"),
            }
        }
    }
}

#[hegel::test(test_cases = 100)]
fn the_encodings_round_trip(tc: TestCase) {
    let (width, height) =
        (tc.draw(gs::integers::<u32>().min_value(1).max_value(40)), tc.draw(gs::integers::<u32>().min_value(1).max_value(40)));
    let data: Vec<u8> = (0..width * height * 4).map(|_| tc.draw(gs::integers::<u8>())).collect();
    let pixels = Pixels { width, height, data };

    let mut out = Vec::new();
    encode(&pixels, Format::Png, &mut out).unwrap();
    let mut reader = Decoder::new(Cursor::new(&out)).read_info().unwrap();
    let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut decoded).unwrap();
    assert_eq!((info.width, info.height, &decoded[..info.buffer_size()]), (width, height, &pixels.data[..]));

    out.clear();
    encode(&pixels, Format::Webp, &mut out).unwrap();
    let mut decoder = WebPDecoder::new(Cursor::new(&out)).unwrap();
    assert_eq!(decoder.dimensions(), (width, height));
    let mut decoded = vec![0; decoder.output_buffer_size().unwrap()];
    decoder.read_image(&mut decoded).unwrap();
    // Lossless, but a fully transparent pixel's colour is not kept.
    for (a, b) in decoded.as_chunks::<4>().0.iter().zip(pixels.data.as_chunks::<4>().0) {
        assert_eq!(a[3], b[3]);
        if b[3] != 0 {
            assert_eq!(a, b);
        }
    }
}

#[hegel::test(test_cases = 100)]
fn scaling_averages_a_flat_image_to_itself(tc: TestCase) {
    let (width, height) =
        (tc.draw(gs::integers::<u32>().min_value(1).max_value(50)), tc.draw(gs::integers::<u32>().min_value(1).max_value(50)));
    let (to_w, to_h) =
        (tc.draw(gs::integers::<u32>().min_value(1).max_value(width)), tc.draw(gs::integers::<u32>().min_value(1).max_value(height)));
    let color = [tc.draw(gs::integers::<u8>()), 7, 200, 255];
    let src = Pixels::filled(width, height, color, Vec::new());
    let out = scale(&src, to_w, to_h, Vec::new());
    assert_eq!((out.width, out.height), (to_w, to_h));
    assert!(out.data.as_chunks::<4>().0.iter().all(|p| *p == color));
}

// Content no node places is blanked under the deepest node holding its
// centre, else the fallback; one the image doesn't show isn't.
#[test]
fn covers_are_blanked_under_the_node_holding_them() {
    let at = |x, y, width, height| Bounds { x, y, width, height };
    let mut window = Node::new("window/w".into(), Kind::Window);
    window.bounds = Some(at(0, 0, 100, 100));
    let mut tile = Node::new("window/w/tile/a".into(), Kind::Tile);
    tile.bounds = Some(at(10, 10, 40, 40));
    tile.name = Some("Automated".into());
    window.children.push(tile);
    let placeholder = Placeholder { label: "workspace preview".into(), color: [1, 2, 3, 255] };
    let cover = |bounds| Cover { bounds, placeholder: placeholder.clone() };
    let found =
        covers(&[window], at(0, 0, 60, 60), &[cover(at(12, 12, 30, 30)), cover(at(55, 55, 10, 10)), cover(at(70, 70, 5, 5))], "window/w");
    let ids: Vec<&str> = found.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["window/w/tile/a", "window/w"]);
    assert_eq!(
        (found[0].placeholder.label.as_str(), found[1].placeholder.label.as_str()),
        ("workspace preview · Automated", "workspace preview")
    );
    assert_eq!(covers(&[], at(0, 0, 60, 60), &[cover(at(1, 1, 2, 2))], "card/x")[0].id, "card/x");
}
