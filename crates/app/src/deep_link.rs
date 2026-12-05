//! Deep links: the `whatsheaven://` protocol handler (with the
//! pre-rename `whatshaven://` spelling kept as a legacy alias).
//!
//! The parser half is pure: [`parse_link`] turns raw URL text
//! into a [`LinkAction`] or nothing. Every rule fails closed:
//!
//! - the scheme must be one of [`SCHEMES`];
//! - the total length is capped at 4 KiB, far beyond any
//!   legitimate payload here;
//! - the host segment must be an allowlisted payload name
//!   (`chat`, `join`);
//! - any query, fragment, credential, port, or control or
//!   whitespace character rejects the whole link, so payloads
//!   carrying secrets or extra instructions are invalid by
//!   construction. A link navigates or pre-fills a confirmation
//!   dialog; it never sends, joins, or changes a setting by
//!   itself.
//!
//! Delivery: on Linux and Windows the OS launches a second
//! process with the URL as one argv element. `Args::parse`
//! captures the raw token ([`capture_arg`]); when the instance
//! lock is already held, that process validates the link and,
//! only if valid, writes the raw text as one file into the
//! `link-inbox` directory in the data dir (atomic temp file
//! plus rename). The running app drains the inbox from its
//! per-frame worker poll ([`poll_link_inbox`]), re-validates
//! every file (same-user input is not trusted input), and
//! applies the action. A cold start carries its link on the
//! app state until the live session can act on it. On macOS
//! the OS sends the URL as an Apple Event instead (cold launch
//! and running app alike); the `macos-url` crate's
//! `NSAppleEventManager` handler queues the raw text, and the
//! same poll drains that queue through the same validation.
//!
//! A hidden window runs no egui pass until a repaint is
//! requested, and the second process that wrote the inbox file
//! cannot request one, so the inbox watcher wakes the app
//! whenever a file lands ([`start_inbox_watcher`]), the file
//! counterpart of the macOS queue's repaint callback. The poll
//! runs once per frame, from the hidden-window pass, so the
//! frame's budget is spent exactly once. Logout discards the
//! inbox unread ([`discard_link_inbox`]), so a forwarded link
//! can never act on the next account.

use crate::state::{App, Notice, Screen};

/// The registered schemes: `whatsheaven` is primary; `whatshaven`
/// is the legacy alias from before the tree rename, kept so links
/// shared during the first era keep working.
pub(crate) const SCHEMES: [&str; 2] = ["whatsheaven", "whatshaven"];

/// The link length cap: 4 KiB is far beyond a JID or an invite
/// code, and bounds what a forwarded inbox file can make the
/// running app read.
const MAX_LINK_LEN: usize = 4096;

/// The per-frame inbox budget: at most eight files and 16 KiB
/// of reads per frame, so one frame never collects, sorts,
/// reads, and processes an unbounded backlog. Files past the
/// budget wait for the next frame, oldest first; a file larger
/// than any link can be is dropped unread, since the parser
/// rejects it. The budget is spent by the frame's single
/// drain (see [`poll_link_inbox`]), never once per poll site.
const MAX_INBOX_FILES_PER_FRAME: usize = 8;
const MAX_INBOX_BYTES_PER_FRAME: usize = 16 * 1024;

/// The listing cap per poll: at most this many inbox entries
/// are collected and sorted before the budget applies, so a
/// backlog costs a bounded scan instead of a full directory
/// sort per poll. Four times the file budget, so oversize and
/// unreadable files ahead of a valid link cannot starve it
/// for many frames. Files past the cap wait for a later poll;
/// drained files leave, so the cap never strands a file.
const MAX_INBOX_LIST_PER_POLL: usize = 32;

/// The inbox budget left in the current frame. A fresh budget
/// is spent by one [`poll_link_inbox`] call; passing the same
/// budget to a second drain takes nothing more, which is what
/// keeps the two passes from doubling it (the poll runs once
/// per frame, so this is the test seam for that sharing).
#[derive(Debug, Clone, Copy)]
pub(crate) struct InboxBudget {
    pub(crate) files: usize,
    pub(crate) bytes: usize,
}

impl InboxBudget {
    pub(crate) fn full() -> Self {
        Self { files: MAX_INBOX_FILES_PER_FRAME, bytes: MAX_INBOX_BYTES_PER_FRAME }
    }
}

/// One validated link payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkAction {
    /// Open the conversation with this JID (a user JID or a
    /// group JID the account already has).
    OpenChat { jid: String },
    /// Open the Join Group dialog with this invite code
    /// pre-filled. Never a join by itself.
    JoinGroup { code: String },
}

