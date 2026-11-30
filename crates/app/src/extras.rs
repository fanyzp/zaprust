//! Host-side glue for the native features and rich messaging:
//! persisted feature state, settings persistence, preview
//! workers, and the per-frame expiry tick.

use std::path::PathBuf;

use core::model::{Message, MessageKind};

use crate::state::{now_unix, App, Notice};

/// The settings document's format stamp: every
/// save from this build on writes it as `doc_version`, and its
/// absence marks a document written by a build from before
/// the stamp existed. The loader draws the tray-residence
/// migration line on it (see `App::apply_settings_document`).
/// Bump it when a future migration needs a newer line.
pub(crate) const SETTINGS_DOC_VERSION: u64 = 1;

/// Messages arriving from GIPHY worker threads.
pub(crate) enum GiphyMsg {
    /// Trending/search results.
    Items(Result<Vec<giphy::GifItem>, String>),
    /// One decoded preview image: (preview URL, PNG/JPEG bytes).
    Preview(String, Vec<u8>),
}

/// One sticker preview decoded by a worker thread: the file it
/// belongs to, the file's stamp when the worker read it, and the
/// tile-sized RGBA pixels (None when the file could not be read
/// or decoded). The draw path never decodes; it only queues
/// requests and binds the textures this message produces.
pub(crate) struct StickerPreviewMsg {
    /// Sticker file the preview belongs to.
    pub(crate) path: PathBuf,
    /// The file's stamp at read time; a failure is remembered
    /// against it, so a replaced file is retried and an unchanged
    /// one is not.
    pub(crate) stamp: Option<StickerFileStamp>,
    /// Decoded RGBA pixels and their [width, height], or None
    /// when the read or decode failed.
    pub(crate) pixels: Option<(Vec<u8>, [usize; 2])>,
}

/// One finished live-media download: the MP4 bytes for a GIF send,
/// targeted at the chat that was open when the user clicked.
pub(crate) struct MediaFetchResult {
    /// Live chat JID the media belongs to.
    pub(crate) jid: String,
    /// GIF title, used as the video caption.
    pub(crate) title: String,
    /// Downloaded bytes, or the fetch error.
    pub(crate) result: Result<Vec<u8>, String>,
}

/// Directory holding per-feature JSON state files. The folder
/// name predates the native overhaul (it was the plugin-state
/// directory); it is kept so existing state files stay in
/// place across the upgrade.
pub(crate) fn feature_state_dir() -> PathBuf {
    backend::data_dir().join("plugin-state")
}

/// Reads a state file's text, tolerating a missing file.
fn read_state_file(name: &str) -> Option<String> {
    read_json_file(&feature_state_dir().join(name))
}

fn read_json_file(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    // A file that exists but does not parse as JSON is corrupt
    // (torn write, disk trouble). Quarantine it aside and behave as
    // if it were absent, instead of silently defaulting over the
    // only copy of the user's data.
    if !text.trim().is_empty() && serde_json::from_str::<serde_json::Value>(&text).is_err() {
        let aside = path.with_extension(format!("corrupt-{}", now_unix()));
        let _ = std::fs::rename(path, &aside);
        tracing::warn!("quarantined corrupt state file: {}", path.display());
        return None;
    }
    Some(text)
}

fn write_json_file(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    write_file_atomic(path, text.as_bytes());
}

