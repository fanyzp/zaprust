//! WhatsHeaven, a fast, native WhatsApp client in Rust and egui.
//!
//! The binary is organised by domain, one module per area:
//!
//! - [`state`], CLI arguments, screens, root app state.
//! - [`shell`], root frame, navigation rail, collapsed strip.
//! - [`chat_list`], search, filters, chat rows.
//! - [`conversation`], header, message stream, composer.
//! - [`bubble`], message bubble rendering.
//! - [`connect`], the link flow (QR / pairing code) + account modal.
//! - [`live`], live mode: backend events → UI data, archive
//!   write-through.
//! - [`crash_ui`], the "crashed last time" banner and report flow.
//! - [`settings`], the full settings page.
//! - [`widgets`] / [`theme`], shared drawing helpers and visuals.
//!
//! All logic (models, themes, filtering) lives in `core` and
//! is tested there; feature logic lives in `crates/features`. The protocol boundary is the
//! `backend` crate; the chat archive is the `store` crate.
//!
//! Modes: live (the default, the real client: link an account or
//! reconnect the stored session) and demo (`--demo`, deterministic
//! dataset, no network). `--fake-backend` runs live mode against
//! the scripted fake backend.
//!
//! Flags: `--theme dark|light|auto`,
//! `--screen chats|channels|groups|settings|connect`,
//! `--collapsed`, `--live`, `--demo`,
//! `--fake-backend`, `--fake-linked`.
#![forbid(unsafe_code)]
// Release builds on Windows are GUI-subsystem binaries:
// no console window opens alongside the app. Debug builds
// keep the console subsystem so tracing and panic output
// stay visible while developing.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Drawing code works in small pixel spaces by construction, so the
// pedantic cast/name lints are noise in this crate. Everything else,
// including clippy's default warnings, denied in CI, stays on.
#![allow(clippy::cast_precision_loss, clippy::many_single_char_names, clippy::similar_names)]

mod anim;
mod attach;
mod autostart;
#[path = "conversation/bubble/mod.rs"]
mod bubble;
mod business;
mod call_ui;
#[path = "panels/calls.rs"]
mod calls;
#[path = "panels/channel_admin.rs"]
mod channel_admin;
#[path = "panels/channels.rs"]
mod channels;
#[path = "chatlist/mod.rs"]
mod chat_list;
mod comment_drafts;
#[path = "panels/communities.rs"]
mod community;
mod connect;
mod connect_passkey;
mod connect_shell;
mod conversation;
mod countries;
mod crash_ui;
mod debug_ui;
mod deep_link;
mod demo_avatars;
mod desktop_install;
mod doodle;
mod emoji_font;
mod empty_states;
mod extras;
mod i18n;
mod icons;
mod labels;
mod latex;
mod live;
mod lock_ui;
mod markdown;
mod media;
mod motion;
mod notify;
mod passkey;
mod player;
mod portrait;
mod profile;
mod profiling;
mod recorder;
mod rich_ui;
#[cfg(test)]
mod roster_profile;
mod settings;
mod shell;
mod shortcuts;
mod spell;
#[path = "panels/starred.rs"]
mod starred;
mod state;
#[cfg(test)]
mod stream_profile;
#[cfg(test)]
mod text_probe;
mod theme;
mod tray;
mod update;
#[path = "panels/status.rs"]
mod updates;
mod video;
mod widgets;

use state::{App, Args};

/// Wraps a debug-log writer so every line passes through the
/// crash-report redaction pipeline before it reaches disk (the
/// user's home prefix included, when the environment names
/// one). Debug logs are the artifact users are asked to share
/// when reporting bugs, so backend and library lines must not
/// persist raw.
fn scrub_log_writer<W: std::io::Write>(inner: W) -> core::debug::ScrubWriter<W> {
    match std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        Some(home) if !home.is_empty() => {
            core::debug::ScrubWriter::with_home(inner, std::path::PathBuf::from(home))
        }
        _ => core::debug::ScrubWriter::new(inner),
    }
}

/// Initializes structured tracing to rotating daily log files
/// under the app data dir's debug/ folder (only with --debug).
/// The writer guard is leaked on purpose: logging lives as long
/// as the process. Level filter: WHATSHEAVEN_LOG (e.g. "debug").
fn init_debug_tracing() {
    let dir = backend::data_dir().join("debug");
    let _ = std::fs::create_dir_all(&dir);
    // Prune: keep the 7 most recent log files.
    if let Ok(read) = std::fs::read_dir(&dir) {
        let mut files: Vec<std::path::PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "log"))
            .collect();
        files.sort();
        while files.len() > 7 {
            let _ = std::fs::remove_file(files.remove(0));
        }
    }
    let appender = tracing_appender::rolling::daily(&dir, "whatsheaven-debug.log");
    // The appender creates today's file eagerly, after the
    // startup hardening pass has already run, so tighten the
    // debug dir again now that the fresh file exists. A file created by a midnight rotation during a
    // long session still lands with default permissions inside
    // the 0700 data dir and is tightened at the next start.
    #[cfg(unix)]
    tighten_tree(&dir);
    let (writer, guard) = tracing_appender::non_blocking(appender);
    std::mem::forget(guard);
    let writer = scrub_log_writer(writer);
    let filter = std::env::var("WHATSHEAVEN_LOG").unwrap_or_else(|_| "info".to_owned());
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .try_init();
}