/// Captures a positional argv token into `slot` when it carries
/// a registered scheme prefix. Raw capture only; validation is
/// [`parse_link`]'s job, at the point of use.
pub(crate) fn capture_arg(slot: &mut Option<String>, token: &str) {
    if slot.is_some() {
        return;
    }
    let lower = token.to_ascii_lowercase();
    if SCHEMES.iter().any(|scheme| lower.starts_with(&format!("{scheme}://"))) {
        *slot = Some(token.to_owned());
    }
}

/// Decodes one level of percent-encoding. A malformed escape, or
/// a decoded byte outside printable ASCII, rejects the segment.
fn percent_decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = (*bytes.get(i + 1)? as char).to_digit(16)?;
            let lo = (*bytes.get(i + 2)? as char).to_digit(16)?;
            out.push(u8::try_from(hi * 16 + lo).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    if out.iter().any(|b| !b.is_ascii_graphic() && *b != b' ') {
        return None;
    }
    String::from_utf8(out).ok()
}

/// A WhatsApp JID: a user JID is a phone number at
/// `s.whatsapp.net`; a group JID is digits (legacy groups carry
/// one hyphenated segment) at `g.us`. Anything else is not a
/// chat this handler opens.
fn valid_jid(jid: &str) -> bool {
    if let Some(local) = jid.strip_suffix("@s.whatsapp.net") {
        !local.is_empty() && local.len() <= 20 && local.bytes().all(|b| b.is_ascii_digit())
    } else if let Some(local) = jid.strip_suffix("@g.us") {
        let mut parts = local.split('-');
        let head = parts.next().unwrap_or("");
        let digits =
            |p: &str| !p.is_empty() && p.len() <= 25 && p.bytes().all(|b| b.is_ascii_digit());
        digits(head) && parts.all(digits) && local.split('-').count() <= 2
    } else {
        false
    }
}

/// An invite code: a single segment of ASCII alphanumerics.
/// Real codes are 22 characters; the bounds reject truncations
/// and padded junk without pinning the exact length.
fn valid_invite_code(code: &str) -> Option<String> {
    if (8..=128).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(code.to_owned())
    } else {
        None
    }
}

/// The invite code inside a full `https://chat.whatsapp.com/`
/// link, when `raw` is exactly one.
fn https_invite_code(raw: &str) -> Option<String> {
    valid_invite_code(raw.strip_prefix("https://chat.whatsapp.com/")?)
}

/// Parses raw link text into an action, failing closed on
/// anything outside the two v1 payloads. See the module docs
/// for the full rule set.
pub(crate) fn parse_link(raw: &str) -> Option<LinkAction> {
    if raw.is_empty() || raw.len() > MAX_LINK_LEN {
        return None;
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    // A bare invite link is a join payload in its own right.
    if let Some(code) = https_invite_code(raw) {
        return Some(LinkAction::JoinGroup { code });
    }
    let (scheme, rest) = raw.split_once("://")?;
    if !SCHEMES.iter().any(|s| *s == scheme.to_ascii_lowercase()) {
        return None;
    }
    // No query and no fragment: v1 has no valid keys, and an
    // unknown key must reject rather than be half-supported.
    if rest.contains(['?', '#']) {
        return None;
    }
    let (host, path) = rest.split_once('/')?;
    // The host segment carries no credentials and no port.
    if host.contains(['@', ':']) {
        return None;
    }
    match host.to_ascii_lowercase().as_str() {
        "chat" => {
            if path.contains('/') {
                return None;
            }
            let jid = percent_decode(path)?;
            valid_jid(&jid).then_some(LinkAction::OpenChat { jid })
        }
        "join" => {
            if let Some(code) = https_invite_code(path) {
                return Some(LinkAction::JoinGroup { code });
            }
            if path.contains(['/', '%']) {
                return None;
            }
            valid_invite_code(path).map(|code| LinkAction::JoinGroup { code })
        }
        _ => None,
    }
}

/// The Windows protocol open command for `exec_path`: the quoted
/// path plus the URL placeholder as one quoted argument. The URL
/// arrives as a single argv element; no shell is involved.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_open_command(exec_path: &std::path::Path) -> String {
    format!("\"{}\" \"%1\"", exec_path.display())
}

/// Refreshes the Windows protocol registration for the running
/// executable (both schemes in [`SCHEMES`]). The portable
/// executable's only registration path; the installer's
/// `[Registry]` section writes the identical keys. Compare-first,
/// like the autostart reconcile. Uninstall removes a scheme key
/// only while it still points at the installed copy (see the
/// installer's `[Code]` section), so uninstalling never takes a
/// portable copy's registration with it. A no-op off Windows:
/// Linux registers through the desktop entry and macOS through
/// the bundle's `CFBundleURLTypes`.
pub(crate) fn sync_protocol_handler() {
    #[cfg(windows)]
    {
        let _ = windows_sync_protocol_handler();
    }
}

