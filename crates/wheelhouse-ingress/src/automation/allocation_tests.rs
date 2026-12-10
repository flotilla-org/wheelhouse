//! The frame path's allocations (#564, "Allocation"): an idle frame
//! allocates nothing in Rust, and a changed frame's allocations don't grow
//! with the frame count. Counted by this test binary's global allocator,
//! on the measuring thread only, so tests running beside it don't count.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use super::*;
use crate::{AutomationIdParts, PlacementNode, Text, View, AUTOMATION_OWNER_WORKSPACE, PLACEMENT_ROOT, PLACEMENT_VISIBLE};

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        System.realloc(ptr, layout, size)
    }
}

fn count() {
    // At a thread's teardown the counters may be gone: nothing to count.
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            let _ = COUNT.try_with(|n| n.set(n.get() + 1));
        }
    });
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How many allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> u64 {
    COUNT.with(|n| n.set(0));
    COUNTING.with(|on| on.set(true));
    f();
    COUNTING.with(|on| on.set(false));
    COUNT.with(Cell::get)
}

fn text(s: &str) -> Text {
    Text { data: s.as_ptr(), len: s.len() }
}

/// A UI's frame as the C side gives it: `windows` windows, each with
/// `panels` panels of a workspace's, the first at `x`, its records on the
/// stack as an arena would hold them, handed over by the FFI call.
fn walk(out: &mut Build, windows: u8, panels: usize, x: f32) {
    let none = || text("");
    for w in 0..windows {
        // The records stand in for the UI's frame arena: not counted.
        let counting = COUNTING.with(|on| on.replace(false));
        let mut records = Vec::with_capacity(panels + 1);
        let parts = |owner, number| AutomationIdParts {
            view: View { owner, id: [w + 1; 16], key: none(), previous: 0 },
            number,
            row: none(),
            other: [0; 16],
        };
        let record = |kind, id, parent, x0: f32| PlacementNode {
            kind,
            id,
            name: text("name"),
            parent,
            x0,
            y0: 0.0,
            x1: x0 + 10.0,
            y1: 10.0,
            state: PLACEMENT_VISIBLE,
            props: std::ptr::null(),
        };
        records.push(record(placement::PLACEMENT_WINDOW, parts(0, 0), PLACEMENT_ROOT, 0.0));
        for p in 0..panels {
            records.push(record(placement::PLACEMENT_PANEL, parts(AUTOMATION_OWNER_WORKSPACE, p as u64), 0, x + p as f32 * 10.0));
        }
        COUNTING.with(|on| on.set(counting));
        unsafe { crate::wheelhouse_ingress_automation_placement(out, records.as_ptr(), records.len(), 1) };
        COUNTING.with(|on| on.set(false));
        drop(records);
        COUNTING.with(|on| on.set(counting));
    }
}

fn automation(streams: usize, placement: usize) -> Automation {
    extern "C" fn wake() {}
    let automation = Automation::new(wake);
    automation.streams.store(streams, SeqCst);
    automation.placement.store(placement, SeqCst);
    automation
}

// With no client asking, a frame's end does nothing: the UI isn't asked to
// build, and nothing is allocated.
#[test]
fn a_frame_nobody_asked_for_allocates_nothing() {
    let automation = automation(0, 0);
    let mut generation = Generation::default();
    let mut built = false;
    let n = allocations(|| {
        for _ in 0..100 {
            frame_end(&automation, &mut generation, AUTOMATION_FULL, false, |_, _| {
                built = true;
                true
            });
        }
    });
    assert!(!built, "built with nobody asking");
    assert_eq!(n, 0);
}

// With a stream open for the Placement Tree and nothing changing, a frame
// allocates nothing once its buffers have their room: the walk's records
// are copied into the reused buffer and compared, and no node, ID or event
// is made. Three windows of 40 panels each.
#[test]
fn an_unchanged_placement_frame_allocates_nothing() {
    let automation = automation(1, 1);
    let mut generation = Generation::default();
    let frame = |generation: &mut Generation| {
        frame_end(&automation, generation, AUTOMATION_FULL, false, |_, out| {
            walk(out, 3, 40, 0.0);
            true
        })
    };
    // Warming up: the first frames publish and size the buffers.
    allocations(|| (0..3).for_each(|_| frame(&mut generation)));
    let before = generation.generation;
    let n = allocations(|| (0..100).for_each(|_| frame(&mut generation)));
    eprintln!("allocations over 100 unchanged placement frames: {n}");
    assert_eq!(generation.generation, before, "the generation moved without a change");
    assert_eq!(n, 0);
}

// A frame whose placement changed builds the tree again, but what it
// allocates doesn't grow with the frames before it: frame 200 allocates no
// more than frame 10. Every frame moves the panels.
#[test]
fn a_changed_frame_allocates_no_more_as_frames_go_by() {
    let automation = automation(1, 1);
    let mut generation = Generation::default();
    let mut counts = Vec::new();
    for f in 0..200 {
        let n = allocations(|| {
            frame_end(&automation, &mut generation, AUTOMATION_FULL, false, |_, out| {
                walk(out, 3, 40, (f % 7) as f32);
                true
            })
        });
        counts.push(n);
    }
    eprintln!("allocations of changed placement frames 10 and 200: {} and {}", counts[9], counts[199]);
    assert!(counts[199] <= counts[9], "{counts:?}");
}
