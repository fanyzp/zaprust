//! Settings domain state: the settings section navigation
//! and the user preference values the settings pages edit.
//! Owned by [`crate::state::App`] as `app.settings`; see
//! MODULES.md rule 1 and docs/STATE-FIELDS.md for the
//! partition map.

use super::TreatmentOverride;

/// Settings state, partitioned out of the root `App` struct
/// at modularization step 3c.
pub(crate) struct SettingsState {
    /// The Settings search text (the registry and results live
    /// in settings.rs).
    pub(crate) settings_search: String,
    /// The settings row a search activation just jumped to: it
    /// highlights briefly and the highlight fades (settings.rs).
    pub(crate) settings_highlight: Option<crate::settings::SettingHighlight>,
    /// The user's font-size preference (Settings, Appearance):
    /// a percent of the designed UI size, persisted in
    /// settings.json. The shell applies it as the render
    /// zoom, the only scale on the designed size (see
    /// [`effective_pixels_per_point`]).
    pub(crate) zoom_percent: u32,
    pub(crate) enter_sends: bool,
    /// Composer spell checking: underline
    /// misspellings in the draft. Persisted in settings.json.
    pub(crate) spell_check: bool,
    /// The personal dictionary: words the user
    /// added, persisted in settings.json.
    pub(crate) spell_personal: Vec<String>,
    /// The personal dictionary as edited in Settings: one
    /// comma-separated line; parsed into `spell_personal`
    /// whenever it changes.
    pub(crate) spell_personal_text: String,
    /// Whether the personal dictionary editor is expanded
    /// under the Chat settings spell check row. Transient
    /// panel state, collapsed by default so the panel's
    /// four toggle rows stay contiguous; not persisted.
    pub(crate) spell_dict_expanded: bool,
    /// The built spell checker, lazily constructed on first
    /// composer use (the dictionaries parse once per run).
    pub(crate) spell_checker: Option<crate::spell::SpellChecker>,
    /// The chat whose names were last seeded into the
    /// checker (chat titles and the session name directory
    /// join the known words per open chat).
    pub(crate) spell_names_chat: Option<u64>,
    /// Replace text emoticons with emoji while typing in
    /// the composer. Persisted in settings.json.
    pub(crate) replace_emoticons: bool,
    /// Animated images move on their own: a GIF in the
    /// viewer starts playing on sight and loops. Off, a
    /// GIF wears the video transport and waits for a play
    /// press like any video. Persisted in settings.json.
    pub(crate) animated_autoplay: bool,
    pub(crate) settings_tab: &'static str,
    pub(crate) notify_messages: bool,
    pub(crate) notify_groups: bool,
    pub(crate) notify_sound: bool,
    pub(crate) notify_preview: bool,
    pub(crate) read_receipts: bool,
    /// The account default disappearing-messages timer in
    /// seconds (0 is off), set in Settings > Privacy. Live mode
    /// sends it to WhatsApp; demo mode seeds it onto groups
    /// created here.
    pub(crate) default_ephemeral_secs: u32,
    /// Whether the chat area paints its doodle background
    /// (Settings > Appearance), on by default.
    pub(crate) chat_doodle: bool,
    /// Appearance fine-tuning from the --saturation and
    /// --contrast launch flags (QA captures only), applied over
    /// the active theme's tokens via
    /// `core::theme::Tokens::adjust`. Defaults are 1.0 / 1.0.
    pub(crate) saturation: f32,
    /// See `saturation`.
    pub(crate) contrast: f32,
    /// This run's QA treatment overrides;
    /// all unset outside candidate captures.
    pub(crate) treatment_override: TreatmentOverride,
    /// Link previews for links this user sends (Settings >
    /// Privacy & Security). When ON, the backend fetches the
    /// first URL in an outgoing text message and attaches the
    /// preview other clients expect a sender to generate.
    /// Received links are still never fetched (a fetch would
    /// hand the sender the user's address and online timing);
    /// received previews render only from fields the sender's
    /// client attached.
    pub(crate) link_previews: bool,
    /// The `link_previews` value last handed to the running
    /// backend, so the per-frame sync in `extras` sends the
    /// `SetLinkPreviews` command once per change (and once per
    /// session start) instead of on every frame. `None` while
    /// no session has been told yet.
    pub(crate) link_previews_synced: Option<bool>,
    /// Motion preference (Settings > Appearance).
    pub(crate) motion: crate::motion::MotionSetting,
    /// Last persisted notification-toggle tuple (persist on change).
    pub(crate) notify_snapshot: Option<(bool, bool, bool, bool)>,
}