#[cfg(windows)]
fn windows_sync_protocol_handler() -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    let exec_path = std::env::current_exe()?;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    for scheme in SCHEMES {
        let root_path = format!(r"Software\Classes\{scheme}");
        let (root, _) = hkcu.create_subkey_with_flags(&root_path, KEY_READ | KEY_WRITE)?;
        set_value_if_changed(&root, "", "URL:WhatsHeaven Protocol")?;
        set_value_if_changed(&root, "URL Protocol", "")?;
        let (icon, _) = hkcu
            .create_subkey_with_flags(format!(r"{root_path}\DefaultIcon"), KEY_READ | KEY_WRITE)?;
        set_value_if_changed(&icon, "", &format!("\"{}\",0", exec_path.display()))?;
        let (command, _) = hkcu.create_subkey_with_flags(
            format!(r"{root_path}\shell\open\command"),
            KEY_READ | KEY_WRITE,
        )?;
        set_value_if_changed(&command, "", &windows_open_command(&exec_path))?;
    }
    Ok(())
}

#[cfg(windows)]
fn set_value_if_changed(key: &winreg::RegKey, name: &str, want: &str) -> std::io::Result<()> {
    let current: std::io::Result<String> = key.get_value(name);
    if current.is_ok_and(|cur| cur == want) {
        return Ok(());
    }
    key.set_value(name, &want)
}

/// The inbox directory inside the data dir: one file per
/// forwarded link, written by a second process that found the
/// instance lock held, drained by the running app.
pub(crate) fn inbox_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("link-inbox")
}

/// Validates `raw` and, only if valid, writes it as one inbox
/// file for the running app (temp file plus rename, so the
/// reader never sees a partial URL). Returns whether a file was
/// written. An invalid link writes nothing: a malformed link
/// must not become a way to make the running app show notices
/// on demand.
pub(crate) fn forward_link(data_dir: &std::path::Path, raw: &str) -> bool {
    if parse_link(raw).is_none() {
        return false;
    }
    let dir = inbox_dir(data_dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let base = format!("link-{}-{stamp}", std::process::id());
    let tmp = dir.join(format!("{base}.tmp"));
    if std::fs::write(&tmp, raw).is_err() {
        return false;
    }
    if std::fs::rename(&tmp, dir.join(format!("{base}.link"))).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

/// How often the inbox watcher looks for a forwarded link:
/// fast enough that a clicked link opens the app within a
/// beat, slow enough that an idle tray resident spends no
/// measurable time on it (one listing of a usually empty
/// directory per interval, and a repaint only when a file
/// is waiting).
const INBOX_WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

/// The egui context the inbox watcher wakes, refreshed on
/// every `App::new`: the watcher thread is process-wide, so
/// it always wakes the newest app instance.
static WATCH_CTX: std::sync::Mutex<Option<egui::Context>> = std::sync::Mutex::new(None);
/// The watcher thread starts once per process.
static WATCH_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the inbox holds a forwarded link file: one
/// directory listing, no reads, so the watcher can ask it
/// on every interval for free.
pub(crate) fn inbox_has_files(data_dir: &std::path::Path) -> bool {
    let Ok(read) = std::fs::read_dir(inbox_dir(data_dir)) else {
        return false;
    };
    read.flatten().any(|entry| entry.path().extension().is_some_and(|ext| ext == "link"))
}

/// Wakes the app when a forwarded link is waiting in the
/// inbox: a hidden window runs no egui pass until a repaint
/// is requested, and the second process cannot request one.
/// Returns whether a wake was requested.
pub(crate) fn wake_for_inbox(ctx: &egui::Context, data_dir: &std::path::Path) -> bool {
    if inbox_has_files(data_dir) {
        ctx.request_repaint();
        true
    } else {
        false
    }
}

/// Starts the inbox watcher: a process-lifetime thread that
/// wakes the app whenever a second process leaves a link in
/// the inbox, the file counterpart of the macOS queue's
/// repaint callback. The thread only ever requests repaints.
/// Called from `App::new`; the first call spawns the thread
/// and every call refreshes the context it wakes.
pub(crate) fn start_inbox_watcher(ctx: &egui::Context) {
    if let Ok(mut slot) = WATCH_CTX.lock() {
        *slot = Some(ctx.clone());
    }
    if WATCH_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("whatsheaven-link-inbox-watch".to_owned()).spawn(
        || loop {
            std::thread::sleep(INBOX_WATCH_INTERVAL);
            let ctx = WATCH_CTX.lock().ok().and_then(|slot| slot.clone());
            if let Some(ctx) = ctx {
                wake_for_inbox(&ctx, &backend::data_dir());
            }
        },
    );
}

/// Reads and deletes inbox files, oldest name first, within
/// the per-frame budget. Deleting after a successful read gives
/// at-most-once delivery per file; a crash between read and
/// apply loses that one link, which is acceptable because every
/// payload is a navigation or a confirmation prompt, never an
/// irreversible action. Files past the budget stay for the next
/// frame; a file larger than the longest valid link is dropped
/// unread, since it can never parse.
/// Lists the inbox files for one poll, oldest name first,
/// capped at [`MAX_INBOX_LIST_PER_POLL`] entries: a backlog
/// costs a bounded scan, never a full directory sort per poll.
/// The cap samples the directory's first entries in its own
/// order and sorts that sample; files past the cap wait for a
/// later poll, and drained files leave, so no file is
/// stranded by the sampling.
fn collect_inbox_entries(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<std::path::PathBuf> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "link"))
        .take(MAX_INBOX_LIST_PER_POLL)
        .collect();
    paths.sort();
    paths
}

