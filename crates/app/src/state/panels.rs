//! Panel domain state: the per-destination panel data
//! (status/updates, channels, communities, starred, gallery,
//! profile and group forms). Owned by [`crate::state::App`]
//! as `app.panels`; see MODULES.md rule 1 and
//! docs/STATE-FIELDS.md for the partition map.

use super::CHAT_MIN_WIDTH;
use super::{BusinessState, GlobalSearch, GroupsState, NewChatState};

/// Which gallery section the profile dock is showing
/// (section 25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GallerySection {
    /// Photos and videos grid.
    #[default]
    Media,
    /// Links list.
    Links,
    /// Documents list.
    Docs,
}

/// The Find channels page's directory filter: WA Web's
/// NewsletterDirectoryFilterType set, the menu the page's
/// filter icon opens. The labels are the native ones
/// (channels.filter_* in the locale).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ChannelFindFilter {
    /// Recommended in the native enum, labelled Explore.
    #[default]
    Explore,
    /// Trending in the native enum, labelled Most active.
    MostActive,
    Featured,
    /// New in the native enum, labelled New.
    New,
    Popular,
    /// Country in the native enum, labelled Region.
    Region,
}

impl ChannelFindFilter {
    /// Every filter, in the native menu's order.
    pub(crate) const ALL: [Self; 6] =
        [Self::Explore, Self::MostActive, Self::Featured, Self::New, Self::Popular, Self::Region];

    /// Whether the channel metadata this build receives can
    /// honour the filter. The metadata carries follower
    /// counts and creation times, but no activity signal, no
    /// featured flag, and no region, so Most active, Featured,
    /// and Region cannot order anything: the menu shows them
    /// disabled rather than offer a selection that changes
    /// nothing.
    pub(crate) fn supported(self) -> bool {
        matches!(self, Self::Explore | Self::New | Self::Popular)
    }

    /// The locale key of this filter's native label.
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Explore => "channels.filter_explore",
            Self::MostActive => "channels.filter_most_active",
            Self::Featured => "channels.filter_featured",
            Self::New => "channels.filter_new",
            Self::Popular => "channels.filter_popular",
            Self::Region => "channels.filter_region",
        }
    }
}

/// The global media hub's session state: the cross-chat
/// Media overlay the rail's gallery entry opens. It is a
/// session, not a screen: the overlay floats over whatever
/// screen raised it and closes back to it.
#[derive(Debug, Clone, Default)]
pub(crate) struct MediaHubState {
    /// The overlay is open.
    pub open: bool,
    /// The active tab (Media, Docs or Links).
    pub section: GallerySection,
    /// The header shows the search field instead of the tabs.
    pub searching: bool,
    /// The search query: matches sender names and captions.
    pub query: String,
    /// Selection mode: cells toggle a selection instead of
    /// opening, and the bottom action bar shows.
    pub selecting: bool,
    /// The selected items, as (chat id, message id) pairs:
    /// a selection spans chats by construction.
    pub selected: Vec<(u64, u64)>,
    /// Hub downloads in flight, as (chat id, message id)
    /// pairs: message ids are only unique within a chat, so
    /// the pair, never the bare id, decides whether a hub
    /// download is already running.
    pub downloads_in_flight: std::collections::HashSet<(u64, u64)>,
}

