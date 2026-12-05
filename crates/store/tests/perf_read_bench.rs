//! Read-side benchmark for the `mmap_size` A/B in PRO-PERF Stage 1(b).
//!
//! Builds (once) a 100,000 message archive spread over 50 chats
//! with the same synthetic mix shape as the drain bench, then
//! reopens the store and measures a cold-page-cache read workload:
//! paging backwards through random chats with `messages_before`
//! and full chat loads with `messages`. The archive file is kept
//! between runs (keyed by directory and size) so the A/B variants
//! read the exact same bytes; delete the file to force a rebuild.
//!
//! Whether mmap is active is a property of the store connection
//! init in the tree this bench is built from, so the A/B is two
//! builds of this bench: one with `PRAGMA mmap_size` unset (0) and
//! one with it set, everything else identical.
//!
//! Ignored by default. Run explicitly:
//!
//! `PERF_READ_DIR=/tmp cargo test -p store --release --test perf_read_bench -- --ignored --nocapture --exact bench_reads`
//!
//! Env knobs:
//! - `PERF_READ_DIR`: directory holding the archive file (default
//!   the system temp dir).
//! - `PERF_READ_N`: archive size to build if missing (default
//!   100000).
//! - `PERF_READ_ITERS`: read iterations per workload (default 300).
//! - `PERF_READ_LABEL`: label printed with the result lines.

use std::time::Instant;

fn synthetic_message(i: usize) -> (backend::LiveMessage, i64) {
    let chat = format!("1555000{:04}@s.whatsapp.net", i % 50);
    let msg = backend::LiveMessage::text(
        format!("msg-{i:06}"),
        chat,
        Some(format!("Sender {}", i % 200)),
        format!(
            "message body number {i} with ordinary words, a link https://example.com/{i} and a mention @15550001"
        ),
        1_700_000_000 + i64::try_from(i).unwrap_or(0),
        i % 7 == 0,
    );
    (msg, 0)
}

#[test]
#[ignore = "benchmark harness; run explicitly with --ignored --nocapture"]
fn bench_reads() {
    let n: usize =
        std::env::var("PERF_READ_N").ok().and_then(|v| v.parse().ok()).unwrap_or(100_000);
    let iters: usize =
        std::env::var("PERF_READ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let dir = std::env::var("PERF_READ_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let label = std::env::var("PERF_READ_LABEL").unwrap_or_else(|_| "mmap0".to_owned());
    std::fs::create_dir_all(&dir).expect("bench dir exists");
    let path = dir.join(format!("perf-read-archive-{n}.db"));
    let key = [7u8; 32];

    if !path.exists() {
        let store = store::Store::open(&path, &key).expect("store opens for seeding");
        let seed_start = Instant::now();
        // Seed in 5,000 message transactions so seeding itself
        // does not need the whole archive in memory at once.
        let mut base = 0usize;
        while base < n {
            let chunk: Vec<_> = (base..(base + 5_000).min(n)).map(synthetic_message).collect();
            store.upsert_messages(&chunk).expect("seed chunk upserts");
            base += 5_000;
        }
        println!(
            "read[{label}] seeded n={n} seed_ms={:.1}",
            seed_start.elapsed().as_secs_f64() * 1000.0
        );
        drop(store);
    }

    // Reopen so the measured reads start from a cold SQLite page
    // cache (the OS page cache stays warm; that is the same for
    // both A/B variants and is noted in the stage report).
    let open_start = Instant::now();
    let store = store::Store::open(&path, &key).expect("store reopens");
    let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;

    // Deterministic pseudo-random chat and cursor picks (LCG), so
    // every variant walks the same sequence.
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };

    let page_start = Instant::now();
    let mut page_rows = 0usize;
    for _ in 0..iters {
        let chat_idx = next() % 50;
        let chat = format!("1555000{chat_idx:04}@s.whatsapp.net");
        let before_ts = 1_700_000_000 + i64::try_from(next() % n).unwrap_or(0);
        let rows = store.messages_before(&chat, before_ts, "zzzzzz", 50).expect("page read works");
        page_rows += rows.len();
    }
    let page_ms = page_start.elapsed().as_secs_f64() * 1000.0;

    let full_start = Instant::now();
    let mut full_rows = 0usize;
    let full_iters = iters.min(60);
    for _ in 0..full_iters {
        let chat_idx = next() % 50;
        let chat = format!("1555000{chat_idx:04}@s.whatsapp.net");
        let rows = store.messages(&chat).expect("full chat read works");
        full_rows += rows.len();
    }
    let full_ms = full_start.elapsed().as_secs_f64() * 1000.0;

    let search_start = Instant::now();
    let mut hits = 0usize;
    for _ in 0..iters.min(100) {
        let term = format!("number {}", next() % n);
        let found = store.search_messages(&term, 20).expect("search works");
        hits += found.len();
    }
    let search_ms = search_start.elapsed().as_secs_f64() * 1000.0;

    println!(
        "read[{label}] n={n} open_ms={open_ms:.1} page_iters={iters} page_ms={page_ms:.1} page_rows={page_rows} full_iters={full_iters} full_ms={full_ms:.1} full_rows={full_rows} search_ms={search_ms:.1} search_hits={hits}"
    );
    drop(store);
}