/// Reads and deletes inbox files, oldest name first, spending
/// the frame's `budget`. Deleting after a successful read gives
/// at-most-once delivery per file; a crash between read and
/// apply loses that one link, which is acceptable because every
/// payload is a navigation or a confirmation prompt, never an
/// irreversible action. Files past the budget stay for the next
/// frame; a file larger than the longest valid link is dropped
/// unread, since it can never parse.
///
/// Every attempted file spends one file slot before it is
/// read: an oversize file is deleted on its slot and a file
/// that cannot be read as text spends its slot too, so neither
/// can slip past the budget by failing to become a link. The
/// one exception is a file the byte budget defers: it spends
/// no slot, it only waits, because no work was done on it and
/// a fresh byte budget always fits a file no larger than the
/// link cap. A read that fails for an I/O error leaves the file
/// in place (a transient failure must not lose a link); a file
/// that is not valid UTF-8 can never parse, so it is dropped
/// like an oversize file.
fn drain_inbox(data_dir: &std::path::Path, budget: &mut InboxBudget) -> Vec<String> {
    let mut links = Vec::new();
    for path in collect_inbox_entries(&inbox_dir(data_dir)) {
        if budget.files == 0 {
            break;
        }
        // The size check rides on metadata, not a read: a file
        // larger than any valid link can never parse, so it is
        // dropped without being read, and a file that would
        // spend the rest of the byte budget waits for the next
        // frame instead of being read past the cap.
        let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) as usize;
        if size > MAX_LINK_LEN {
            budget.files -= 1;
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if budget.bytes < size {
            break;
        }
        budget.files -= 1;
        match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => {
                    budget.bytes -= text.len();
                    links.push(text);
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&path);
                }
            },
            Err(_) => {}
        }
    }
    links
}

/// Drops every inbox file unread: logout's counterpart to
/// clearing the parked link. A file left behind would be
/// drained by the next session's poll and could select a
/// matching chat or prefill an invite for the next account.
/// Uncapped on purpose: logout is not a frame, and a leftover
/// past the poll cap would survive it.
pub(crate) fn discard_link_inbox(data_dir: &std::path::Path) {
    let Ok(read) = std::fs::read_dir(inbox_dir(data_dir)) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "link") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Brings the window forward the way the tray restore does, so
/// a link clicked while the app sits in the tray opens the app
/// on the target instead of switching state behind a hidden
/// window.
fn raise_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

/// Parks a link on the app state until the live session can act
/// on it; the per-frame poll retries it.
fn park(app: &mut App, raw: &str) {
    app.services.pending_link = Some(raw.to_owned());
}

/// Applies one raw link to the app: parse, then act. A link
/// whose session is not ready yet is parked, not dropped; a
/// link that can never apply ends in exactly one notice.
fn apply_raw(app: &mut App, ctx: &egui::Context, raw: &str) {
    let Some(action) = parse_link(raw) else {
        app.shell.notice =
            Some(Notice::error("That link is not a WhatsHeaven link this build can open."));
        return;
    };
    if !app.session.live_mode {
        // Demo mode has no session and no real JIDs; dropping
        // the link silently would read as a broken handler.
        app.shell.notice =
            Some(Notice::info("Links open in the live client; the demo cannot follow them."));
        return;
    }
    match action {
        LinkAction::OpenChat { jid } => apply_open_chat(app, ctx, raw, &jid),
        LinkAction::JoinGroup { code } => apply_join_group(app, ctx, raw, &code),
    }
}