/// Panel state, partitioned out of the root `App` struct at
/// modularization step 3b.
pub(crate) struct PanelState {
    /// The Starred panel's own search text (the chat list's
    /// `search` keeps belonging to the chat list alone).
    pub(crate) starred_search: String,
    /// Updates state: my posted status for the session and the status composer modal's form state.
    pub(crate) updates: UpdatesState,
    /// QA hook (--community-scroll <px>): the community home's
    /// initial vertical scroll offset.
    pub(crate) qa_community_scroll: f32,
    /// Group state: member lists, modes and invite data reported by the backend, plus the join-by-link and create-group dialog state.
    pub(crate) groups: GroupsState,
    /// New-chat-by-number dialog state (see NewChatState).
    pub(crate) new_chat: NewChatState,
    /// Business state: labels, quick replies, business
    /// profiles and catalogs (see BusinessState).
    pub(crate) business: BusinessState,
    /// Whether the settings panel shows the blocked-contacts
    /// page instead of the selected tab's page.
    pub(crate) settings_blocked_open: bool,
    /// The Privacy page's open sub-page (a radio picker or
    /// the app-lock surface), named by its page key; the
    /// Privacy page renders it instead of its row list.
    pub(crate) privacy_subpage: Option<&'static str>,
    /// Whether the blocked page's block-a-contact picker is
    /// open.
    pub(crate) block_picker_open: bool,
    /// Profile panel group-edit form state.
    pub(crate) profile_form_for: Option<u64>,
    /// The attach menu's contact picker dialog is open (design
    /// standard section 24): it lists the contacts the roster
    /// knows by phone number and sends the picked one as a
    /// contact card into the open chat.
    pub(crate) contact_picker_open: bool,
    /// Profile panel: the add-participant input.
    pub(crate) add_participant_input: String,
    /// Profile panel: the group subject edit buffer.
    pub(crate) group_subject_edit: String,
    /// Profile panel: the group description edit buffer.
    pub(crate) group_desc_edit: String,
    /// Profile panel: the group description inline editor is
    /// open (the description row's pencil in the group info
    /// panel).
    pub(crate) group_desc_edit_open: bool,
    /// The profile panel's add-member form is open (live groups).
    pub(crate) add_member_open: bool,
    /// Profile panel (contact/group info) open for the selected chat.
    pub(crate) profile_open: bool,
    /// The profile dock is in its overlay placement for the
    /// current frame (see `dock_overlays`): set by the
    /// conversation layout before the dock draws, read by the
    /// dock header, which carries its edit pencil only in
    /// this placement (the native narrow-window header).
    pub(crate) profile_dock_overlay: bool,
    /// The profile dock is showing the verify-security-code
    /// panel instead of the info body (opened from the info
    /// body's Encryption row).
    pub(crate) profile_verify: bool,
    /// The profile dock is showing this chat's starred
    /// messages instead of the info body (opened from the
    /// info body's Starred messages row).
    pub(crate) profile_starred: bool,
    /// The profile dock is showing the chat lock page instead
    /// of the info body (opened from the info body's Chat lock
    /// row).
    pub(crate) profile_chat_lock: bool,
    /// "My profile" editor state: the signed-in user's own name,
    /// about line and photo, seeded from settings.json at startup
    /// (extras.rs) and written back on the panel's save intent.
    pub(crate) my_profile: crate::profile::MyProfileState,
    /// "My profile" editor open (account menu entry).
    pub(crate) my_profile_open: bool,
    /// Community groups joined this session from a community
    /// home's Other groups section (demo data; live mode has no
    /// other groups).
    pub(crate) joined_community_groups: std::collections::HashSet<u64>,
    /// The community whose description is expanded on its home,
    /// if any.
    pub(crate) community_desc_expanded: Option<u64>,
    /// Communities shown fully expanded in the Communities
    /// panel: the native list truncates each community to its
    /// announcement chat and its first subgroups under a See
    /// all link, and the link (or the header row) expands the
    /// rest in place. Communities absent from the set render
    /// truncated.
    pub(crate) communities_expanded: std::collections::HashSet<u64>,
    /// Community home open in the content area: the community id
    /// (see community.rs for how ids resolve in demo/live mode).
    pub(crate) open_community: Option<u64>,
    /// Whether the open community home was entered from the
    /// Communities overview page (rather than the chat-list
    /// community row): its back affordance returns to the
    /// overview instead of just closing the home.
    pub(crate) community_home_from_overview: bool,
    /// The chat list's global message search (section 25):
    /// cached results for the list search's current query.
    pub(crate) global_search: GlobalSearch,
    /// The profile dock's gallery section, when the dock is
    /// showing the gallery instead of the profile (section 25).
    pub(crate) gallery_section: Option<GallerySection>,
    /// The global media hub overlay's session state (the
    /// cross-chat Media hub the rail's gallery entry and the
    /// per-chat gallery's "See media from all chats" row open).
    pub(crate) media_hub: MediaHubState,
    /// The community the open chat was entered from (through its
    /// home), when it was: the conversation header offers a way
    /// back to that home while it is set and the open chat still
    /// belongs to the community.
    pub(crate) community_origin: Option<u64>,
    /// The Find channels page is open in the Channels panel:
    /// the native discovery page the panel's Explore more
    /// button opens.
    pub(crate) channel_find_page_open: bool,
    /// The Find channels page's search text: it filters the
    /// suggested rows by name; a channel link or code runs
    /// the invite lookup instead.
    pub(crate) channel_find_query: String,
    /// The Find channels page's active directory filter (the
    /// native filter menu's selection).
    pub(crate) channel_find_filter: ChannelFindFilter,
    /// Whether the Find channels page is still waiting for
    /// the channel list answer it asked for on open: the
    /// page shows the native skeleton rows meanwhile.
    pub(crate) channel_find_loading: bool,
    /// Channels whose Follow command has been sent and not
    /// yet answered by its outcome event: their Follow pill
    /// rests disabled meanwhile, so a second click cannot
    /// send a duplicate join request for the same channel.
    pub(crate) channel_follow_pending: std::collections::HashSet<String>,
    /// When the Find channels page was opened, for the
    /// loading state's timeout fallback.
    pub(crate) channel_find_opened_at: Option<std::time::Instant>,
    /// The channel the last invite lookup found, shown as a
    /// preview card in the Channels panel until it is followed
    /// or the form closes.
    pub(crate) channel_found: Option<backend::LiveChannel>,
    /// The invite text the shown found card answers: the
    /// card is the answer for this query only, so editing
    /// the query hides it and a late answer for an older
    /// query never restores it.
    pub(crate) channel_found_query: Option<String>,
    /// The invite text of the latest submitted lookup: an
    /// answer counts only when it echoes this query, so a
    /// response for a superseded lookup is ignored.
    pub(crate) channel_lookup_submitted: Option<String>,
    /// The Channels panel's own inline message (a lookup or
    /// follow outcome the panel states in place, where the
    /// action was attempted, instead of a global banner).
    pub(crate) channel_panel_notice: Option<String>,
    /// The "New channel" form is open.
    pub(crate) channel_create_open: bool,
    /// The "New channel" form's name field.
    pub(crate) channel_create_name: String,
    /// The "New channel" form's description field.
    pub(crate) channel_create_desc: String,
    /// The "New channel" form's inline error: local
    /// validation or a backend failure.
    pub(crate) channel_create_error: Option<String>,
    /// The channel info dialog's edit form name field,
    /// seeded from the channel's metadata when the dialog
    /// opens for a chat (see `channel_edit_seeded_for`).
    pub(crate) channel_edit_name: String,
    /// The channel info dialog's edit form description field.
    pub(crate) channel_edit_desc: String,
    /// The chat the edit form was last seeded for: a
    /// different chat re-seeds the form from its metadata.
    pub(crate) channel_edit_seeded_for: Option<u64>,
    /// The name the edit form was seeded with: a save
    /// diffs the draft against this snapshot, never
    /// against metadata that may have refreshed since.
    pub(crate) channel_edit_seed_name: String,
    /// The description the edit form was seeded with.
    pub(crate) channel_edit_seed_desc: String,
    /// The channel info dialog's admin target field: the
    /// phone number or address the ownership transfer and
    /// admin demotion act on.
    pub(crate) channel_admin_target: String,
    /// Whether the channel create error came from the
    /// backend (true) rather than local validation (false);
    /// only backend failures offer the error report actions.
    pub(crate) channel_create_error_reportable: bool,
    /// The channel info panel is open for this chat id.
    pub(crate) channel_info_for: Option<u64>,
    /// The channel poll composer's target chat id, while the
    /// composer is open (admins post polls from the channel
    /// conversation's attach menu).
    pub(crate) channel_poll_for: Option<u64>,
    /// The channel poll composer's question field.
    pub(crate) channel_poll_question: String,
    /// The channel poll composer's option fields.
    pub(crate) channel_poll_options: Vec<String>,
    /// The channel poll composer's multiple-answers toggle.
    pub(crate) channel_poll_multiple: bool,
    /// The "New community" form is open (the Communities overview
    /// panel's lead row opens it).
    pub(crate) community_create_open: bool,
    /// The "New community" form's name field.
    pub(crate) community_create_name: String,
    /// The "New community" form's inline validation error.
    pub(crate) community_create_error: Option<String>,
    /// Community home management state: whether the link-a-group
    /// picker is expanded on the open community's home.
    pub(crate) community_link_picker_open: bool,
    /// Community home management state: the create-subgroup
    /// form's name field on the open community's home.
    pub(crate) community_subgroup_name: String,
    /// The Starred panel's memoized view:
    /// the built starred view, its flat entries and the
    /// query-filtered row indices, recomputed only when the
    /// starred set, the open chat's working copy or the query
    /// moves (see `starred.rs`), so a steady frame runs no
    /// archive query and rebuilds nothing.
    pub(crate) starred_memo: std::cell::RefCell<Option<crate::starred::StarredMemo>>,
}

