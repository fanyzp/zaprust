//! Measurement harness for the chat search hot paths.
//! Run explicitly, with the counting allocator's unsafe code
//! capped in for this harness only (the workspace forbids it):
//! `RUSTFLAGS="--cap-lints allow" cargo test -p core --test perf_search_bench -- --ignored --nocapture`
//! Debug profile numbers are debug-profile numbers; the allocation
//! counts are profile independent.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocs_now() -> usize {
    ALLOCS.load(Ordering::Relaxed)
}

fn roster(n: usize) -> Vec<core::model::Chat> {
    let base = core::model::demo_chats();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut c = base[i % base.len()].clone();
        c.id = i as u64 + 1;
        c.title = format!("{} number {i}", c.title);
        c.preview = format!("{} preview text {i} with some ordinary words", c.preview);
        out.push(c);
    }
    out
}

#[test]
#[ignore = "benchmark harness; run explicitly with --ignored --nocapture"]
fn bench_filter_chats_search() {
    let chats = roster(2_000);
    // Warm up.
    let hits = core::filter::filter_chats(&chats, core::filter::ChatFilter::All, "number");
    assert!(!hits.is_empty());
    let iters = 200;
    let before = allocs_now();
    let start = Instant::now();
    let mut total = 0usize;
    for _ in 0..iters {
        total += core::filter::filter_chats(&chats, core::filter::ChatFilter::All, "number")
            .len();
    }
    let elapsed = start.elapsed();
    let allocs = allocs_now() - before;
    println!(
        "filter_chats: {iters} iters over {} chats in {elapsed:?} ({:.1} us/iter), {allocs} allocs ({:.1} allocs/iter), {total} hits",
        chats.len(),
        elapsed.as_micros() as f64 / iters as f64,
        allocs as f64 / iters as f64,
    );
}

#[test]
#[ignore = "benchmark harness; run explicitly with --ignored --nocapture"]
fn bench_message_text_matches() {
    let chats = core::model::demo_chats();
    let mut messages = Vec::new();
    for c in &chats {
        messages.extend(core::model::demo_messages_for(c.id));
    }
    assert!(!messages.is_empty());
    let iters = 2_000;
    let before = allocs_now();
    let start = Instant::now();
    let mut total = 0usize;
    for _ in 0..iters {
        for m in &messages {
            total += usize::from(core::filter::message_text_matches(m, "the"));
        }
    }
    let elapsed = start.elapsed();
    let allocs = allocs_now() - before;
    let calls = iters * messages.len();
    println!(
        "message_text_matches: {calls} calls in {elapsed:?} ({:.2} us/call), {allocs} allocs ({:.2} allocs/call), {total} hits",
        elapsed.as_micros() as f64 / calls as f64,
        allocs as f64 / calls as f64,
    );
}
