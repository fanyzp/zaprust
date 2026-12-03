//! Measurement harness for the chat search hot paths.
//! Run explicitly, with the counting allocator's unsafe code
//! capped in for this harness only (the workspace forbids it).
//! The allocator is gated on the perf-bench feature AND the
//! custom cfg whatsheaven_perf_bench, which only the documented
//! invocation below sets. That keeps the harness inert under
//! CI's --all-features clippy run, which must never compile
//! the forbidden unsafe code.
//! The allocation counter is process-global, so the two benches
//! must never run concurrently: run each bench in its own
//! process invocation, naming exactly one test, like this:
//! `RUSTFLAGS="--cap-lints allow --cfg whatsheaven_perf_bench" cargo test -p core --features perf-bench --test perf_search_bench -- --ignored --nocapture --exact bench_filter_chats_search`
//! (or pass `--test-threads=1` when running both). Numbers
//! gathered any other way mix both benches' allocations into
//! each delta and are not trustworthy.
//! Without the feature and the cfg the harness still compiles
//! and runs, but reports zero allocations (the counting
//! allocator is unsafe code the workspace forbids in normal
//! builds).
//! Debug profile numbers are debug-profile numbers; the allocation
//! counts are profile independent.
//! Corrected isolated measurements (folk-upstash-31, debug
//! profile, one bench per process, Dec 2026): filter_chats over
//! 2,000 chats went from 1,726.0 allocs/iter on the base code to
//! 12.0 allocs/iter with the search fix, while debug wall-clock
//! rose from about 920 to about 1,860 us/iter: the win is
//! allocations, not debug wall-clock. message_text_matches went
//! from 1.89 to 1.00 allocs/call, at 0.81 vs 1.41 us/call.
//! Release profile measurements (same venue and protocol,
//! Dec 2026): filter_chats went from 86.2 and 86.1 us/iter on
//! the base code to 66.2 and 66.5 us/iter with the search fix
//! (about 23 percent faster), at the same 1,726.0 to 12.0
//! allocs/iter. message_text_matches went from 0.077 and 0.080
//! us/call on the base code to 0.054 and 0.054 us/call with the
//! fix (about 31 percent faster), at 1.89 to 1.00 allocs/call.
//! Hit counts were unchanged at 342,800 and 80,000. The debug
//! wall-clock regression does not carry over to release, so no
//! further optimization of the search scan was needed.

#![cfg_attr(
    not(all(feature = "perf-bench", whatsheaven_perf_bench)),
    allow(unused_imports, dead_code)
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[cfg(all(feature = "perf-bench", whatsheaven_perf_bench))]
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

#[cfg(all(feature = "perf-bench", whatsheaven_perf_bench))]
struct Counting;

#[cfg(all(feature = "perf-bench", whatsheaven_perf_bench))]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[cfg(all(feature = "perf-bench", whatsheaven_perf_bench))]
#[global_allocator]
static GLOBAL: Counting = Counting;

#[cfg(all(feature = "perf-bench", whatsheaven_perf_bench))]
fn allocs_now() -> usize {
    ALLOCS.load(Ordering::Relaxed)
}

#[cfg(not(all(feature = "perf-bench", whatsheaven_perf_bench)))]
fn allocs_now() -> usize {
    0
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
        total += core::filter::filter_chats(&chats, core::filter::ChatFilter::All, "number").len();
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