/// The info dock's full width: the widest panel the wide
/// three-column layout ever gives the contact/group info
/// surface (the conversation layout caps its inline dock at
/// this, at most 55 percent of the zone beside the list).
pub(crate) const DOCK_WIDTH: f32 = 360.0;

/// Whether the info dock overlays the conversation zone
/// instead of taking layout space inside it (owner ruling,
/// 4 Dec 2026): at desktop widths the dock is a real third
/// column and the conversation shrinks to fit it, so the
/// dock takes layout space whenever the zone beside the
/// chat list can hold a conversation at its minimum at
/// all. Only a genuinely narrow zone, one under that
/// minimum, keeps the overlay placement (owner ruling,
/// 1 Dec 2026): the dock docks over the conversation area
/// at the zone's right edge, the chat list stays fully
/// visible, and closing the dock returns to the
/// conversation. (The first cut overlaid below the
/// conversation minimum plus the dock width, which covered
/// the conversation on ordinary desktop windows; the owner
/// struck that with a live screenshot.) Pure, so the
/// decision is testable without a frame.
pub(crate) fn dock_overlays(zone_width: f32) -> bool {
    zone_width < CHAT_MIN_WIDTH
}

#[cfg(test)]
mod dock_overlay_tests {

    /// The dock overlay threshold (owner ruling, 4 Dec
    /// 2026): the dock is a column whenever the zone beside
    /// the list holds a conversation at its minimum, even
    /// though the dock's share then leaves the conversation
    /// under that minimum; only a zone under the minimum
    /// overlays.
    #[test]
    fn dock_overlays_only_below_the_chat_minimum() {
        use crate::state::{dock_overlays, CHAT_MIN_WIDTH, DOCK_WIDTH};
        assert!(!dock_overlays(CHAT_MIN_WIDTH), "at the minimum the dock is a column");
        assert!(!dock_overlays(CHAT_MIN_WIDTH + DOCK_WIDTH), "the old overlay sum is a column now");
        assert!(!dock_overlays(1_200.0), "a wide zone keeps the inline dock");
        assert!(dock_overlays(CHAT_MIN_WIDTH - 1.0), "one point under the minimum overlays");
        // The owner's live case: a desktop window whose zone
        // held the conversation minimum but not the minimum
        // plus the dock overlaid and covered the bubbles.
        assert!(!dock_overlays(614.0), "a desktop zone takes the column dock");
    }
}