/// Atomic file replacement: write a sibling temp file, flush it to
/// disk, then rename over the target. A crash or power loss mid-save
/// can no longer leave a torn file behind; the
/// rename is atomic on both Unix and Windows for same-directory
/// paths.
pub(crate) fn write_file_atomic(path: &std::path::Path, bytes: &[u8]) {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        // These files carry user content (settings and
        // feature state): owner-only on Unix, asserted
        // on the temp before any bytes land and inherited by the
        // target through the rename.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Whether a live message body is media-only, as a pure
/// predicate so it is testable without a window or a backend.
///
/// The old check called any body wrapped in brackets media, so
/// a plain "[lol]" was skipped. The backends only ever produce
/// a small set of bracketed labels for a message with no text
/// of its own: the fake backend labels sent media "[photo]",
/// "[video]", "[voice note]", "[document]" and "[sticker]",
/// and the real backend summarizes a non-text payload by its
/// kind (its caption, or a label such as "Photo"). Both
/// producers pair the
/// label with a non-Text kind, so a genuine text message is
/// never media-only, even when its text matches a label. Media
/// from the fake scripted set carries an empty body instead of
/// a label, so that case counts too; media with a caption
/// carries the caption as its body and is answered on that text.
#[must_use]
/// The localized label for one disappearing-messages duration
/// (`0` reads "Off"). Shared by the info-dock options and the
/// system notice, so the two always name a duration the same way.
pub(crate) fn ephemeral_duration_label(duration_secs: u32) -> String {
    match duration_secs {
        0 => crate::i18n::t("profile.disappearing_off"),
        86_400 => crate::i18n::t("profile.duration_24h"),
        604_800 => crate::i18n::t("profile.duration_7d"),
        7_776_000 => crate::i18n::t("profile.duration_90d"),
        _ => crate::i18n::tf("profile.duration_seconds", "count", &duration_secs.to_string()),
    }
}

/// The system-notice text announcing a disappearing-timer change.
pub(crate) fn disappearing_notice_text(duration_secs: u32) -> String {
    if duration_secs == 0 {
        crate::i18n::t("conversation.disappearing_off_notice")
    } else {
        crate::i18n::tf(
            "conversation.disappearing_set",
            "duration",
            &ephemeral_duration_label(duration_secs),
        )
    }
}

/// One media-picker tab contributed by a native feature, as the
/// picker strip sees it.
pub(crate) struct PickerTab {
    /// Tab id ("gif", "stickers").
    pub(crate) tab_id: String,
    /// Tab label shown in the picker strip.
    pub(crate) label: String,
}

/// The pure core of the guarded expiry clock: the
/// effective now is the anchor plus real elapsed time; the
/// wall clock may raise it by at most a 300 second slack
/// (ordinary clock corrections), never by the size of a jump,
/// and it never runs backwards from the anchor line.
pub(crate) fn guarded_expiry_now(anchor_wall: u64, elapsed_secs: u64, wall_now: u64) -> u64 {
    let monotonic = anchor_wall.saturating_add(elapsed_secs);
    let capped_wall = monotonic.saturating_add(300);
    monotonic.max(wall_now.min(capped_wall)).max(anchor_wall)
}

impl App {
    /// The media picker's tabs (GIF search, Stickers). The host
    /// renders the strip from this list and each tab's content
    /// by tab id; both tabs are always present (the features
    /// are built in, with no switches).
    pub(crate) fn picker_tabs() -> Vec<PickerTab> {
        vec![
            PickerTab { tab_id: giphy::TAB_ID.to_owned(), label: "GIF".to_owned() },
            PickerTab { tab_id: stickers::TAB_ID.to_owned(), label: "Stickers".to_owned() },
        ]
    }

    /// Loads persisted settings + feature state from the data dir.
    pub(crate) fn load_persisted_state(&mut self) {
        let mut had_giphy = false;
        let dir = backend::data_dir();
        if let Some(text) = read_json_file(&dir.join("settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                had_giphy = self.apply_settings_document(&v);
            }
        }
        // The my-profile seed ran above (or the settings file does
        // not exist yet, in which case the defaults ARE the seed):
        // either way the editor must never overwrite the state
        // with defaults after this point.
        self.my_profile.seeded = true;
        // The settings load parks every composer draft by chat
        // id, the open chat's included; the composer holds the
        // open one directly, so move it over before any chat
        // switch can park state again.
        self.restore_open_draft();
        self.migrate_legacy_plugin_state(had_giphy);
    }

    /// Applies one parsed settings document to the app state:
    /// the load half of the settings round trip, exactly what
    /// [`App::load_persisted_state`] runs over settings.json.
    /// Split out so tests can run a document produced by
    /// [`App::settings_json`] through the real load path without
    /// touching the real data dir. Returns whether the document
    /// carried GIF preferences (the legacy migration only seeds
    /// what the document does not carry). Keys this build no
    /// longer writes (a stored "seed" or "features" entry from
    /// before) are ignored, never an error.
    pub(crate) fn apply_settings_document(&mut self, v: &serde_json::Value) -> bool {
        let mut had_giphy = false;
        self.read_receipts = v["read_receipts"].as_bool().unwrap_or(true);
        self.enter_sends = v["enter_sends"].as_bool().unwrap_or(true);
        self.spell_check = v["spell_check"].as_bool().unwrap_or(true);
        if let Some(words) = v["spell_personal"].as_array() {
            self.spell_personal =
                words.iter().filter_map(|w| w.as_str().map(ToOwned::to_owned)).collect();
            self.spell_personal_text = self.spell_personal.join(", ");
        }
        self.keep_archived = v["keep_archived"].as_bool().unwrap_or(true);
        self.default_ephemeral_secs = v["default_ephemeral_secs"].as_u64().unwrap_or(0) as u32;
        self.chat_doodle = v["chat_doodle"].as_bool().unwrap_or(true);
        self.typing_indicators = v["typing_indicators"].as_bool().unwrap_or(true);
        self.link_previews = v["link_previews"].as_bool().unwrap_or(true);
        if let Some(s) = v["saturation"].as_f64() {
            self.saturation = s as f32;
        }
        if let Some(c) = v["contrast"].as_f64() {
            self.contrast = c as f32;
        }
        if let Some(z) = v["zoom_percent"].as_u64() {
            // The same clamp the Appearance control
            // applies, so a hand-edited file cannot push
            // the render scale outside the offered range.
            self.zoom_percent = (z as u32).clamp(80, 120);
        }
        // The theme choice: ThemeId's own deserialization
        // maps retired palette names and anything unrecognized
        // onto Dark instead of failing, so any string the file
        // carries loads; a non-string value keeps the current
        // choice.
        if let Some(theme) = v
            .get("theme")
            .and_then(|raw| serde_json::from_value::<core::theme::ThemeId>(raw.clone()).ok())
        {
            self.theme_choice = theme;
        }
        // The active preset: a shipped preset's id activates it;
        // an unknown or stale name degrades to no-preset, never a
        // failed load. A document written before presets existed
        // may carry a preset's name in the theme field itself
        // (older versions stored "Nord" there and degraded it to
        // Dark); that name now activates the real preset.
        self.theme_preset = match v.get("theme_preset") {
            Some(raw) => {
                raw.as_str().and_then(core::theme::ThemePreset::by_id).map(|p| p.id().to_owned())
            }
            None => v
                .get("theme")
                .and_then(serde_json::Value::as_str)
                .and_then(core::theme::ThemePreset::by_id)
                .map(|p| p.id().to_owned()),
        };
        self.notify_messages = v["notify_messages"].as_bool().unwrap_or(true);
        self.notify_groups = v["notify_groups"].as_bool().unwrap_or(true);
        self.notify_sound = v["notify_sound"].as_bool().unwrap_or(true);
        // The constructor default is false (message text
        // in OS notifications is the privacy-sensitive
        // behavior), so the loader fallback must agree: a
        // settings file written without this key must not
        // silently turn previews on.
        self.notify_preview = v["notify_preview"].as_bool().unwrap_or(false);
        // The lock code's persisted parts: salt and digest
        // only, never the code (see core::lockcode). A
        // malformed pair loads as no code, the state every
        // surface treats as "no code set". The app lock arms
        // at start only when both a code and the switch are
        // present: a settings file that lost its code must
        // not lock the owner out of a gate nothing can open
        // (the logout recovery exists for a forgotten code,
        // not for a vanished one).
        self.lock_code = match (v["lock_salt"].as_str(), v["lock_hash"].as_str()) {
            (Some(salt), Some(hash)) => core::lockcode::LockCode::from_parts(salt, hash),
            _ => None,
        };
        self.app_lock_enabled =
            v["app_lock_enabled"].as_bool().unwrap_or(false) && self.lock_code.is_some();
        if self.app_lock_enabled {
            self.app_locked_now = true;
        }
        // Tray residence is on by default: the constructor
        // default is true, so the
        // loader fallback must agree; a settings file written
        // without this key must not silently turn it off. A
        // stored false is honored only from a stamped
        // document: builds before the stamp
        // emitted the key unconditionally from a default-off
        // constructor and rewrote the document on ordinary
        // settings changes, so an unstamped false is the old
        // default persisted by accident, not a choice, and it
        // reads as unset. A stamped false is a choice this
        // build's user actually made, and it keeps winning.
        let stamped = v["doc_version"].as_u64().is_some_and(|n| n >= SETTINGS_DOC_VERSION);
        self.tray_residence = match v["tray_residence"].as_bool() {
            Some(stored) if stamped => stored,
            _ => true,
        };
        // Legacy blocked-contact copy: older builds
        // persisted the blocked set here, as
        // chat ids; the set's home is now the encrypted
        // archive (see `App::start_live`, which migrates
        // this copy into the store on the first live
        // start and never writes it back: settings_json
        // no longer emits the field, so the next settings
        // save scrubs it from this file). Reading it here
        // keeps the panel's pre-connect display working
        // until that migration runs. Chat ids are stored,
        // not JIDs: the panel reasons in ids.
        if let Some(blocked) = v["blocked_chats"].as_array() {
            self.blocked_chats = blocked.iter().filter_map(serde_json::Value::as_u64).collect();
        }
        if let Some(m) = v["motion"].as_str() {
            self.motion = crate::motion::MotionSetting::from_str_or_full(m);
        }
        if let Some(l) = v["language"].as_str() {
            self.language = l.to_owned();
            // Under test, App::new runs in many suites that
            // do not care about the developer's real
            // settings.json; applying it here flips the
            // global locale under the i18n tests' feet.
            // Real launches always apply it.
            if !cfg!(test) {
                crate::i18n::set_locale(l);
            }
        }
        if let Some(u) = v["update_last_check"].as_u64() {
            self.update.last_check = u;
        }
        self.update.auto_check = v["update_auto_check"].as_bool().unwrap_or(true);
        // "My profile" identity: seed the editor state
        // once from the persisted keys. In live mode these
        // are only a cache of the last account read-back
        // (the editor shows its loading state until the
        // fresh read-back lands, so the cache is never
        // presented as the account's current values); in
        // demo mode they are the values themselves. Absent
        // keys leave the defaults (empty name/about, no
        // photo).
        if let Some(n) = v["my_name"].as_str() {
            self.my_profile.name = n.to_owned();
        }
        if let Some(a) = v["my_about"].as_str() {
            self.my_profile.about = a.to_owned();
        }
        if let Some(p) = v["my_photo_path"].as_str() {
            if !p.is_empty() {
                self.my_profile.photo_path = Some(p.to_owned());
            }
        }
        // Composer drafts, parked per chat id: the document
        // the writer produces composes the parked map plus the
        // open chat's draft under its own id, and the load puts
        // them all back in the parked map (the open chat's is
        // moved into the composer by restore_open_draft, at the
        // end of the settings load). Whitespace-only entries
        // carry no draft and are skipped, the parking rule in
        // switch_composer_chat applied on the way in.
        if let Some(drafts) = v["drafts"].as_object() {
            for (id, text) in drafts {
                if let (Ok(id), Some(text)) = (id.parse::<u64>(), text.as_str()) {
                    if !text.trim().is_empty() {
                        self.composer.chat_drafts.insert(id, text.to_owned());
                    }
                }
            }
        }
        if let Some(g) = v["giphy_prefs"].as_object() {
            had_giphy = true;
            self.giphy_prefs = g.clone();
        }
        had_giphy
    }

    /// Moves the open chat's draft out of the parked map into
    /// the composer. The settings load parks every draft by
    /// chat id, the open chat's included, but the composer
    /// holds the open one directly (and the chat list reads it
    /// from there for the selected row). Runs at the end of the
    /// settings load, before any chat switch can park state
    /// again. A draft the constructor already placed (the
    /// --demo-draft QA hook) wins; the parked copy then stays
    /// parked and resurfaces on the next switch back.
    pub(crate) fn restore_open_draft(&mut self) {
        if self.composer.draft.is_empty() {
            if let Some(draft) = self.composer.chat_drafts.remove(&self.selected_chat) {
                self.composer.draft = draft;
            }
        }
    }

    /// The drafts value of the settings document: every parked
    /// per-chat draft plus the open chat's draft under the
    /// selected chat's id, keyed by chat id as a string (JSON
    /// object keys are strings). Whitespace-only drafts carry
    /// nothing worth restoring and are left out, the parking
    /// rule in switch_composer_chat applied on the way out.
    fn drafts_document(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (id, draft) in &self.composer.chat_drafts {
            if !draft.trim().is_empty() {
                map.insert(id.to_string(), serde_json::Value::String(draft.clone()));
            }
        }
        if !self.composer.draft.trim().is_empty() {
            map.insert(
                self.selected_chat.to_string(),
                serde_json::Value::String(self.composer.draft.clone()),
            );
        }
        serde_json::Value::Object(map)
    }

    /// One-time migration from the pre-native plugin bookkeeping:
    /// the per-plugin settings file seeds the GIF preferences.
    /// Runs only when the native settings carry no value yet,
    /// so it never overrides a choice made in the native
    /// Settings. The install book is not migrated: the features
    /// it switched are built in now, so there
    /// is no flag left for it to seed.
    fn migrate_legacy_plugin_state(&mut self, had_giphy: bool) {
        if let Some(text) = read_state_file("plugin-settings.json") {
            if let Ok(all) =
                serde_json::from_str::<std::collections::BTreeMap<String, serde_json::Value>>(&text)
            {
                if !had_giphy {
                    if let Some(g) = all.get("giphy").and_then(|v| v.as_object()) {
                        self.giphy_prefs = g.clone();
                    }
                }
            }
        }
    }

    /// Persists the settings the user can change (privacy toggles,
    /// appearance fine-tuning, feature configuration).
    pub(crate) fn persist_settings(&self) {
        write_json_file(
            &backend::data_dir().join("settings.json"),
            &self.settings_json().to_string(),
        );
    }

    /// The settings document exactly as [`App::persist_settings`]
    /// writes it. Split out so tests can verify what a state
    /// change puts on disk without touching the real data dir.
    pub(crate) fn settings_json(&self) -> serde_json::Value {
        serde_json::json!({
            // The format stamp, written on every save from
            // this build on: its absence is how
            // the loader knows a document predates the stamp
            // and which of its stored values are ambient
            // rather than chosen (see the tray rule in
            // `apply_settings_document`).
            "doc_version": SETTINGS_DOC_VERSION,
            "read_receipts": self.read_receipts,
            "enter_sends": self.enter_sends,
            "spell_check": self.spell_check,
            "spell_personal": self.spell_personal,
            "keep_archived": self.keep_archived,
            "default_ephemeral_secs": self.default_ephemeral_secs,
            "chat_doodle": self.chat_doodle,
            "typing_indicators": self.typing_indicators,
            "link_previews": self.link_previews,
            "saturation": self.saturation,
            "contrast": self.contrast,
            "zoom_percent": self.zoom_percent,
            "theme": self.theme_choice,
            "theme_preset": self.theme_preset,
            "drafts": self.drafts_document(),
            // No "seed" here: the built-in
            // schemes are fixed palettes from the canonical
            // seed constant, so there is no user seed to write.
            // Omitting the key also scrubs the stored copy
            // older builds wrote, on the next save; the loader
            // tolerates a stored key by ignoring it.
            "notify_messages": self.notify_messages,
            "notify_groups": self.notify_groups,
            "notify_sound": self.notify_sound,
            "notify_preview": self.notify_preview,
            // The lock code's verifier parts (salt + digest;
            // the code itself is never written anywhere), the
            // app-lock switch, and the tray switch. The lock
            // keys are omitted entirely when no code is set, so
            // removing the code removes its trace.
            "lock_salt": self.lock_code.as_ref().map(|c| c.salt()),
            "lock_hash": self.lock_code.as_ref().map(|c| c.digest()),
            "app_lock_enabled": self.app_lock_enabled,
            "tray_residence": self.tray_residence,
            // No "blocked_chats" here: the set persists in the
            // encrypted archive store, not in this plaintext file.
            // Omitting the field also scrubs
            // the legacy copy older builds wrote, on the next
            // save.
            "motion": self.motion.as_str(),
            "language": self.language,
            "update_last_check": self.update.last_check,
            "update_auto_check": self.update.auto_check,
            // No "features" here: the features
            // are built in with no switches, so there are no
            // flags to write; a stored key from older builds is
            // ignored by the loader and scrubbed on this save.
            "giphy_prefs": self.giphy_prefs,
            "my_name": self.my_profile.name,
            "my_about": self.my_profile.about,
            "my_photo_path": self.my_profile.photo_path,
        })
    }

    /// Polls all worker channels (GIPHY, staged sends).
    /// Called every frame from the shell.
    pub(crate) fn poll_workers(&mut self, ctx: &egui::Context) {
        // Link previews preference: the backend does the fetch,
        // so the persisted value has to reach the running
        // session. Hand it over once per session and once per
        // change; while no session runs the marker stays unset,
        // so the next session is told on its first frame.
        if self.live.is_some() {
            if self.link_previews_synced != Some(self.link_previews) {
                // The synced mark stands only when the handover
                // actually left, so a later frame
                // retries a failed dispatch.
                if self.send_backend_outcome(backend::BackendCommand::SetLinkPreviews {
                    enabled: self.link_previews,
                }) {
                    self.link_previews_synced = Some(self.link_previews);
                }
            }
        } else if self.link_previews_synced.is_some() {
            self.link_previews_synced = None;
        }
        // Chat export: the worker wrote the file (or failed);
        // the outcome is reported via the notice banner.
        if let Some(rx) = &self.export_rx {
            match rx.try_recv() {
                Ok(Ok(path)) => {
                    self.notice =
                        Some(Notice::info(format!("Chat exported to {}", path.display())));
                    self.export_rx = None;
                }
                Ok(Err(e)) => {
                    self.notice = Some(Notice::error(format!("Export failed: {e}")));
                    self.export_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    // The worker died without reporting: the
                    // export did not happen, and leaving the
                    // Busy notice standing would claim otherwise
                    // forever.
                    self.notice =
                        Some(Notice::error("Export failed: the export worker stopped.".to_owned()));
                    self.export_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        // ZIP export (section 25): drive the attachment
        // collection one step per frame (issue, watchdog,
        // finish), and report the writer's result the same way
        // the Markdown export reports its own.
        if self.zip_gather.is_some() {
            self.zip_gather_advance(ctx.input(|i| i.time));
        }
        if let Some(rx) = &self.zip_export_rx {
            match rx.try_recv() {
                Ok(Ok(path)) => {
                    self.notice = Some(Notice::info(format!(
                        "Chat exported with media to {}",
                        path.display()
                    )));
                    self.zip_export_rx = None;
                }
                Ok(Err(e)) => {
                    self.notice = Some(Notice::error(format!("Export failed: {e}")));
                    self.zip_export_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.notice =
                        Some(Notice::error("Export failed: the export worker stopped.".to_owned()));
                    self.zip_export_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        // GIPHY results: drain the channel first (ending the
        // borrow), then apply.
        if self.picker.giphy_rx.is_some() {
            let mut drained: Vec<GiphyMsg> = Vec::new();
            let mut disconnected = false;
            if let Some(rx) = &self.picker.giphy_rx {
                loop {
                    match rx.try_recv() {
                        Ok(msg) => drained.push(msg),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
            }
            let mut failed = false;
            let mut replaced = false;
            let mut saw_items = false;
            for msg in drained {
                match msg {
                    GiphyMsg::Items(Ok(items)) => {
                        saw_items = true;
                        self.picker.giphy_items = items;
                        // A result has arrived, even an empty
                        // one: the tab stops reading as loading.
                        self.picker.giphy_responded = true;
                        self.picker.giphy_rejected = false;
                        replaced = self.load_visible_giphy_previews(ctx);
                    }
                    GiphyMsg::Items(Err(e)) => {
                        saw_items = true;
                        // An error is a response too: the wait
                        // is over, whatever it brought.
                        self.picker.giphy_responded = true;
                        if e.contains("401") || e.contains("403") {
                            self.picker.giphy_rejected = true;
                        }
                        self.notice = Some(Notice::error(format!("GIF: {e}")));
                        failed = true;
                    }
                    GiphyMsg::Preview(url, bytes) => {
                        if let Some(img) = decode_image_limited(&bytes) {
                            let rgba = img.to_rgba8();
                            let size = [rgba.width() as usize, rgba.height() as usize];
                            let color =
                                egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                            let handle = ctx.load_texture(
                                format!("giphy-{url}"),
                                color,
                                egui::TextureOptions::LINEAR,
                            );
                            self.picker.giphy_textures.insert(url, handle);
                        }
                    }
                }
            }
            if disconnected && !saw_items && !self.picker.giphy_responded {
                // The fetch worker died without reporting (a
                // panic, a spawn that never started): the wait
                // is over, so end it with an error, exactly as
                // the media fetch poll below does, instead of
                // leaving the tab on its loading row forever.
                // The preview worker cannot land here: it only
                // starts after an Items result has set
                // giphy_responded, so its disconnect is the
                // ordinary end of a preview batch.
                self.picker.giphy_responded = true;
                self.notice = Some(Notice::error("GIF: the fetch worker stopped.".to_owned()));
            }
            if failed || (disconnected && !replaced) {
                self.picker.giphy_rx = None;
            }
        }
        // Live GIF send: the MP4 download finished (or failed).
        if self.picker.media_fetch_rx.is_some() {
            let mut results: Vec<MediaFetchResult> = Vec::new();
            let mut disconnected = false;
            if let Some(rx) = &self.picker.media_fetch_rx {
                loop {
                    match rx.try_recv() {
                        Ok(msg) => results.push(msg),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
            }
            let landed = !results.is_empty() || disconnected;
            let any_results = !results.is_empty();
            for done in results {
                match done.result {
                    Ok(bytes) => self.complete_live_gif_send(&done.jid, &done.title, bytes),
                    Err(e) => self.notice = Some(Notice::error(format!("GIF: {e}"))),
                }
            }
            if disconnected && !any_results {
                // The worker died without reporting:
                // an error outcome, never a silent clear.
                self.notice = Some(Notice::error("GIF: the fetch worker stopped.".to_owned()));
            }
            if landed {
                // The fetch landed: a success leaves no notice
                // of its own, so the Busy marker from the send's
                // start goes with it (an error already replaced
                // it above and is not touched).
                self.clear_busy_notice();
            }
            if disconnected {
                self.picker.media_fetch_rx = None;
            }
        }
        // Staged album sends: files the send worker has read.
        self.poll_staged_send();
        // Sticker previews: workers read and decode off the UI
        // thread; here the finished pixels are only uploaded,
        // and failures go into the negative cache so the picker
        // does not queue them again.
        if self.picker.sticker_rx.is_some() {
            let mut drained: Vec<StickerPreviewMsg> = Vec::new();
            if let Some(rx) = &self.picker.sticker_rx {
                loop {
                    match rx.try_recv() {
                        Ok(msg) => drained.push(msg),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    }
                }
            }
            for msg in drained {
                self.picker.sticker_pending.remove(&msg.path);
                match msg.pixels {
                    Some((rgba, size)) => {
                        let name = msg
                            .path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let color = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                        let handle = ctx.load_texture(
                            format!("sticker-{name}"),
                            color,
                            egui::TextureOptions::LINEAR,
                        );
                        self.picker.sticker_textures.insert(msg.path.clone(), handle);
                        self.picker.sticker_failures.forget(&msg.path);
                    }
                    None => self.picker.sticker_failures.record(&msg.path, msg.stamp),
                }
            }
        }
    }

    /// Starts a GIPHY trending fetch (worker thread).
    pub(crate) fn start_giphy_trending(&mut self) {
        self.start_giphy_fetch(None);
    }

    /// Starts a GIPHY search fetch (worker thread).
    pub(crate) fn start_giphy_search(&mut self) {
        let q = self.picker.giphy_query.trim().to_owned();
        if !q.is_empty() {
            self.start_giphy_fetch(Some(q));
        }
    }

    fn start_giphy_fetch(&mut self, query: Option<String>) {
        if self.picker.giphy_rx.is_some() {
            return;
        }
        // A new fetch is in flight: until its result lands, an
        // empty item list reads as loading again.
        self.picker.giphy_responded = false;
        let mut pool = self.credentials.pool_for(giphy::KEY_SLOT);
        let stored = self.giphy_prefs.clone();
        let (limit, rating) = giphy::fetch_params(&stored);
        let (tx, rx) = std::sync::mpsc::channel::<GiphyMsg>();
        std::thread::Builder::new()
            .name("zaprust-giphy".to_owned())
            .spawn(move || {
                let result = match &query {
                    Some(q) => giphy::search(&mut pool, q, limit, &rating, now_unix()),
                    None => giphy::trending(&mut pool, limit, &rating, now_unix()),
                };
                let _ = tx.send(GiphyMsg::Items(result.map_err(|e| e.to_string())));
            })
            .ok();
        self.picker.giphy_rx = Some(rx);
    }

    /// Fetches preview images for the current GIF items that have
    /// no texture yet (worker thread per batch). Returns true when
    /// a new worker channel replaced `giphy_rx`.
    pub(crate) fn load_visible_giphy_previews(&mut self, ctx: &egui::Context) -> bool {
        let _ = ctx;
        let missing: Vec<String> = self
            .picker
            .giphy_items
            .iter()
            .map(|i| i.preview_url.clone())
            .filter(|u| !self.picker.giphy_textures.contains_key(u))
            .collect();
        if missing.is_empty() {
            return false;
        }
        let (tx, rx) = std::sync::mpsc::channel::<GiphyMsg>();
        std::thread::Builder::new()
            .name("zaprust-giphy-previews".to_owned())
            .spawn(move || {
                for url in missing {
                    if let Ok(bytes) = giphy::fetch_preview(&url) {
                        let _ = tx.send(GiphyMsg::Preview(url, bytes));
                    }
                }
            })
            .ok();
        self.picker.giphy_rx = Some(rx);
        true
    }

    /// Queues sticker files for preview decoding on a worker
    /// thread (the GIPHY preview pattern): the worker reads and
    /// decodes each file at tile size and reports back through
    /// the shared channel drained in `poll_workers`. Called from
    /// the sticker tab's draw with the stickers that have no
    /// texture, no remembered failure and no decode in flight;
    /// the draw path itself never reads or decodes.
    pub(crate) fn request_sticker_previews(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.picker.sticker_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<StickerPreviewMsg>();
            self.picker.sticker_tx = Some(tx);
            self.picker.sticker_rx = Some(rx);
        }
        let Some(tx) = self.picker.sticker_tx.clone() else {
            return;
        };
        for path in &paths {
            self.picker.sticker_pending.insert(path.clone());
        }
        let queued = paths.clone();
        let spawned = std::thread::Builder::new()
            .name("zaprust-sticker-previews".to_owned())
            .spawn(move || {
                for path in paths {
                    let stamp = StickerFileStamp::of(&path);
                    let pixels =
                        std::fs::read(&path).ok().and_then(|bytes| decode_sticker_preview(&bytes));
                    let _ = tx.send(StickerPreviewMsg { path, stamp, pixels });
                }
            });
        if spawned.is_err() {
            // No worker will report back; unmark the batch so a
            // later draw can queue it again instead of waiting on
            // results that will never arrive.
            for path in &queued {
                self.picker.sticker_pending.remove(path);
            }
        }
    }

    /// Per-frame expiry tick: disappearing messages expire on
    /// their own schedule; once per second is plenty for a
    /// per-message timer. Cheap when nothing is due.
    pub(crate) fn tick_expiry(&mut self) {
        let now = self.guarded_now();
        if now != self.last_expiry_scan {
            self.last_expiry_scan = now;
            self.expire_disappearing_messages(now);
            self.lift_expired_mutes(now);
        }
    }

    /// The clock the expiry family reads.
    /// Expiry used to read the raw wall clock, so a forward
    /// jump (a manual clock change, a bad NTP step) irreversibly
    /// deleted every message whose timer fell inside the jump
    /// and lifted every timed mute early. Time here advances
    /// from a session anchor by real elapsed time only: the
    /// wall clock may pull the estimate forward by at most the
    /// elapsed time plus a small slack, and the anchor re-bases
    /// once an hour of real time has passed, so a sane clock
    /// (including time spent suspended, which the monotonic
    /// clock counts on this platform) tracks the wall, while a
    /// jump is throttled to the slack. A clock already wrong
    /// when the app starts is indistinguishable from a right
    /// one; that first anchor is the recorded limit.
    pub(crate) fn guarded_now(&mut self) -> u64 {
        let wall = now_unix();
        let instant = std::time::Instant::now();
        match self.expiry_anchor {
            None => {
                self.expiry_anchor = Some((wall, instant));
                wall
            }
            Some((anchor_wall, anchor_instant)) => {
                let elapsed = anchor_instant.elapsed().as_secs();
                let guarded = guarded_expiry_now(anchor_wall, elapsed, wall);
                if elapsed >= 3_600 {
                    self.expiry_anchor = Some((guarded, instant));
                }
                guarded
            }
        }
    }

    /// Lifts timed mutes whose end has passed (design standard
    /// section 24). The wire carries no event for a mute simply
    /// running out, and the phone lifts it silently too, so the
    /// local mirror does the same: flag and end clear, the
    /// archive row follows, and nothing is sent anywhere.
    pub(crate) fn lift_expired_mutes(&mut self, now: u64) {
        let due: Vec<u64> = self
            .chats
            .iter()
            .filter(|c| c.muted && c.mute_until != 0 && c.mute_until <= now)
            .map(|c| c.id)
            .collect();
        for chat_id in due {
            if let Some(c) = self.chats.iter_mut().find(|c| c.id == chat_id) {
                c.muted = false;
                c.mute_until = 0;
            }
            self.persist_chat_row(chat_id);
        }
    }

    /// Display stamp and expiry second for a demo-mode send
    /// into the selected chat. A chat with a disappearing timer
    /// runs on the real clock (real time stamp, a real expiry),
    /// so the timer's effect is genuine in demo state; timer-off
    /// chats keep the dataset's fixed "19:36" stamp and no
    /// expiry.
    pub(crate) fn demo_send_stamp(&self) -> (String, u64) {
        let timer = self.ephemeral_secs_of(self.selected_chat);
        if timer > 0 {
            let now = now_unix();
            (crate::live::fmt_time(now as i64), now + u64::from(timer))
        } else {
            ("19:36".to_owned(), 0)
        }
    }

    /// The disappearing-messages timer of the chat behind a
    /// live JID (`0` when unknown or off).
    pub(crate) fn ephemeral_secs_for_jid(&self, jid: &str) -> u32 {
        self.live
            .as_ref()
            .and_then(|s| s.jids.iter().find(|(_, j)| *j == jid).map(|(id, _)| *id))
            .map_or(0, |id| self.ephemeral_secs_of(id))
    }

    /// The disappearing-messages timer of one chat (`0` when the
    /// chat is unknown or its timer is off).
    pub(crate) fn ephemeral_secs_of(&self, chat_id: u64) -> u32 {
        self.chats
            .iter()
            .find(|c| c.id == chat_id)
            .or_else(|| self.detached_chat.as_ref().filter(|c| c.id == chat_id))
            .map_or(0, |c| c.ephemeral_secs)
    }

    /// Pushes a centred system notice into one chat's stream
    /// (the disappearing-timer announcements use this). Demo mode
    /// mirrors the composer pattern: the chat's stored messages
    /// and, when the chat is open, the rendered conversation both
    /// get the row. Live mode appends to the session mirror; like
    /// every system row it is session-local, the archive cannot
    /// represent system messages.
    pub(crate) fn push_system_notice(&mut self, chat_id: u64, text: &str) {
        self.sent_counter += 1;
        let mut system_msg = Message::mine(9_400_000 + self.sent_counter, text.to_owned(), "");
        system_msg.kind = MessageKind::System;
        system_msg.delivery = None;
        // A notice belongs to the day it appears on; without a
        // day label the stream would file it under the previous
        // separator.
        system_msg.time = crate::live::fmt_time(now_unix() as i64);
        system_msg.day = crate::live::fmt_day(now_unix() as i64);
        if self.live_mode {
            self.push_local_message(chat_id, now_unix() as i64, system_msg);
            if self.selected_chat == chat_id {
                self.sync_conversation();
            }
        } else {
            if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(system_msg.clone());
            } else if let Some(chat) = self.detached_chat.as_mut().filter(|c| c.id == chat_id) {
                chat.messages.push(system_msg.clone());
            }
            if self.selected_chat == chat_id {
                self.conversation.push(system_msg);
            }
        }
    }

    /// The disappearing-messages expiry pass: removes every
    /// message whose timer has run out, from the rendered state
    /// and, in live mode, from the archive as well. Runs at most
    /// once per second from the tick; the per-message decision is
    /// the pure `Message::is_expired` against the supplied clock.
    /// In live mode the work comes from the session's ephemeral
    /// index: only due buckets are consumed, and each
    /// due pair is verified against the mirror before it joins
    /// the work, so a stale entry (a message kept or removed
    /// since registration) costs a lookup, never a deletion. A
    /// full scan of the mirror still runs at most once a minute
    /// as a reconciliation net: a registration a choke point
    /// missed can only delay an expiry to the next net, never
    /// lose it. Rows the mirror no longer retains are registered
    /// nowhere and no mirror check can reach them, so the same
    /// cadence also runs the store's archive-side pass, which
    /// deletes them by their own expiry stamp;
    /// between the two nets, no archived row outlives its
    /// timer by more than the cadence.
    pub(crate) fn expire_disappearing_messages(&mut self, now: u64) {
        if self.live_mode {
            // Collect first (chat, app message id, protocol id):
            // the removals below borrow the session mutably.
            let mut work: Vec<(u64, u64, Option<String>)> = Vec::new();
            if let Some(session) = &mut self.live {
                for (chat_id, mid) in session.take_due_ephemeral(now) {
                    let expired = session.messages.get(&chat_id).is_some_and(|msgs| {
                        msgs.iter().any(|(_, m)| m.id == mid && m.is_expired(now))
                    });
                    if expired {
                        work.push((chat_id, mid, self.protocol_ids.get(&mid).cloned()));
                    }
                }
            }
            if self.last_expiry_reconcile == 0
                || now >= self.last_expiry_reconcile.saturating_add(60)
            {
                self.last_expiry_reconcile = now;
                if let Some(session) = &self.live {
                    for (chat_id, msgs) in &session.messages {
                        for (_, m) in msgs {
                            if m.is_expired(now)
                                && !work.iter().any(|(c, id, _)| c == chat_id && *id == m.id)
                            {
                                work.push((*chat_id, m.id, self.protocol_ids.get(&m.id).cloned()));
                            }
                        }
                    }
                }
                // The archive-side pass on the same cadence:
                // rows outside the mirror's retention window
                // are in no index and in no scan above, so this
                // is the only mechanism that can ever delete
                // them. It runs even when the
                // mirror work is empty, and rows it removes
                // move the archive starred generation like any
                // other archive deletion, so the archive-fed
                // panels rebuild without the expired rows.
                let mut archive_preview_chats: Vec<u64> = Vec::new();
                if let Some(session) = &mut self.live {
                    if let Some(store) = &session.store {
                        if let Ok(removed) = store.delete_expired_messages(now) {
                            if !removed.is_empty() {
                                session.note_archive_starred_change();
                                // The rows are gone; each row's
                                // saved download and cached
                                // playback file goes with it,
                                // the step
                                // the mirror path below takes
                                // for the rows it expires.
                                let data_dir = backend::data_dir();
                                for (chat_jid, id) in &removed {
                                    backend::remove_download_for_message(&data_dir, chat_jid, id);
                                }
                                // An expired row outside the
                                // mirror can be its chat's
                                // preview source (the chat's
                                // messages live beyond the seed
                                // window): those rows recompute
                                // from the archive below.
                                for (chat_jid, _) in &removed {
                                    let cid = crate::live::jid_id(chat_jid);
                                    if !archive_preview_chats.contains(&cid)
                                        && session
                                            .messages
                                            .get(&cid)
                                            .is_none_or(|msgs| msgs.is_empty())
                                    {
                                        archive_preview_chats.push(cid);
                                    }
                                }
                            }
                        }
                    }
                }
                for cid in archive_preview_chats {
                    self.refresh_preview_from_archive(cid);
                }
            }
            // The expired messages' queued archive rows go
            // too: this tick can run while a batch flush is
            // budget-deferred with its message step still
            // queued, and the resumed flush would archive a
            // message this pass just expired, until the next
            // archive-side pass removed it again. The purge
            // also names due rows this pass cannot see: a
            // row the flush's own trim drained from the
            // mirror is in no index and no scan above, so
            // its queued write is the only copy left. A due
            // row the mirror still holds is the work set's
            // business, and a kept row never expires: the
            // trim's flag snapshot is the drained row's
            // keep state, the same source its queued write
            // resolves flags from.
            if !self.event_batch.store_writes.is_empty() {
                let mut gone: std::collections::HashSet<(String, String)> = work
                    .iter()
                    .filter_map(|(chat_id, _, pid)| {
                        let pid = pid.clone()?;
                        let jid = self.live.as_ref()?.jids.get(chat_id)?.clone();
                        Some((jid, pid))
                    })
                    .collect();
                if let Some(session) = &mut self.live {
                    for row in &self.event_batch.store_writes {
                        if row.expires_at <= 0 || row.expires_at as u64 > now {
                            continue;
                        }
                        let chat_id = crate::live::jid_id(&row.chat_jid);
                        let mid = crate::live::message_id(&row.chat_jid, &row.id);
                        // Membership is the position
                        // index's job: a linear
                        // scan of a paged chat's retained
                        // rows per due queued row per tick
                        // is too expensive.
                        let mirrored = session.message_position(chat_id, mid).is_some();
                        let kept = self
                            .event_batch
                            .trimmed_flags
                            .get(&mid)
                            .is_some_and(|flags| flags & store::FLAG_KEPT != 0)
                            || session
                                .flags
                                .get(&mid)
                                .is_some_and(|flags| flags & store::FLAG_KEPT != 0);
                        if !mirrored && !kept {
                            gone.insert((row.chat_jid.clone(), row.id.clone()));
                        }
                    }
                }
                self.event_batch
                    .store_writes
                    .retain(|row| !gone.contains(&(row.chat_jid.clone(), row.id.clone())));
            }
            if work.is_empty() {
                return;
            }
            let mut touched_selected = false;
            if let Some(session) = &mut self.live {
                let mut shifted: Vec<u64> = Vec::new();
                for (chat_id, msgs) in &mut session.messages {
                    let before = msgs.len();
                    msgs.retain(|(_, m)| !m.is_expired(now));
                    if msgs.len() != before {
                        shifted.push(*chat_id);
                        if *chat_id == self.selected_chat {
                            touched_selected = true;
                        }
                    }
                }
                // Positions shifted in those chats: their
                // indexes rebuild on the next lookup.
                for chat_id in shifted {
                    session.invalidate_msg_index(chat_id);
                }
                if let Some(store) = &session.store {
                    // One batch for the whole pass: the store
                    // deletes in a single transaction and
                    // reclaims the freed pages once, instead of
                    // paying a commit (and WAL truncation) per
                    // expired message.
                    let keys: Vec<(String, String)> = work
                        .iter()
                        .filter_map(|(chat_id, _, pid)| {
                            Some((session.jids.get(chat_id)?.clone(), pid.clone()?))
                        })
                        .collect();
                    if store.delete_messages(&keys).is_ok_and(|n| n > 0) {
                        // Rows the archive held are gone. A
                        // deleted row that was starred is a
                        // Starred panel input, and one carrying
                        // no session flag entry (a row paged in
                        // from the archive, above all) leaves no
                        // trace in anything the panel's memo
                        // folds.
                        session.note_archive_starred_change();
                    }
                }
            }
            // The expired messages have left the mirror; their
            // per-message helper entries go with them, so the
            // helper maps stay scoped to the messages the mirror
            // holds instead of growing by one entry per message
            // ever seen. A saved download of an expired message
            // goes too: expiry that left the
            // plaintext file behind would not be expiry.
            let data_dir = backend::data_dir();
            for (chat_id, mid, pid) in &work {
                self.forget_live_message(*chat_id, *mid, pid.as_deref());
                if let (Some(pid), Some(session)) = (pid, &self.live) {
                    if let Some(jid) = session.jids.get(chat_id) {
                        backend::remove_download_for_message(&data_dir, jid, pid);
                    }
                }
            }
            // A chat whose newest message expired shows the new
            // newest message as its preview, in the list and in
            // the archive: the shared removal rule recomputes
            // the preview and writes the chat row through, so a
            // restart cannot resurrect an expired message's
            // body as the stored preview. A budget-deferred
            // flush is no obstacle to the direct write: its
            // chat steps resolve previews and flags from the
            // mirror, and the expired messages' queued rows
            // were purged above.
            let mut refreshed: Vec<u64> = Vec::new();
            for (chat_id, _, _) in &work {
                if !refreshed.contains(chat_id) {
                    refreshed.push(*chat_id);
                    self.refresh_preview_from_mirror(*chat_id);
                }
            }
            if touched_selected {
                self.sync_conversation();
            }
        } else {
            let mut touched_selected = false;
            for chat in &mut self.chats {
                let expired = core::model::expired_message_ids(&chat.messages, now);
                if expired.is_empty() {
                    continue;
                }
                chat.messages.retain(|m| !expired.contains(&m.id));
                match chat.messages.last() {
                    Some(last) => {
                        chat.preview = last.body.clone();
                        chat.time = last.time.clone();
                        chat.sync_preview_from_last();
                    }
                    None => {
                        chat.preview = String::new();
                        chat.time = String::new();
                    }
                }
                if chat.id == self.selected_chat {
                    touched_selected = true;
                }
            }
            if let Some(chat) = &mut self.detached_chat {
                let expired = core::model::expired_message_ids(&chat.messages, now);
                if !expired.is_empty() {
                    chat.messages.retain(|m| !expired.contains(&m.id));
                    if chat.id == self.selected_chat {
                        touched_selected = true;
                    }
                }
            }
            if touched_selected {
                self.conversation.retain(|m| !m.is_expired(now));
            }
        }
    }
}

/// Decodes image bytes with explicit dimension and allocation
/// limits. The bytes come from a remote
/// server, so a small compressed file must not be able to expand
/// into an unbounded bitmap on the UI thread; over-limit or
/// undecodable input simply yields no image. The public-address
/// validation lives in
/// `core::net`, shared with the GIPHY media fetch.
pub(crate) fn decode_image_limited(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

/// Edge bound for sticker previews, in pixels: twice the 52 px
/// tile the picker renders, so high-DPI displays stay sharp
/// without paying for the source resolution.
pub(crate) const STICKER_PREVIEW_PX: u32 = 104;

/// Decodes sticker bytes into a tile-sized preview: the same
/// limited decode as [`decode_image_limited`], then a downscale
/// so neither edge exceeds [`STICKER_PREVIEW_PX`]. Runs on the
/// preview worker thread, never on the draw path. Returns the
/// RGBA pixels and their [width, height].
pub(crate) fn decode_sticker_preview(bytes: &[u8]) -> Option<(Vec<u8>, [usize; 2])> {
    let img = decode_image_limited(bytes)?;
    let img =
        img.resize(STICKER_PREVIEW_PX, STICKER_PREVIEW_PX, image::imageops::FilterType::Triangle);
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some((rgba.into_raw(), size))
}

/// A file's identity for failure caching: length plus modified
/// time. Two stamps are equal only while the file is untouched,
/// so a sticker that is replaced or repaired gets a new stamp
/// and is decoded again, while an unchanged bad file is not
/// retried.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct StickerFileStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl StickerFileStamp {
    /// The stamp of the file at `path` right now, or None when
    /// its metadata cannot be read (missing or unstat-able).
    pub(crate) fn of(path: &std::path::Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self { len: meta.len(), modified: meta.modified().ok() })
    }
}

/// Negative cache for sticker previews: the paths whose decode
/// failed, each remembered against the file's stamp at attempt
/// time. The picker asks [`StickerFailureCache::still_failed`]
/// before queueing a decode; a true answer means "do not retry",
/// so one corrupt file costs one decode, not one per repaint.
#[derive(Default)]
pub(crate) struct StickerFailureCache {
    entries: std::collections::HashMap<PathBuf, Option<StickerFileStamp>>,
}

impl StickerFailureCache {
    /// Remembers that decoding `path` failed while the file had
    /// the given stamp.
    pub(crate) fn record(&mut self, path: &std::path::Path, stamp: Option<StickerFileStamp>) {
        self.entries.insert(path.to_path_buf(), stamp);
    }

    /// Drops any remembered failure for `path` (its decode has
    /// since succeeded).
    pub(crate) fn forget(&mut self, path: &std::path::Path) {
        self.entries.remove(path);
    }

    /// True while `path` has a remembered failure and the file
    /// still carries the stamp it failed with. When the file has
    /// changed since (new length or mtime, or it vanished and
    /// came back), the entry is dropped and the answer is false,
    /// so the next draw queues a fresh decode.
    pub(crate) fn still_failed(&mut self, path: &std::path::Path) -> bool {
        let Some(&stamp) = self.entries.get(path) else {
            return false;
        };
        if StickerFileStamp::of(path) == stamp {
            true
        } else {
            self.entries.remove(path);
            false
        }
    }
}

/// Caps for the GPU texture caches, in entries. Photo textures
/// are full-size images, so the media cache stays small; avatars
/// and stickers are tiny tiles and previews are downscaled, so
/// they get more room. At these sizes a linear lookup is cheap.
pub(crate) const MAX_MEDIA_TEXTURES: usize = 128;
pub(crate) const MAX_AVATAR_TEXTURES: usize = 256;
pub(crate) const MAX_GIPHY_TEXTURES: usize = 128;
pub(crate) const MAX_STICKER_TEXTURES: usize = 256;

/// A bounded GPU texture cache with least-recently-used
/// eviction: a read stamps its entry with the cache's logical
/// clock, and once the cache grows past its cap the entry with
/// the oldest stamp is evicted first. Plain first-in-first-out
/// eviction was not enough: a roster with more picture
/// chats than the cap re-decoded the evicted avatars on every
/// frame, because the rows on screen were not the ones the
/// insertion order kept. The stamps live in `Cell`s beside the
/// handles so `get` can record the use through a shared
/// reference, which is how most paint call sites hold the
/// cache. Without a bound these caches kept every texture
/// decoded in the session alive until exit.
pub(crate) struct TextureCache<K> {
    entries: Vec<(K, egui::TextureHandle, std::cell::Cell<u64>)>,
    cap: usize,
    clock: std::cell::Cell<u64>,
}

impl<K: PartialEq> TextureCache<K> {
    pub(crate) fn new(cap: usize) -> Self {
        Self { entries: Vec::new(), cap, clock: std::cell::Cell::new(0) }
    }

    /// The next recency stamp. Stamps are unique per use, so
    /// eviction never has to break a tie.
    fn tick(&self) -> u64 {
        let next = self.clock.get().wrapping_add(1);
        self.clock.set(next);
        next
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&egui::TextureHandle>
    where
        K: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        let (_, handle, stamp) = self.entries.iter().find(|(k, _, _)| k.borrow() == key)?;
        // A read is a use: this entry is now the most recently
        // used one and the last a full cache may evict.
        stamp.set(self.tick());
        Some(handle)
    }

    pub(crate) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        self.entries.iter().any(|(k, _, _)| k.borrow() == key)
    }

    pub(crate) fn insert(&mut self, key: K, handle: egui::TextureHandle) {
        let stamp = self.tick();
        if let Some(slot) = self.entries.iter_mut().find(|(k, _, _)| *k == key) {
            slot.1 = handle;
            // A reinsert is a use too: the refreshed entry is
            // the most recently used one.
            slot.2.set(stamp);
            return;
        }
        self.entries.push((key, handle, std::cell::Cell::new(stamp)));
        while self.entries.len() > self.cap {
            // Dropping the evicted handle frees its texture.
            let lru = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, _, stamp))| stamp.get())
                .map(|(idx, _)| idx)
                .expect("a cache over its cap is not empty");
            let _ = self.entries.remove(lru);
        }
    }

    /// Removes one entry, freeing its texture. Returns whether an
    /// entry was present.
    pub(crate) fn remove<Q>(&mut self, key: &Q) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        let before = self.entries.len();
        self.entries.retain(|(k, _, _)| k.borrow() != key);
        self.entries.len() != before
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn guarded_clock_throttles_a_forward_jump() {
        // Anchor at 1_000_000, ten real seconds pass, and the
        // wall jumps a day ahead: effective time advances by
        // the elapsed time plus at most the slack, so nothing
        // expiring inside the jump is deleted by it.
        let eff = guarded_expiry_now(1_000_000, 10, 1_000_000 + 86_400);
        assert_eq!(eff, 1_000_000 + 10 + 300);
        // A sane wall (elapsed matches) is followed exactly.
        assert_eq!(guarded_expiry_now(1_000_000, 60, 1_000_060), 1_000_060);
        // A wall behind the anchor never runs time backwards.
        assert_eq!(guarded_expiry_now(1_000_000, 5, 999_000), 1_000_005);
    }

    use super::*;

    fn test_texture(ctx: &egui::Context, name: &str) -> egui::TextureHandle {
        ctx.load_texture(
            name,
            egui::ColorImage::new([1, 1], vec![egui::Color32::RED]),
            egui::TextureOptions::NEAREST,
        )
    }

    #[test]
    fn texture_cache_evicts_the_oldest_entries_past_the_cap() {
        // The texture caches must stay
        // bounded. With no reads in between, the least recently
        // used entry is the earliest insert.
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new(2);
        cache.insert(1u64, test_texture(&ctx, "a"));
        cache.insert(2u64, test_texture(&ctx, "b"));
        cache.insert(3u64, test_texture(&ctx, "c"));
        assert!(cache.get(&1).is_none(), "the oldest entry is evicted");
        assert!(cache.get(&2).is_some());
        assert!(cache.get(&3).is_some());
    }

    #[test]
    fn texture_cache_read_makes_an_entry_the_most_recently_used() {
        // A read must protect its entry from the next
        // eviction, so the avatars actually on screen survive a
        // full cache while untouched ones cycle out.
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new(2);
        cache.insert(1u64, test_texture(&ctx, "a"));
        cache.insert(2u64, test_texture(&ctx, "b"));
        assert!(cache.get(&1).is_some(), "the read that touches entry 1");
        cache.insert(3u64, test_texture(&ctx, "c"));
        assert!(cache.get(&2).is_none(), "the untouched entry is evicted");
        assert!(cache.get(&1).is_some(), "the read entry survives");
        assert!(cache.get(&3).is_some());
    }

    #[test]
    fn texture_cache_reinsert_refreshes_recency() {
        // A replaced texture counts as used: it must not be
        // the next eviction just because its first insert was
        // the oldest.
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new(2);
        cache.insert(1u64, test_texture(&ctx, "a"));
        cache.insert(2u64, test_texture(&ctx, "b"));
        cache.insert(1u64, test_texture(&ctx, "a2"));
        cache.insert(3u64, test_texture(&ctx, "c"));
        assert!(cache.get(&2).is_none(), "the stale entry is evicted");
        assert!(cache.get(&1).is_some(), "the refreshed entry survives");
        assert!(cache.get(&3).is_some());
    }

    #[test]
    fn texture_cache_reinsert_replaces_and_clear_empties() {
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new(2);
        cache.insert("key".to_owned(), test_texture(&ctx, "a"));
        let second = test_texture(&ctx, "b");
        let second_id = second.id();
        cache.insert("key".to_owned(), second);
        assert_eq!(cache.get("key").map(|h| h.id()), Some(second_id));
        assert!(cache.contains_key("key"));
        cache.clear();
        assert!(cache.get("key").is_none());
        assert!(!cache.contains_key("key"));
    }

    #[test]
    fn sticker_preview_decode_downscales_to_the_tile_bound() {
        // A source far larger than the 52 px tile: the preview
        // request must come back bounded, not at source size.
        let img = image::RgbaImage::from_pixel(512, 300, image::Rgba([30, 200, 30, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png encode");
        let (rgba, size) = decode_sticker_preview(&png.into_inner()).expect("preview decodes");
        assert_eq!(size[0], STICKER_PREVIEW_PX as usize);
        assert!(size[1] <= STICKER_PREVIEW_PX as usize, "height {} over the bound", size[1]);
        assert!(size[1] < size[0], "aspect ratio preserved");
        assert_eq!(rgba.len(), size[0] * size[1] * 4);
    }

    #[test]
    fn sticker_preview_decode_rejects_non_image_bytes() {
        assert!(decode_sticker_preview(b"not an image").is_none());
    }

    /// A fresh temp path for one failure-cache test (parallel
    /// tests use distinct names).
    fn sticker_test_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("zaprust-sticker-failure-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn sticker_failure_cache_does_not_retry_an_unchanged_file() {
        let path = sticker_test_path("unchanged.png");
        std::fs::write(&path, b"corrupt").expect("write bad sticker");
        let mut cache = StickerFailureCache::default();
        assert!(!cache.still_failed(&path), "nothing recorded yet");
        cache.record(&path, StickerFileStamp::of(&path));
        // The picker queues a decode only when this is false, so
        // staying true across draws is what stops the per-frame
        // retry.
        assert!(cache.still_failed(&path));
        assert!(cache.still_failed(&path));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sticker_failure_cache_retries_once_the_file_changes() {
        let path = sticker_test_path("replaced.png");
        std::fs::write(&path, b"corrupt").expect("write bad sticker");
        let mut cache = StickerFailureCache::default();
        cache.record(&path, StickerFileStamp::of(&path));
        assert!(cache.still_failed(&path));
        // Replacing the file (different length, new mtime) moves
        // its stamp: the failure no longer applies and a fresh
        // decode is due without an app restart.
        std::fs::write(&path, b"a longer, still not valid, sticker body").expect("replace sticker");
        assert!(!cache.still_failed(&path));
        assert!(!cache.still_failed(&path), "the stale entry stays dropped");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sticker_failure_cache_forget_clears_the_entry() {
        let path = sticker_test_path("forgotten.png");
        std::fs::write(&path, b"corrupt").expect("write bad sticker");
        let mut cache = StickerFailureCache::default();
        cache.record(&path, StickerFileStamp::of(&path));
        assert!(cache.still_failed(&path));
        cache.forget(&path);
        assert!(!cache.still_failed(&path));
        let _ = std::fs::remove_file(&path);
    }
}
