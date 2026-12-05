//! Dev-only profiling harness for PRO-PERF Stage 0 (measurement
//! only, no optimization).
//!
//! Everything here is inert unless explicitly enabled:
//! - the `profiling` cargo feature (never a default feature, never
//!   enabled by the release profile) turns on puffin scopes and the
//!   puffin_http viewer server, or
//! - the `WHATSHEAVEN_PROFILE=1` environment variable turns on the
//!   startup marks and the per-frame duration log.
//!
//! With neither set, the only cost is one cached atomic load per
//! mark or frame, and no file is opened and no server is started.
//!
//! Outputs, when enabled:
//! - Startup marks are appended as `startup_mark <name> <ms since
//!   main entry>` lines to the file named by
//!   `WHATSHEAVEN_PROFILE_LOG` (or stderr when unset).
//! - Frame durations are appended as `<scenario> <duration_us>`
//!   lines to the file named by `WHATSHEAVEN_FRAME_LOG`; the
//!   scenario label comes from `WHATSHEAVEN_SCENARIO` (default
//!   `unspecified`). Summarize with `tools/perf/summarize_frames.py`.
//! - With the `profiling` feature, a puffin_http server listens on
//!   127.0.0.1:8585; open it with `puffin_viewer --url
//!   127.0.0.1:8585` (the equivalent viewer path: puffin_egui does
//!   not target this egui version, puffin_http serves the same
//!   puffin profile data to the standalone viewer).

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();
static ENABLED: OnceLock<bool> = OnceLock::new();
static MARKS: Mutex<Vec<(&'static str, Duration)>> = Mutex::new(Vec::new());
static FIRST_FRAME: AtomicBool = AtomicBool::new(false);

/// True when profiling output is enabled (feature or env).
pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        cfg!(feature = "profiling") || std::env::var_os("WHATSHEAVEN_PROFILE").is_some()
    })
}

fn start() -> Instant {
    *START.get_or_init(Instant::now)
}

/// Records a startup mark (H3). Cheap no-op when disabled.
pub fn mark(name: &'static str) {
    let t0 = start();
    if !enabled() {
        return;
    }
    let elapsed = t0.elapsed();
    if let Ok(mut marks) = MARKS.lock() {
        if marks.iter().any(|(n, _)| *n == name) {
            return;
        }
        marks.push((name, elapsed));
    }
    let line = format!("startup_mark {name} {:.3}\n", elapsed.as_secs_f64() * 1000.0);
    match std::env::var_os("WHATSHEAVEN_PROFILE_LOG") {
        Some(path) => {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = f.write_all(line.as_bytes());
            }
        }
        None => eprint!("{line}"),
    }
    #[cfg(feature = "profiling")]
    {
        puffin::profile_scope!("startup", name);
    }
}

/// Marks the first presented frame, once.
pub fn mark_first_frame() {
    if !FIRST_FRAME.swap(true, Ordering::Relaxed) {
        mark("first_frame_presented");
    }
}

/// Snapshot of the recorded startup marks, in call order.
/// Part of the harness API surface (used by this module's tests
/// and by future in-app diagnostics), not by the frame loop.
#[allow(dead_code)]
pub fn marks() -> Vec<(&'static str, Duration)> {
    MARKS.lock().map(|m| m.clone()).unwrap_or_default()
}

/// Starts the puffin_http viewer server (feature only, once).
pub fn start_puffin_server() {
    #[cfg(feature = "profiling")]
    {
        static ONCE: OnceLock<()> = OnceLock::new();
        ONCE.get_or_init(|| {
            puffin::set_scopes_on(true);
            // The server thread is spawned by the constructor and
            // lives for the process; failure to bind is not fatal.
            match puffin_http::Server::new("127.0.0.1:8585") {
                Ok(server) => std::mem::forget(server),
                Err(error) => eprintln!("profiling: puffin_http server unavailable: {error}"),
            }
        });
    }
}

/// Records one frame's `update()` duration (H2). No-op unless
/// enabled and `WHATSHEAVEN_FRAME_LOG` names a file.
pub fn record_frame(duration: Duration) {
    if !enabled() {
        return;
    }
    static LOG: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let log = LOG.get_or_init(|| {
        let path = std::env::var_os("WHATSHEAVEN_FRAME_LOG")?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        Some(Mutex::new(file))
    });
    if let Some(file) = log {
        let scenario =
            std::env::var("WHATSHEAVEN_SCENARIO").unwrap_or_else(|_| "unspecified".into());
        if let Ok(mut f) = file.lock() {
            let _ = writeln!(f, "{scenario} {}", duration.as_micros());
        }
    }
}

/// RAII guard timing one `ui()` call, including early returns.
pub struct FrameGuard {
    start: Option<Instant>,
}

impl FrameGuard {
    pub fn new() -> Self {
        Self { start: enabled().then(Instant::now) }
    }
}

impl Default for FrameGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            record_frame(start.elapsed());
        }
        mark_first_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::{enabled, mark, marks};

    /// Marks are recorded at most once per name and stay in call
    /// order; with profiling disabled in test builds the mark is a
    /// no-op, which is also the default-behavior guarantee.
    #[test]
    fn marks_are_deduplicated() {
        mark("test_mark_alpha");
        mark("test_mark_alpha");
        let names: Vec<&str> = marks().iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names.iter().filter(|n| **n == "test_mark_alpha").count(),
            usize::from(enabled())
        );
    }
}