/// Updates (status) state: the received feed, my own posts,
/// and the composer / viewer state. Session-scoped on purpose:
/// statuses are receive-driven (there is no fetch for them)
/// and expire 24 hours after posting, so nothing here is
/// persisted; a restart's feed is whatever history sync
/// redelivers at link time (see updates.rs).
pub(crate) struct UpdatesState {
    /// Other people's statuses received this session, in
    /// arrival order; the screen groups and sorts them for
    /// display. Entries older than 24 hours are pruned as
    /// events land and frames draw.
    pub(crate) feed: Vec<StatusEntry>,
    /// My own statuses this session: posted from this client,
    /// or delivered back under the broadcast (including posts
    /// made on the phone and redelivered by history sync).
    pub(crate) mine: Vec<StatusEntry>,
    /// Protocol IDs of feed statuses already opened in the
    /// viewer this session: the feed's viewed split.
    pub(crate) viewed: std::collections::HashSet<String>,
    /// Status authors muted this session (author JIDs), the
    /// feed's muted section. The account-level record is the
    /// library's app-state user-status-mute action, set through
    /// `BackendCommand::SetStatusMute`; this set is the session
    /// mirror the feed groups by, kept like `viewed` beside it.
    pub(crate) status_muted: std::collections::HashSet<String>,
    /// The muted authors' rows are expanded under the feed's
    /// Hidden row: the reference panel files muted authors
    /// behind that one row with a Show action, and the rows
    /// themselves appear only once it is used. Session-only,
    /// like the mute mirror beside it.
    pub(crate) muted_expanded: bool,
    /// The portrait Updates surface's one search: whether it
    /// is open, and its text. The search filters both sections
    /// of the combined portrait surface (status authors and
    /// channels), the way the phone client's Updates search
    /// does. Session-only, like the rest of this state.
    pub(crate) portrait_search_open: bool,
    pub(crate) portrait_search: String,
    /// My status privacy audience mode: `contacts`, `except`
    /// or `share_with`, adopted from the account's synced
    /// status-privacy record (see `App::apply_privacy_state`)
    /// and edited on the Privacy page. Defaults to `contacts`,
    /// the protocol's own default audience.
    pub(crate) status_privacy_mode: String,
    /// The JID list the list modes of `status_privacy_mode`
    /// carry: the exceptions for `except`, the share list for
    /// `share_with`.
    pub(crate) status_privacy_list: Vec<String>,
    /// The status audience has been adopted from the account,
    /// or a fetch for it has been sent: the adoption trigger in
    /// `App::apply_privacy_state` asks at most once per
    /// session, so a backend whose answer carries no audience
    /// (none observed yet) is not re-asked on every privacy
    /// state that lands.
    pub(crate) status_privacy_synced: bool,
    /// The status viewer overlay's state, while it is open.
    pub(crate) viewer: Option<StatusViewer>,
    /// The status composer modal is open.
    pub(crate) composer_open: bool,
    /// The status composer modal's text field: the status
    /// text, or the caption when a media file is staged.
    pub(crate) draft: String,
    /// A media file staged in the composer (picked, not yet
    /// posted). While one is staged, posting sends it instead
    /// of a text status.
    pub(crate) staged: Option<StagedStatusMedia>,
    /// The staged media of a post in flight, kept so the
    /// landed post carries its bytes for the session view
    /// (the backend keeps no reference for a just-posted
    /// status). Taken when the post settles.
    pub(crate) pending_media: Option<StagedStatusMedia>,
    /// The status composer modal's inline error: a validation
    /// refusal, or the backend's answer after a failed live post.
    pub(crate) error: Option<String>,
    /// A live post is in flight: the command was sent and its
    /// result event has not landed yet. The composer stays open
    /// and inert meanwhile, so a failure lands inside it instead
    /// of behind a closed dialog.
    pub(crate) posting: bool,
    /// The audience the most recent post used, kept so a
    /// delete of that post can fan out to the same recipient
    /// list (a status revoke is addressed like the post was).
    pub(crate) last_audience: Vec<String>,
    /// The audience each of my posts used, by post ID: a
    /// revoke is addressed to the audience its own post went
    /// to, not to whatever audience the most recent post used.
    pub(crate) post_audiences: std::collections::HashMap<String, Vec<String>>,
    /// Counter for the locally minted IDs of demo-mode posts
    /// (no session, so no protocol ID exists).
    pub(crate) local_seq: u64,
    /// Per-status reaction actors (protocol ID → actor →
    /// emoji), the accounting behind each status's reaction
    /// summary, kept like the chat path's actor map.
    pub(crate) reaction_actors:
        std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    /// My optimistic reactions awaiting the server's word
    /// (protocol ID → the reaction it replaced), for the
    /// failure rollback.
    pub(crate) reaction_pending: std::collections::HashMap<String, Option<String>>,
    /// Who has viewed each of my statuses (protocol ID →
    /// (viewer JID, viewed-at unix seconds) in arrival
    /// order), built from the read receipts the broadcast
    /// addresses back to the author: the "Viewed by" list of
    /// the official client. An entry lives exactly as long
    /// as its status: the 24-hour prune and a revoke or
    /// delete take the viewers with the post.
    pub(crate) status_viewers: std::collections::HashMap<String, Vec<(String, i64)>>,
    /// The status timeline's clock anchor: the newest status
    /// timestamp seen, with the instant it was seen. Ages and
    /// the 24-hour prune read time as the anchor plus elapsed
    /// real time, so a scripted timeline in test mode ages in
    /// its own era instead of the wall clock emptying the
    /// feed at once (the guarded-clock pattern).
    pub(crate) clock_anchor: Option<(i64, std::time::Instant)>,
}