fn apply_open_chat(app: &mut App, ctx: &egui::Context, raw: &str, jid: &str) {
    let ready = app.session.live.as_ref().is_some_and(|session| session.synced_once);
    if !ready {
        park(app, raw);
        return;
    }
    let found = app
        .session
        .live
        .as_ref()
        .and_then(|session| session.jids.iter().find(|(_, j)| *j == jid).map(|(id, _)| *id));
    let Some(chat_id) = found else {
        app.shell.notice = Some(Notice::error(format!(
            "That link points at a chat this account does not have: {jid}"
        )));
        return;
    };
    // A locked chat stays behind the locked folder's gate; a
    // link must not route around it.
    let locked = app.chatlist.chats.iter().find(|c| c.id == chat_id).is_some_and(|c| c.locked);
    if locked && !app.session.folder_unlocked {
        app.shell.notice =
            Some(Notice::info("That chat sits in the locked folder; unlock the folder first."));
        return;
    }
    app.shell.screen = chat_link_screen(locked);
    app.select_chat_now(chat_id);
    raise_window(ctx);
}

/// The screen a followed chat link lands on. A locked chat
/// opens on the Locked screen: the shell re-locks the folder
/// gate on any frame spent on another screen, which would
/// close the just-opened conversation in the same frame it
/// opened. An unlocked chat opens on Chats as usual.
fn chat_link_screen(locked: bool) -> Screen {
    if locked {
        Screen::Locked
    } else {
        Screen::Chats
    }
}

fn apply_join_group(app: &mut App, ctx: &egui::Context, raw: &str, code: &str) {
    if app.session.live.is_none() {
        park(app, raw);
        return;
    }
    // The dialog is the confirmation: the link pre-fills it and
    // nothing joins until the user confirms there.
    app.panels.groups.join_link_input = format!("https://chat.whatsapp.com/{code}");
    app.panels.groups.join_preview = None;
    app.panels.groups.join_link_error = None;
    app.panels.groups.join_link_open = true;
    raise_window(ctx);
}