/// Tightens data-directory permissions on Unix:
/// the directory itself and every directory under it
/// become owner-only (0700), and every file under it becomes
/// 0600. That covers the archive and its sidecars, the secrets
/// and key files, the per-account session databases under
/// `accounts/<id>/`, `crashes/`, and every other
/// artifact the app keeps there: settings,
/// feature state, stickers, downloads, exports, pasted temps,
/// crash reports and debug output. Symlinks are not
/// followed. Runs at startup; files created later in the
/// session are tightened on the next start, and the writers of
/// the most sensitive files (secrets, key, downloads, exports,
/// crash reports, JSON state) also set 0600 at creation.
#[cfg(unix)]
fn harden_data_dir() {
    let dir = backend::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    tighten_tree(&dir);
}

/// The recursive tightening behind [`harden_data_dir`]:
/// `dir` to 0700, then the same for everything below it,
/// files to 0600. Best-effort throughout: a file that cannot
/// be tightened is left as it is, never a startup failure.
#[cfg(unix)]
fn tighten_tree(dir: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_symlink() {
            continue;
        } else if file_type.is_dir() {
            tighten_tree(&path);
        } else if file_type.is_file() {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

/// The single-instance lock: the open file in the data
/// directory whose exclusive lock the running instance
/// holds for its whole life. The operating system
/// releases the lock when the process ends, however it
/// ends, so a crashed instance never blocks the next
/// launch.
struct InstanceLock {
    _file: std::fs::File,
}

/// The outcome of taking the instance lock: held by
/// this process, held by another live instance, or not
/// decidable because the lock file itself is broken.
/// The third case must never be reported as the second:
/// a data directory that cannot be opened is a real
/// error, not a second instance.
enum LockOutcome {
    Acquired(InstanceLock),
    Held,
    Failed(std::io::Error),
}

/// Takes the instance lock inside `dir`.
fn acquire_instance_lock_in(dir: &std::path::Path) -> LockOutcome {
    let _ = std::fs::create_dir_all(dir);
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("instance.lock"))
    {
        Ok(file) => file,
        Err(error) => return LockOutcome::Failed(error),
    };
    match file.try_lock() {
        Ok(()) => LockOutcome::Acquired(InstanceLock { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => LockOutcome::Held,
        Err(std::fs::TryLockError::Error(error)) => LockOutcome::Failed(error),
    }
}

fn main() -> eframe::Result {
    profiling::mark("main_entry");
    profiling::start_puffin_server();
    install_panic_hook();
    // macOS delivers registered-scheme URLs as Apple Events,
    // never in argv, and neither winit nor eframe receives
    // them: register the launch observer before the event loop
    // starts, so the Apple Event handler is installed from the
    // will-finish-launching notification (after AppKit's own
    // handler, which it then supersedes) and a link that
    // cold-launches the app is queued for the first link poll
    // instead of being dropped with the launch.
    #[cfg(target_os = "macos")]
    macos_url::install_url_handler();
    #[cfg(unix)]
    harden_data_dir();
    // Arguments are parsed before the instance lock is taken:
    // parsing only reads argv (no side effects), and the Held
    // branch below needs the captured deep link, if any, so it
    // can forward it to the running instance before exiting.
    let args = Args::parse();
    // One instance per data directory: every instance
    // shares the archive, the session state, and the
    // linked account, so a second full instance would
    // sync the same account twice and write the same
    // files concurrently. A second launch exits here
    // instead of opening another window.
    let _instance_lock = match acquire_instance_lock_in(&backend::data_dir()) {
        LockOutcome::Acquired(lock) => lock,
        LockOutcome::Held => {
            // A link that launched this process is forwarded to
            // the running instance through the link inbox
            // (validated here; an invalid link writes nothing),
            // then this process exits exactly as before.
            if let Some(link) = &args.deep_link {
                crate::deep_link::forward_link(&backend::data_dir(), link);
            }
            eprintln!("WhatsHeaven is already running; not starting a second instance.");
            return Ok(());
        }
        LockOutcome::Failed(error) => {
            eprintln!("WhatsHeaven could not take its instance lock: {error}");
            std::process::exit(1);
        }
    };
    // Desktop integration (Wayland icon resolution) is
    // user-level state the app maintains itself; see
    // desktop_install for why a bare binary must.
    #[cfg(target_os = "linux")]
    desktop_install::ensure_desktop_integration();
    // Autostart and protocol registration reconcile against the
    // stored setting on every platform, silently: a moved or
    // updated binary repairs its own entries here instead of
    // leaving the OS pointing at a deleted path.
    crate::autostart::reconcile_startup();
    // The Windows protocol registration refreshes beside it
    // (a no-op on Linux and macOS, where registration rides on
    // the desktop entry and the bundle respectively).
    crate::deep_link::sync_protocol_handler();
    // Pasted-image temp files from earlier sessions are
    // orphans by construction (the stage is in-memory only);
    // clear them before anything can stage a new paste.
    crate::attach::sweep_stale_pasted_images();
    if std::env::args().any(|a| a == "--debug") {
        init_debug_tracing();
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        // The default window is one of the standard capture
        // ratios (design standard section 12) and wide enough
        // that the two-pane shell opens with a conversation
        // column at full bubble width: 1440 minus the rail and
        // the list panel leaves about 1000 points for it.
        .with_inner_size([1440.0, 900.0])
        // Phone-like windows are supported (the shell goes
        // single-pane below its breakpoint), so the minimum
        // sits under the narrowest of those sizes instead of
        // forbidding them outright.
        .with_min_inner_size([320.0, 480.0])
        // The window is frameless: the app draws its own
        // titlebar (shell.rs) with the drag, double-click and
        // window-control behavior the platform frame would
        // have provided, on every platform, so the shell's
        // top edge is the same everywhere.
        .with_decorations(false)
        .with_title("WhatsHeaven")
        // The app id must match the desktop file basename
        // (packaging/whatsheaven.desktop): on Wayland the shell
        // resolves the running window's icon and grouping
        // through that file, not through the window icon, so
        // without it the dock shows a generic placeholder.
        .with_app_id("whatsheaven");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "WhatsHeaven",
        options,
        Box::new(move |cc| {
            crate::theme::install_fonts(&cc.egui_ctx);
            profiling::mark("install_fonts_done");
            let app = App::new(args, &cc.egui_ctx);
            profiling::mark("app_construction_done");
            Ok(Box::new(app))
        }),
    )
}

/// Installs the global panic hook (crash safety): every panic is
/// captured into a structured, redacted crash report under
/// `<data dir>/crashes/` and echoed to stderr. The hook never
/// re-panics; worker-thread panics are additionally contained by the
/// backend supervisor and the feature guard, so in practice this hook
/// is the last resort for the UI thread itself.
///
/// Maintained invariant: the crash scrubber
/// masks secret shapes, phone-like numbers, and the home prefix,
/// but it is NOT a content filter: it does not mask names or
/// message text. Panic messages must therefore never interpolate
/// chat content (message bodies, contact or group names, chat
/// titles). No production panic site does so today (every
/// interpolating `panic!`/`expect`/`assert!` in the workspace is
/// in test code); keep it that way.
/// The window icon: the app's official monochrome chat-bubble
/// mark in its plate form (the white mark on the dark plate
/// raster), the same artwork the desktop integration installs,
/// decoded from the bundled PNG. The plate form is the
/// OS-facing variant because a window icon sits on panel colors
/// the app cannot know. Without it the window wears the
/// toolkit's default icon, which is not WhatsHeaven's mark. A
/// decode failure is not fatal: the app starts without a custom
/// icon rather than not starting at all.
fn window_icon() -> Option<std::sync::Arc<eframe::egui::IconData>> {
    const BYTES: &[u8] = include_bytes!("../../../packaging/icons/whatsheaven-plate-256.png");
    let img = image::load_from_memory(BYTES).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(std::sync::Arc::new(eframe::egui::IconData { rgba: img.into_raw(), width, height }))
}

/// Builds the crash report for a panic, stamped with THIS
/// crate's version: the report must name the application that
/// crashed (the app binary), not the core crate's package
/// version, which only coincides with it while the workspace
/// version stays unified.
fn capture_report(
    message: String,
    location: Option<String>,
    backtrace: String,
) -> core::crash::CrashReport {
    core::crash::CrashReport::capture(env!("CARGO_PKG_VERSION"), message, location, backtrace)
}

fn install_panic_hook() {
    let crash_dir = backend::data_dir().join("crashes");
    std::panic::set_hook(Box::new(move |info| {
        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_owned()
        };
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let report = capture_report(message, location, backtrace);
        let home = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf());
        match report.clone().write_to(&crash_dir, home.as_deref()) {
            Ok(path) => {
                eprintln!(
                    "whatsheaven: panic captured, crash report written to {}",
                    path.display()
                );
            }
            Err(e) => {
                eprintln!("whatsheaven: panic captured, could not write crash report: {e}");
            }
        }
        eprintln!("whatsheaven: panic: {}", report.summary());
    }));
}

#[cfg(test)]
mod version_tests {
    /// The panic hook's reports carry the app binary's own
    /// version (this crate's), pinned so a future refactor
    /// cannot quietly restamp them with another crate's.
    #[test]
    fn crash_reports_carry_the_app_version() {
        let report = super::capture_report("boom".to_owned(), None, "bt".to_owned());
        assert_eq!(report.app_version, env!("CARGO_PKG_VERSION"));
    }

    /// The window icon is the bundled 256px plate mark, decoded:
    /// the window must never fall back to the toolkit default
    /// because the artwork failed to load.
    #[test]
    fn window_icon_is_the_bundled_mark_at_full_size() {
        let icon = super::window_icon().expect("the bundled icon decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::tighten_tree;
    use std::os::unix::fs::PermissionsExt;

    fn mode_of(path: &std::path::Path) -> u32 {
        std::fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    /// The hardening pass reaches the
    /// files a hand-listed pass would miss: a session
    /// database nested two levels down under `accounts/<id>/`,
    /// a crash report, and an ordinary artifact, all starting
    /// at permissive default modes.
    #[test]
    fn hardening_reaches_nested_session_db_and_crash_reports() {
        let root =
            std::env::temp_dir().join(format!("whatsheaven-harden-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let account = root.join("accounts").join("default");
        let crashes = root.join("crashes");
        std::fs::create_dir_all(&account).expect("account dir");
        std::fs::create_dir_all(&crashes).expect("crashes dir");
        let session = account.join("session.db");
        let report = crashes.join("crash-1.json");
        let settings = root.join("settings.json");
        for f in [&session, &report, &settings] {
            std::fs::write(f, b"x").expect("seed file");
            std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o644)).expect("loosen");
        }
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755))
            .expect("loosen root");
        tighten_tree(&root);
        assert_eq!(mode_of(&root), 0o700, "the data dir itself is owner-only");
        assert_eq!(mode_of(&account), 0o700, "account dirs are owner-only");
        assert_eq!(mode_of(&session), 0o600, "the nested session database is tightened");
        assert_eq!(mode_of(&report), 0o600, "crash reports are tightened");
        assert_eq!(mode_of(&settings), 0o600, "plain artifacts are tightened");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The rolling appender creates today's
    /// log file when it is built, which is after the startup
    /// hardening pass, so the tightening call in
    /// `init_debug_tracing` is what closes the gap. This mirrors
    /// that sequence against a real appender: the fresh file
    /// exists immediately, and tightening makes it owner-only.
    #[test]
    fn fresh_debug_log_is_tightened_after_appender_creation() {
        let dir =
            std::env::temp_dir().join(format!("whatsheaven-debuglog-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("debug dir");
        let _appender = tracing_appender::rolling::daily(&dir, "whatsheaven-debug.log");
        let logs: Vec<std::path::PathBuf> =
            std::fs::read_dir(&dir).expect("read dir").flatten().map(|e| e.path()).collect();
        assert_eq!(logs.len(), 1, "the appender creates today's file eagerly: {logs:?}");
        tighten_tree(&dir);
        assert_eq!(mode_of(&logs[0]), 0o600, "the fresh debug log is owner-only after tightening");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod instance_lock_tests {
    use super::{acquire_instance_lock_in, LockOutcome};

    /// The lock is exclusive while held and free again
    /// once the holder is gone: the second launch is
    /// refused, a launch after the first instance ended
    /// is not.
    #[test]
    fn a_second_acquire_fails_while_the_first_lock_lives() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-instance-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = acquire_instance_lock_in(&dir);
        assert!(matches!(first, LockOutcome::Acquired(_)), "the first acquire takes the lock");
        let second = acquire_instance_lock_in(&dir);
        assert!(
            matches!(second, LockOutcome::Held),
            "a second acquire is refused while the first lives"
        );
        drop(first);
        let third = acquire_instance_lock_in(&dir);
        assert!(
            matches!(third, LockOutcome::Acquired(_)),
            "the lock is free again once the holder drops it"
        );
        drop(third);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A lock file that cannot be opened at all (here
    /// it is a directory) is a failure with the real
    /// error, never a phantom second instance.
    #[test]
    fn an_unopenable_lock_file_is_a_failure_not_a_second_instance() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-instance-lock-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("instance.lock")).unwrap();
        let outcome = acquire_instance_lock_in(&dir);
        assert!(
            matches!(outcome, LockOutcome::Failed(_)),
            "an unopenable lock file reports its own error"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