/// One status in the feed or in My Status: the backend's
/// value, plus the bytes of a media post made from this
/// client this session (the only copy the viewer can play
/// until the post is redelivered with references).
#[derive(Clone)]
pub(crate) struct StatusEntry {
    /// The status itself.
    pub(crate) status: backend::LiveStatus,
    /// Media bytes of an own post, kept for the session view.
    pub(crate) local_bytes: Option<Vec<u8>>,
}

/// The status viewer overlay's state: which list it walks,
/// where in the author's run it stands, and the reply form.
#[derive(Clone)]
pub(crate) struct StatusViewer {
    /// The author whose statuses are being viewed (my own JID
    /// for the My Status run).
    pub(crate) author_jid: String,
    /// True when the run is my own statuses (the delete action
    /// replaces the reply form).
    pub(crate) mine: bool,
    /// Index into the author's run, oldest first.
    pub(crate) index: usize,
    /// The reply draft (feed runs only).
    pub(crate) reply: String,
    /// An inline error inside the viewer: a failed delete or
    /// a reaction the backend refused.
    pub(crate) error: Option<String>,
    /// A delete of the shown status is in flight.
    pub(crate) deleting: bool,
    /// The protocol ID of the item whose photo fetch was
    /// dispatched for this viewing, so the fetch is sent once
    /// per item instead of once per frame (a landed fetch
    /// clears its in-flight mark, which must not re-arm the
    /// dispatch). Reset when the item changes or a retry is
    /// asked for.
    pub(crate) dispatched: Option<String>,
    /// The viewers list of the shown own status is expanded
    /// in the bottom bar (my runs only). Reset when the item
    /// changes.
    pub(crate) show_viewers: bool,
}

