//! H1 drain benchmark for PRO-PERF Stage 0 (measurement only).
//!
//! Seeds a synthetic burst of messages with a realistic payload mix
//! (text, media with a JSON payload, polls, events, edited messages)
//! and times, separately:
//! - preparation: building the `LiveMessage` values (the closest
//!   store-level stand-in for the app-side event translation layer,
//!   which produces exactly these values before calling the store);
//! - upsert: `Store::upsert_messages` over the whole burst, in one
//!   transaction, against a SQLCipher store on a real temp file.
//!
//! The split method is two `Instant` brackets in this harness: the
//! preparation bracket ends before the store is opened, and the
//! upsert bracket wraps only the `upsert_messages` call. Store open
//! (SQLCipher KDF and migration) is timed separately as `open`.
//!
//! Ignored by default, like the core search bench: the normal test
//! suite never pays for it. Run one size per process invocation:
//!
//! `PERF_DRAIN_N=20000 PERF_DRAIN_DIR=/tmp cargo test -p store --release --test perf_drain_bench -- --ignored --nocapture --exact bench_drain`
//!
//! Env knobs:
//! - `PERF_DRAIN_N`: burst size (default 20000).
//! - `PERF_DRAIN_DIR`: directory for the temp store file (default
//!   the system temp dir). Point it at a tmpfs mount (for example
//!   /dev/shm) for the CPU-versus-I/O variant.
//! - `PERF_DRAIN_LABEL`: label printed with the result line.
//! - `PERF_DRAIN_MIX`: `full` (default) or `text` (every message
//!   plain text). The text mix is the instrumented fallback for a
//!   layer split when a sampling profiler is unavailable: the
//!   delta between the two mixes approximates the rich-payload
//!   cost (JSON payload serialization, poll and event merges).

use std::time::Instant;

fn synthetic_burst_mix(n: usize, rich: bool) -> Vec<(backend::LiveMessage, i64)> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let chat = format!("1555000{:04}@s.whatsapp.net", i % 50);
        let sender = Some(format!("Sender {}", i % 200));
        let mut msg = backend::LiveMessage::text(
            format!("msg-{i:06}"),
            chat,
            sender,
            format!(
                "message body number {i} with ordinary words, a link https://example.com/{i} and a mention @15550001"
            ),
            1_700_000_000 + i64::try_from(i).unwrap_or(0),
            i % 7 == 0,
        );
        match if rich { i % 10 } else { 9 } {
            0 | 1 => {
                // Media with a JSON payload (photo or video).
                msg.kind = backend::LiveMessageKind::Media {
                    media: if i % 20 == 0 {
                        backend::MediaKind::Video
                    } else {
                        backend::MediaKind::Photo
                    },
                    caption: format!("caption for media {i}"),
                    seconds: 12,
                    size_bytes: 245_000,
                };
                msg.photo_thumbnail = Some(vec![0x5Au8; 512]);
            }
            2 => {
                msg.kind = backend::LiveMessageKind::Poll {
                    question: format!("Poll question {i}?"),
                    options: vec![
                        ("Yes".to_owned(), 3),
                        ("No".to_owned(), 1),
                        ("Maybe".to_owned(), 0),
                    ],
                    multiple: false,
                    my_votes: vec![0],
                    correct: None,
                };
            }
            3 => {
                msg.kind = backend::LiveMessageKind::Event {
                    name: format!("Event {i}"),
                    description: "a synthetic gathering".to_owned(),
                    start_time: 1_700_100_000,
                    end_time: 1_700_103_600,
                    location: "Somewhere".to_owned(),
                    join_link: String::new(),
                    scheduled_call: false,
                    extra_guests: true,
                    canceled: false,
                    my_rsvp: None,
                    going: 2,
                    maybe: 1,
                    not_going: 0,
                };
            }
            4 => {
                // Edited text message.
                msg.edited = true;
            }
            _ => {}
        }
        out.push((msg, 0));
    }
    out
}

#[test]
#[ignore = "benchmark harness; run explicitly with --ignored --nocapture"]
fn bench_drain() {
    let n: usize = std::env::var("PERF_DRAIN_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let dir = std::env::var("PERF_DRAIN_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let label = std::env::var("PERF_DRAIN_LABEL").unwrap_or_else(|_| "disk".to_owned());
    std::fs::create_dir_all(&dir).expect("bench dir exists");
    let path = dir.join(format!("perf-drain-{}-{n}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let rich = std::env::var("PERF_DRAIN_MIX").map_or(true, |v| v != "text");
    let prep_start = Instant::now();
    let burst = synthetic_burst_mix(n, rich);
    let prep = prep_start.elapsed();

    let key = [7u8; 32];
    let open_start = Instant::now();
    let store = store::Store::open(&path, &key).expect("store opens");
    let open = open_start.elapsed();

    let upsert_start = Instant::now();
    store.upsert_messages(&burst).expect("burst upserts");
    let upsert = upsert_start.elapsed();

    let total = prep + upsert;
    println!(
        "drain[{label}] n={n} prep_ms={:.1} open_ms={:.1} upsert_ms={:.1} prep_plus_upsert_ms={:.1} rows_per_sec={:.0}",
        prep.as_secs_f64() * 1000.0,
        open.as_secs_f64() * 1000.0,
        upsert.as_secs_f64() * 1000.0,
        total.as_secs_f64() * 1000.0,
        n as f64 / upsert.as_secs_f64(),
    );
    drop(store);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}
