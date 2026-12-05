//! Small-commit latency benchmark for PRO-PERF Stage 1(b).
//!
//! Live traffic does not arrive as one giant burst: each incoming
//! batch, receipt, edit or reaction is its own small
//! `Store::upsert_messages` call and therefore its own transaction
//! and commit. This bench measures exactly that shape: repeated
//! calls of 1 to 5 messages against a SQLCipher store on a real
//! temp file, recording the latency of every single commit so the
//! median and p95 per commit can be reported. This is the workload
//! `PRAGMA synchronous = NORMAL` is expected to help most, because
//! under WAL + FULL every one of these commits pays an fsync.
//!
//! Ignored by default, like the drain bench. Run explicitly:
//!
//! `PERF_SMALL_DIR=/tmp cargo test -p store --release --test perf_small_commit_bench -- --ignored --nocapture --exact bench_small_commits`
//!
//! Env knobs:
//! - `PERF_SMALL_DIR`: directory for the temp store file (default
//!   the system temp dir). Use a real disk directory, not tmpfs:
//!   the fsync cost being measured does not exist on tmpfs.
//! - `PERF_SMALL_COMMITS`: commits per batch size (default 2000).
//! - `PERF_SMALL_LABEL`: label printed with the result lines.

use std::time::Instant;

fn one_message(seq: usize) -> (backend::LiveMessage, i64) {
    let chat = format!("1555000{:04}@s.whatsapp.net", seq % 50);
    let msg = backend::LiveMessage::text(
        format!("live-{seq:08}"),
        chat,
        Some(format!("Sender {}", seq % 200)),
        format!("live traffic message number {seq} with ordinary words"),
        1_700_000_000 + i64::try_from(seq).unwrap_or(0),
        seq % 7 == 0,
    );
    (msg, 0)
}

fn median_us(samples: &mut [f64]) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if samples.is_empty() {
        return 0.0;
    }
    samples[samples.len() / 2]
}

fn percentile_us(samples: &[f64], pct: usize) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let idx = ((samples.len() * pct) / 100).min(samples.len() - 1);
    samples[idx]
}

#[test]
#[ignore = "benchmark harness; run explicitly with --ignored --nocapture"]
fn bench_small_commits() {
    let commits: usize =
        std::env::var("PERF_SMALL_COMMITS").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000);
    let dir = std::env::var("PERF_SMALL_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let label = std::env::var("PERF_SMALL_LABEL").unwrap_or_else(|_| "disk".to_owned());
    std::fs::create_dir_all(&dir).expect("bench dir exists");
    let path = dir.join(format!("perf-small-{}-{}.db", std::process::id(), label));
    let _ = std::fs::remove_file(&path);

    let key = [7u8; 32];
    let store = store::Store::open(&path, &key).expect("store opens");

    // Warm up so the first-commit migration and cache effects do
    // not pollute the first batch size.
    let warm: Vec<_> = (0..50).map(one_message).collect();
    store.upsert_messages(&warm).expect("warmup upserts");
    let mut seq = 1_000_000usize;

    for batch in [1usize, 2, 3, 4, 5] {
        let mut samples: Vec<f64> = Vec::with_capacity(commits);
        for _ in 0..commits {
            let msgs: Vec<_> = (0..batch)
                .map(|_| {
                    seq += 1;
                    one_message(seq)
                })
                .collect();
            let start = Instant::now();
            store.upsert_messages(&msgs).expect("small commit upserts");
            samples.push(start.elapsed().as_secs_f64() * 1_000_000.0);
        }
        let med = median_us(&mut samples);
        let p95 = percentile_us(&samples, 95);
        let mean = samples.iter().sum::<f64>() / samples.len().max(1) as f64;
        println!(
            "small_commit[{label}] batch={batch} commits={commits} median_us={med:.1} p95_us={p95:.1} mean_us={mean:.1}"
        );
    }
    drop(store);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}