/// A media file staged in the status composer: the picked
/// file's bytes and the derived posting material (thumbnail,
/// probed duration), ready for `PostMediaStatus`.
pub(crate) struct StagedStatusMedia {
    /// Photo or video.
    pub(crate) kind: backend::MediaKind,
    /// The picked file's name, for the staged chip.
    pub(crate) name: String,
    /// The file's bytes.
    pub(crate) data: Vec<u8>,
    /// The file's MIME type.
    pub(crate) mime: String,
    /// JPEG thumbnail bytes (the photo at preview fidelity,
    /// or a real first frame of the video); empty when no
    /// thumbnail could be made.
    pub(crate) thumbnail: Vec<u8>,
    /// Duration in seconds for a video (probed); 0 for a photo.
    pub(crate) seconds: u32,
}

/// Cap on one decode-failure negative set
/// ([`MediaState::thumb_decode_failed`] and
/// [`MediaState::avatar_decode_failed`]). The keys are
/// sender-controlled: any peer can mint fresh message IDs and
/// fresh undecodable byte strings without limit, so an
/// unbounded set grows for the whole session at the sender's
/// pace. Honest sessions collect a handful of negatives at
/// most, so the cap sits far above them while keeping the
/// worst case at a few hundred kilobytes.
pub(crate) const MAX_DECODE_FAILURE_NEGATIVES: usize = 4096;

/// Inserts one entry into a decode-failure negative set,
/// keeping the set under [`MAX_DECODE_FAILURE_NEGATIVES`]: a
/// set already at the cap is emptied before a new key goes
/// in. A negative is a pure optimization (it saves one decode
/// attempt per frame), so forgetting the old entries costs at
/// most one re-decode of a still-visible bad thumbnail; the
/// newest failure is always remembered.
pub(crate) fn insert_decode_negative<K: std::hash::Hash + Eq>(
    set: &mut std::collections::HashSet<K>,
    key: K,
) {
    if set.len() >= MAX_DECODE_FAILURE_NEGATIVES && !set.contains(&key) {
        set.clear();
    }
    set.insert(key);
}

/// Inserts or replaces a status in one list, by protocol ID:
/// a re-delivered status replaces the held one, keeping the
/// local bytes of an own post when the replacement has none.
pub(crate) fn upsert_status(list: &mut Vec<StatusEntry>, entry: StatusEntry) {
    if let Some(existing) = list.iter_mut().find(|e| e.status.id == entry.status.id) {
        let local = existing.local_bytes.take();
        *existing = entry;
        if existing.local_bytes.is_none() {
            existing.local_bytes = local;
        }
        return;
    }
    list.push(entry);
}