/// The per-frame link poll, called once per frame from the
/// hidden-window pass (`logic`), which runs before every
/// visible pass: the cold-start pending link first, then the
/// inbox files within the frame's budget. One call per frame
/// is what keeps the budget at eight files and 16 KiB.
pub(crate) fn poll_link_inbox(app: &mut App, ctx: &egui::Context) {
    if let Some(raw) = app.services.pending_link.take() {
        apply_raw(app, ctx, &raw);
    }
    // macOS URLs arrive as Apple Events, not argv: the
    // macos-url handler queues them, and they join the same
    // validated pipeline here.
    #[cfg(target_os = "macos")]
    for raw in macos_url::take_urls() {
        apply_raw(app, ctx, &raw);
    }
    let mut budget = InboxBudget::full();
    for raw in drain_inbox(&backend::data_dir(), &mut budget) {
        apply_raw(app, ctx, &raw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(raw: &str) -> Option<LinkAction> {
        parse_link(raw)
    }

    /// Writes `count` link files with `content` into `dir`'s
    /// inbox, named oldest-first, so the budget tests share
    /// one setup instead of repeating it.
    fn seed_inbox(dir: &std::path::Path, count: usize, content: &[u8]) {
        let inbox = inbox_dir(dir);
        std::fs::create_dir_all(&inbox).expect("inbox dir");
        for i in 0..count {
            std::fs::write(inbox.join(format!("link-{i:02}.link")), content)
                .expect("write a link file");
        }
    }

    const CHAT_LINK: &str = "whatsheaven://chat/6281234567890@s.whatsapp.net";

    #[test]
    fn accepts_user_and_group_chat_links() {
        assert_eq!(
            chat("whatsheaven://chat/6281234567890@s.whatsapp.net"),
            Some(LinkAction::OpenChat { jid: "6281234567890@s.whatsapp.net".to_owned() })
        );
        assert_eq!(
            chat("whatsheaven://chat/120207123456789012@g.us"),
            Some(LinkAction::OpenChat { jid: "120207123456789012@g.us".to_owned() })
        );
        assert_eq!(
            chat("whatsheaven://chat/628123456-1577888888@g.us"),
            Some(LinkAction::OpenChat { jid: "628123456-1577888888@g.us".to_owned() })
        );
    }

    #[test]
    fn accepts_the_legacy_scheme_and_case_variants() {
        assert!(parse_link("whatshaven://chat/6281234567890@s.whatsapp.net").is_some());
        assert!(parse_link("WhatsHeaven://chat/6281234567890@s.whatsapp.net").is_some());
        assert!(parse_link("whatsheaven://CHAT/6281234567890@s.whatsapp.net").is_some());
    }

    #[test]
    fn accepts_percent_encoded_jids_once() {
        assert_eq!(
            parse_link("whatsheaven://chat/6281234567890%40s.whatsapp.net"),
            Some(LinkAction::OpenChat { jid: "6281234567890@s.whatsapp.net".to_owned() })
        );
    }

    #[test]
    fn accepts_join_codes_and_invite_links() {
        let code = "AbC123xYz9876543210qWe";
        assert_eq!(
            parse_link(&format!("whatsheaven://join/{code}")),
            Some(LinkAction::JoinGroup { code: code.to_owned() })
        );
        assert_eq!(
            parse_link(&format!("whatsheaven://join/https://chat.whatsapp.com/{code}")),
            Some(LinkAction::JoinGroup { code: code.to_owned() })
        );
        assert_eq!(
            parse_link(&format!("https://chat.whatsapp.com/{code}")),
            Some(LinkAction::JoinGroup { code: code.to_owned() })
        );
    }

    #[test]
    fn rejects_unknown_schemes_hosts_and_shapes() {
        for raw in [
            "https://example.com/chat/6281234567890@s.whatsapp.net",
            "whatsheaven://channel/6281234567890@s.whatsapp.net",
            "whatsheaven://chat",
            "whatsheaven://chat/",
            "whatsheaven://chat/6281234567890@s.whatsapp.net/extra",
            "whatsheaven:chat/6281234567890@s.whatsapp.net",
            "whatsheaven://join/",
            "whatsheaven://join/short",
            "whatsheaven://join/has-dashes-and-dots.x",
            "",
            "whatsheaven://",
        ] {
            assert_eq!(parse_link(raw), None, "must reject {raw:?}");
        }
    }

    #[test]
    fn rejects_queries_fragments_credentials_and_secrets() {
        for raw in [
            "whatsheaven://chat/6281234567890@s.whatsapp.net?text=hi",
            "whatsheaven://chat/6281234567890@s.whatsapp.net#frag",
            "whatsheaven://user:pass@chat/6281234567890@s.whatsapp.net",
            "whatsheaven://chat:443/6281234567890@s.whatsapp.net",
            "whatsheaven://join/AbC123xYz9876543210qWe?token=secret",
        ] {
            assert_eq!(parse_link(raw), None, "must reject {raw:?}");
        }
    }

    #[test]
    fn rejects_bad_jids_and_control_characters() {
        for raw in [
            "whatsheaven://chat/alice@s.whatsapp.net",
            "whatsheaven://chat/6281234567890@example.com",
            "whatsheaven://chat/@s.whatsapp.net",
            "whatsheaven://chat/6281234567890@s.whatsapp.net ",
            "whatsheaven://chat/6281234\t567890@s.whatsapp.net",
            "whatsheaven://chat/%zz@s.whatsapp.net",
            "whatsheaven://chat/%2fetc@s.whatsapp.net",
        ] {
            assert_eq!(parse_link(raw), None, "must reject {raw:?}");
        }
    }

    #[test]
    fn rejects_oversize_links() {
        let raw = format!("whatsheaven://join/{}", "A".repeat(MAX_LINK_LEN));
        assert_eq!(parse_link(&raw), None);
    }

    #[test]
    fn capture_takes_only_scheme_prefixed_tokens_once() {
        let mut slot = None;
        capture_arg(&mut slot, "--demo");
        assert_eq!(slot, None);
        capture_arg(&mut slot, "whatshaven://join/AbC123xYz9876543210qWe");
        assert_eq!(slot.as_deref(), Some("whatshaven://join/AbC123xYz9876543210qWe"));
        capture_arg(&mut slot, "whatsheaven://chat/6281234567890@s.whatsapp.net");
        assert_eq!(
            slot.as_deref(),
            Some("whatshaven://join/AbC123xYz9876543210qWe"),
            "the first link wins"
        );
    }

    #[test]
    fn chat_links_land_locked_chats_on_the_locked_screen() {
        assert_eq!(chat_link_screen(true), Screen::Locked);
        assert_eq!(chat_link_screen(false), Screen::Chats);
    }

    #[test]
    fn windows_open_command_quotes_path_and_url() {
        assert_eq!(
            windows_open_command(std::path::Path::new(r"C:\Apps\whatsheaven.exe")),
            "\"C:\\Apps\\whatsheaven.exe\" \"%1\""
        );
    }

    /// The installer removes a scheme key on uninstall only
    /// while it still points at the installed copy: the portable
    /// executable registers the same keys for its own path, and
    /// an unconditional delete would take the portable copy's
    /// registration with the installed one.
    #[test]
    fn installer_only_removes_scheme_keys_pointing_at_the_install() {
        let iss = include_str!("../../../packaging/windows/whatsheaven.iss");
        // The word survives in a comment explaining why the flag is
        // gone; only a live flag on a registry line would delete.
        assert!(
            !iss.lines()
                .any(|line| line.contains("uninsdeletekey") && !line.trim_start().starts_with(';')),
            "no unconditional scheme-key delete survives in the installer"
        );
        assert!(
            iss.contains("CurUninstallStepChanged"),
            "uninstall cleans the scheme keys from the [Code] section"
        );
        assert!(
            iss.contains("RegDeleteKeyIncluding"),
            "the cleanup deletes the whole key tree when it owns it"
        );
        for scheme in SCHEMES {
            assert!(
                iss.contains(&format!("DeleteSchemeKeyIfInstalled('{scheme}')")),
                "uninstall checks the {scheme} key before deleting it"
            );
        }
    }

    /// The end-to-end inbox path against a temp data dir: a
    /// second process writes, the running app drains, and each
    /// link is delivered exactly once. An invalid link writes
    /// nothing at all.
    #[test]
    fn inbox_write_and_drain_delivers_each_link_once() {
        let dir =
            std::env::temp_dir().join(format!("whatsheaven-inbox-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(forward_link(&dir, "whatsheaven://chat/6281234567890@s.whatsapp.net"));
        assert!(forward_link(&dir, "whatshaven://join/AbC123xYz9876543210qWe"));
        assert!(!forward_link(&dir, "whatsheaven://chat/not-a-jid"));
        assert!(!forward_link(&dir, "https://example.com/whatever"));
        let drained = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(drained.len(), 2, "exactly the two valid links arrive: {drained:?}");
        assert!(drained.iter().any(|l| l.contains("chat/6281234567890")));
        assert!(drained.iter().any(|l| l.contains("join/AbC123")));
        assert!(drain_inbox(&dir, &mut InboxBudget::full()).is_empty(), "delivery is at-most-once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The per-frame drain is budgeted: eight files at most, and
    /// files past the budget wait for the next frame instead of
    /// being read, sorted, and processed in one frame.
    #[test]
    fn drain_inbox_caps_files_per_frame() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-budget-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 12, CHAT_LINK.as_bytes());
        let first = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(first.len(), 8, "one frame drains at most eight files: {}", first.len());
        let second = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(second.len(), 4, "the rest wait for the next frame");
        assert!(drain_inbox(&dir, &mut InboxBudget::full()).is_empty(), "delivery is at-most-once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The byte budget binds before the count cap: files of
    /// 3 KiB each stop the drain after five (15 KiB of 16 KiB),
    /// and the sixth waits for the next frame.
    #[test]
    fn drain_inbox_caps_bytes_per_frame() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-bytes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 6, "x".repeat(3000).as_bytes());
        let first = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(first.len(), 5, "the 16 KiB budget stops after five 3 KiB files");
        let second = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(second.len(), 1, "the rest waits for the next frame");
        assert!(drain_inbox(&dir, &mut InboxBudget::full()).is_empty(), "delivery is at-most-once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file larger than any valid link is dropped without
    /// being read: it can never parse, so reading it would only
    /// spend the frame's byte budget on junk.
    #[test]
    fn drain_inbox_drops_oversize_files_unread() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-oversize-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inbox = inbox_dir(&dir);
        std::fs::create_dir_all(&inbox).expect("inbox dir");
        std::fs::write(inbox.join("link-00.link"), "x".repeat(MAX_LINK_LEN + 1))
            .expect("write an oversize file");
        std::fs::write(
            inbox.join("link-01.link"),
            "whatsheaven://chat/6281234567890@s.whatsapp.net",
        )
        .expect("write a link file");
        let drained = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(drained.len(), 1, "only the valid link is returned");
        assert!(drained[0].contains("chat/6281234567890"));
        assert!(!inbox.join("link-00.link").exists(), "the oversize file is dropped");
        assert!(drain_inbox(&dir, &mut InboxBudget::full()).is_empty(), "delivery is at-most-once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A forwarded link wakes the app: the wake fires exactly
    /// when an inbox file is waiting, so a link that arrives
    /// while the window is hidden requests the repaint that
    /// runs the hidden-window pass, and an empty inbox
    /// requests nothing.
    #[test]
    fn inbox_file_wakes_the_app() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-wake-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = egui::Context::default();
        // A fresh context carries egui's own initial repaint
        // requests: run empty frames until they settle before
        // the flag is read.
        for _ in 0..10 {
            if !ctx.has_requested_repaint() {
                break;
            }
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(!ctx.has_requested_repaint(), "the settled context starts quiet");
        assert!(!wake_for_inbox(&ctx, &dir), "an empty inbox requests no wake");
        assert!(!ctx.has_requested_repaint(), "no wake without a file");
        assert!(forward_link(&dir, "whatsheaven://chat/6281234567890@s.whatsapp.net"));
        assert!(wake_for_inbox(&ctx, &dir), "a waiting file requests the wake");
        assert!(ctx.has_requested_repaint(), "the wake reaches the context");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Attempted files spend a file slot even when they never
    /// become a link: twelve oversize files are deleted eight
    /// in one drain, not all twelve, and the rest wait for the
    /// next frame.
    #[test]
    fn drain_inbox_counts_oversize_files_against_the_budget() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-oversize-budget-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 12, "x".repeat(MAX_LINK_LEN + 1).as_bytes());
        let inbox = inbox_dir(&dir);
        let mut budget = InboxBudget::full();
        let drained = drain_inbox(&dir, &mut budget);
        assert!(drained.is_empty(), "oversize files never become links");
        let left = std::fs::read_dir(&inbox).map(|entries| entries.count()).unwrap_or(0);
        assert_eq!(left, 4, "one drain deletes at most eight attempted files");
        let drained = drain_inbox(&dir, &mut InboxBudget::full());
        assert!(drained.is_empty(), "oversize files never become links");
        assert!(
            std::fs::read_dir(&inbox).map(|mut e| e.next().is_none()).unwrap_or(true),
            "a fresh frame's budget takes the rest"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that cannot be read as text still spends its
    /// attempt: eight unreadable files leave a ninth valid link
    /// waiting for the next frame instead of letting the
    /// unreadable files be retried past the budget.
    #[test]
    fn drain_inbox_counts_unreadable_files_against_the_budget() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-unreadable-budget-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 8, &[0xff, 0xfe, 0xfd]);
        let inbox = inbox_dir(&dir);
        std::fs::write(inbox.join("link-08.link"), CHAT_LINK).expect("write a link file");
        let mut budget = InboxBudget::full();
        let drained = drain_inbox(&dir, &mut budget);
        assert!(drained.is_empty(), "no link is returned while the budget is spent");
        assert!(inbox.join("link-08.link").exists(), "the valid link waits");
        assert!(
            !inbox.join("link-00.link").exists(),
            "an unreadable file is dropped, it can never parse"
        );
        let drained = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(drained.len(), 1, "the next frame's budget takes the valid link");
        assert!(drained[0].contains("chat/6281234567890"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The budget is spent once per frame, not once per poll:
    /// a second drain on the same budget takes nothing, while
    /// a fresh budget takes the rest.
    #[test]
    fn drain_inbox_shares_one_budget_across_polls() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-shared-budget-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 12, CHAT_LINK.as_bytes());
        let mut budget = InboxBudget::full();
        let first = drain_inbox(&dir, &mut budget);
        assert_eq!(first.len(), 8, "one frame drains at most eight files");
        let second = drain_inbox(&dir, &mut budget);
        assert!(second.is_empty(), "the same frame's budget is already spent");
        let third = drain_inbox(&dir, &mut InboxBudget::full());
        assert_eq!(third.len(), 4, "a fresh frame's budget takes the rest");
        assert!(drain_inbox(&dir, &mut InboxBudget::full()).is_empty(), "delivery is at-most-once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One poll lists at most thirty-two inbox entries,
    /// however large the backlog: the sort stays bounded and
    /// the rest wait for later polls.
    #[test]
    fn inbox_listing_is_capped_per_poll() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-list-cap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 300, CHAT_LINK.as_bytes());
        let listed = collect_inbox_entries(&inbox_dir(&dir));
        assert_eq!(listed.len(), 32, "one poll lists at most thirty-two entries");
        assert!(
            listed.windows(2).all(|pair| pair[0] <= pair[1]),
            "the listed entries are oldest first"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Logout's discard drops every inbox file unread: valid
    /// links, oversize junk, and files past the poll cap alike.
    #[test]
    fn discard_link_inbox_drops_everything_unread() {
        let dir = std::env::temp_dir()
            .join(format!("whatsheaven-inbox-discard-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_inbox(&dir, 40, CHAT_LINK.as_bytes());
        let inbox = inbox_dir(&dir);
        std::fs::write(inbox.join("other.txt"), "not a link").expect("write a bystander");
        discard_link_inbox(&dir);
        assert!(
            !inbox_has_files(&dir),
            "no link file survives the discard, past the poll cap or not"
        );
        assert!(inbox.join("other.txt").exists(), "a non-link file is left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
