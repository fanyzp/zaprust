//! Panel domain state: the per-destination panel data
//! (status/updates, channels, communities, starred, gallery,
//! profile and group forms). Owned by [`crate::state::App`]
//! as `app.panels`; see MODULES.md rule 1 and
//! docs/STATE-FIELDS.md for the partition map.

use super::CHAT_MIN_WIDTH;
use super::{BusinessState, GlobalSearch, GroupsState, NewChatState, UpdatesState};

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
    /// The Channels panel's find-by-invite form is open.
    pub(crate) channel_find_open: bool,
    /// The Channels panel's search pill text: filters the
    /// followed channel rows by name, the native panel's
    /// search construction.
    pub(crate) channel_search: String,
    /// The find-by-invite form's input (a link or a bare code).
    pub(crate) channel_find_text: String,
    /// The channel the last invite lookup found, shown as a
    /// preview card in the Channels panel until it is followed
    /// or the form closes.
    pub(crate) channel_found: Option<backend::LiveChannel>,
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
/// 1 Dec 2026): when the zone beside the chat list cannot
/// hold the conversation at its minimum plus the dock at
/// its full width, the three columns do not all fit, so the
/// dock docks over the conversation area at the zone's right
/// edge, the chat list stays fully visible, and closing the
/// dock returns to the conversation. At or above the sum the
/// inline three-column layout stands. Pure, so the decision
/// is testable without a frame.
pub(crate) fn dock_overlays(zone_width: f32) -> bool {
    zone_width < CHAT_MIN_WIDTH + DOCK_WIDTH
}

#[cfg(test)]
mod dock_overlay_tests {

    /// The dock overlay threshold: the dock takes layout
    /// space only while the zone beside the list holds the
    /// conversation at its minimum plus the dock at full
    /// width; below that sum it docks over the conversation.
    #[test]
    fn dock_overlays_below_chat_minimum_plus_dock_width() {
        use crate::state::{dock_overlays, CHAT_MIN_WIDTH, DOCK_WIDTH};
        let fit = CHAT_MIN_WIDTH + DOCK_WIDTH;
        assert!(!dock_overlays(fit), "at the sum the three columns fit inline");
        assert!(!dock_overlays(fit + 200.0), "a wide zone keeps the inline dock");
        assert!(dock_overlays(fit - 1.0), "one point under the sum overlays");
        // The narrow rig band: a 1100-wide window leaves a
        // 550-wide zone beside its 474-wide list, far under
        // the sum, so its dock overlays.
        assert!(dock_overlays(550.0), "the narrow band overlays");
    }
}
