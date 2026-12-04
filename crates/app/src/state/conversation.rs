//! Conversation domain state: the open chat's message
//! stream, the composer, scroll and stream anchoring, and
//! the optimistic pending-action maps. Owned by
//! [`crate::state::App`] as `app.conversation`; see
//! MODULES.md rule 1 and docs/STATE-FIELDS.md for the
//! partition map.

use super::{
    ChatSearch, ComposerState, EventDraft, MenuChoice, PhotoEditor, PickerState, StagedSendState,
    TextSelection, UnreadDivider,
};
use core::model::{Chat, Message};

/// Conversation state, partitioned out of the root `App`
/// struct at modularization step 3b.
pub(crate) struct ConversationState {
    pub(crate) conversation: Vec<Message>,
    /// Composer state: the draft and parked per-chat drafts, staged media and captions, the poll and location drafts, quote and edit targets, and the composer's measured stack heights.
    pub(crate) composer: ComposerState,
    /// The unread divider for the open conversation, snapshotted
    /// when the chat was opened. The read-by-action flush clears
    /// `chat.unread` as the user engages, but the divider stays
    /// where it was placed until the chat is switched.
    pub(crate) unread_divider: Option<UnreadDivider>,
    /// One-shot request from the scroll-to-bottom button: the
    /// message stream consumes it on the next frame and runs its
    /// animated scroll to the newest message.
    pub(crate) scroll_bottom_requested: bool,
    pub(crate) sent_counter: u64,
    /// The last second the disappearing-messages expiry pass ran
    /// (the pass is throttled to once per second).
    pub(crate) last_expiry_scan: u64,
    /// When the expiry pass last ran its full reconciliation
    /// scan over the live mirror: the ephemeral
    /// index drives the per-second sweep, and the full scan
    /// remains as a correctness net at most once a minute.
    pub(crate) last_expiry_reconcile: u64,
    /// The expiry clock's anchor: the wall second the
    /// monotonic anchor was taken at, with the instant it was
    /// taken. Expiry and mute lifting read time through this
    /// anchor, never from the raw wall clock, so a forward
    /// clock jump cannot mass-delete messages.
    pub(crate) expiry_anchor: Option<(u64, std::time::Instant)>,
    /// `"<chat>:<msg>"` → actor → current reaction emoji.
    pub(crate) reaction_actors:
        std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    /// My current reaction per app message ID.
    pub(crate) my_reactions: std::collections::HashMap<u64, String>,
    /// Live mode: my reaction per app message ID as it was
    /// before a change the backend has not yet settled (None =
    /// I had none). The entry is taken when the change is sent;
    /// the server's echo of my reaction drops it (confirmed),
    /// and a ReactionFailed restores it verbatim (rolled back).
    pub(crate) pending_reactions: std::collections::HashMap<u64, Option<String>>,
    /// Live mode, channels only: a channel update's aggregate
    /// reaction counts before an optimistic reaction change.
    /// Channel counts have no actor list to derive them from
    /// (unlike chat reactions), so the rollback restores this
    /// snapshot verbatim; ChannelReactionSet drops it.
    pub(crate) pending_channel_reactions: std::collections::HashMap<u64, Vec<(String, u32)>>,
    /// Live mode: the starred value of a message before a
    /// star change the backend has not yet settled. The entry
    /// is taken when the change is sent; a server report of
    /// the message's star state (StarChanged, or an upsert
    /// already carrying the new state) drops it (confirmed),
    /// and a StarFailed restores it verbatim (rolled back).
    pub(crate) pending_stars: std::collections::HashMap<u64, bool>,
    /// Live mode: the pinned value of a message before a pin
    /// change the backend has not yet settled; the pin
    /// counterpart of `pending_stars`, settled by an upsert
    /// carrying the new state and restored by a PinFailed.
    pub(crate) pending_pins: std::collections::HashMap<u64, bool>,
    /// Live mode: the kept value of a message before a keep
    /// change the backend has not yet settled; the keep
    /// counterpart of `pending_stars`, settled by a MessageKept
    /// report and restored by a KeepFailed.
    pub(crate) pending_keeps: std::collections::HashMap<u64, bool>,
    /// Live mode: my poll selection before a vote the backend
    /// has not yet settled, per poll message ID. A PollVote
    /// echo carrying my selection drops the entry (confirmed);
    /// a PollVoteFailed re-applies the stored selection as my
    /// ballot, which recomputes the tally back (rolled back).
    pub(crate) pending_poll_votes: std::collections::HashMap<u64, Vec<usize>>,
    /// Live mode: my event response before an answer the
    /// backend has not yet settled, per event message ID (None
    /// when I had not answered). An EventResponse echo carrying
    /// my answer drops the entry (confirmed); an
    /// EventRespondFailed re-applies the stored answer (or
    /// retracts mine when there was none), which recomputes
    /// the tally back (rolled back). The event counterpart of
    /// `pending_poll_votes`.
    pub(crate) pending_event_rsvps: std::collections::HashMap<u64, Option<backend::EventRsvp>>,
    /// Live mode: an event's full kinds before edits the
    /// backend has not yet settled, per event message ID, as
    /// a FIFO queue: two edits of one event can be in flight
    /// at once, each parking the kind its own apply replaced.
    /// An EventEdited report pops the oldest entry (that edit
    /// confirmed); an EventEditFailed pops the oldest and
    /// splices its snapshot into the next entry when one is
    /// still queued, re-applying it only when it was the last
    /// entry, so a later edit's settlement rolls back to the
    /// state its predecessor's failure restored.
    pub(crate) pending_event_edits:
        std::collections::HashMap<u64, std::collections::VecDeque<core::model::MessageKind>>,
    /// The event edit form, when open: the chat and message it
    /// targets plus the draft pre-filled from the event. Bound
    /// to the message, not the open chat, so a chat switch
    /// mid-edit can never retarget the submit.
    pub(crate) event_edit_draft: Option<(u64, u64, EventDraft)>,
    /// Extra-guest counts chosen on event cards, per event
    /// message ID: the stepper's value rides with my Going
    /// answer when it changes.
    pub(crate) event_guests: std::collections::HashMap<u64, i32>,
    /// Live mode: a chat's (archived, pinned, muted, mute_until)
    /// before a chat action the backend has not yet settled,
    /// keyed by chat ID and the action's field group ("archive",
    /// "pin", "mute"). A matching Changed report drops the
    /// entry; a ChatActionFailed restores only the fields its
    /// action owns.
    pub(crate) pending_chat_actions:
        std::collections::HashMap<(u64, &'static str), (bool, bool, bool, i64)>,
    /// Live mode: a chat's locked flag before a lock action
    /// the backend has not yet settled, keyed by chat ID. A
    /// matching LockChanged report drops the entry; a
    /// ChatActionFailed for a lock action restores the flag.
    /// Kept apart from pending_chat_actions because that
    /// snapshot predates the lock field.
    pub(crate) pending_lock_actions: std::collections::HashMap<u64, bool>,
    /// Live mode: a chat's favorite flag before a favorite
    /// action the backend has not yet settled, keyed by chat
    /// ID. A FavoritesSync report drops the entries (the sync
    /// adopts the complete set either way); a ChatActionFailed
    /// for a favorite action restores the flag. Kept apart
    /// from pending_chat_actions for the same reason as the
    /// lock snapshot: that snapshot predates the favorite
    /// field's outbound path.
    pub(crate) pending_favorites: std::collections::HashMap<u64, bool>,
    /// Live mode: a chat's unread count before a mark-unread
    /// the backend has not yet settled. A ChatReadChanged drops
    /// the entry; a MarkUnreadFailed restores the count.
    pub(crate) pending_unread: std::collections::HashMap<u64, u32>,
    /// Live mode: a chat's blocked state before a block toggle
    /// the backend has not yet settled. A Blocklist report that
    /// matches the intended state drops the entry and speaks
    /// the success notice; a BlockFailed restores the state.
    pub(crate) pending_blocks: std::collections::HashMap<u64, bool>,
    /// The contact removal in flight, if any: the chat id,
    /// the number as sent, and the removal counter the
    /// outcome must echo for it to count (a late answer to
    /// an abandoned removal is ignored, like a stale save).
    pub(crate) pending_contact_remove: Option<(u64, String, u64)>,
    /// Per-session counter for contact removals, handed to
    /// each RemoveContact dispatch as its request id.
    pub(crate) contact_remove_seq: u64,
    /// Live mode: a group's title before a group-info save,
    /// with the subjects of every save still unsettled for
    /// the chat, oldest first. A GroupInfoSaved applies the
    /// newest queued subject (the server's end state once
    /// the dispatched saves land), clears the queue and
    /// speaks the saved notice; a GroupInfoFailed drops only
    /// the oldest queued subject (failures answer the oldest
    /// unsettled save) and speaks the failure.
    pub(crate) pending_group_info:
        std::collections::HashMap<u64, (String, std::collections::VecDeque<Option<String>>)>,
    /// Live mode: a group's archived flag before a leave the
    /// backend has not yet settled. A LeaveGroupFailed restores
    /// it (mirror and archive).
    pub(crate) pending_leave: std::collections::HashMap<u64, bool>,
    /// Live mode: a chat's disappearing-timer seconds before a
    /// change the backend has not yet settled. A
    /// DisappearingChanged drops the entry; a
    /// DisappearingTimerFailed restores the seconds quietly
    /// (no new in-stream announcement).
    pub(crate) pending_timers: std::collections::HashMap<u64, u32>,
    /// Live mode: a message's (body, edited flag) before an
    /// edit the backend has not yet settled. A MessageEdited
    /// drops the entry; an EditMessageFailed restores both.
    pub(crate) pending_edits: std::collections::HashMap<u64, (String, bool)>,
    /// Live mode: a message's deleted flag before a revoke the
    /// backend has not yet settled. A MessageRevoked drops the
    /// entry; a RevokeMessageFailed restores the flag.
    pub(crate) pending_revokes: std::collections::HashMap<u64, bool>,
    /// Live mode: the archived row a delete-for-me removed
    /// optimistically (chat ID, the row, its flags), per
    /// message ID. A MessageDeletedForMe report drops the
    /// entry (the removal stands); a DeleteForMeFailed writes
    /// the row back to the archive and re-adopts it into the
    /// mirror and the open conversation.
    pub(crate) pending_delete_for_me:
        std::collections::HashMap<u64, (u64, backend::LiveMessage, i64)>,
    /// Live mode: chats whose clear this client sent and whose
    /// confirming ChatCleared report has not landed yet, with
    /// the modal's keep-starred choice. Nothing is deleted
    /// locally while an entry stands: the local apply is the
    /// confirmation's, not the click's. A ClearChatFailed drops
    /// the entry and speaks the failure.
    pub(crate) pending_clears: std::collections::HashMap<u64, bool>,
    /// Live mode: chats whose delete this client sent and whose
    /// confirming ChatDeleted report has not landed yet. The
    /// delete counterpart of `pending_clears`.
    pub(crate) pending_chat_deletes: std::collections::HashSet<u64>,
    /// Media picker state: the emoji, GIF and sticker panel, its drafts and results, decoded textures and in-flight workers.
    pub(crate) picker: PickerState,
    /// Message whose info popover is open, if any.
    pub(crate) message_info_id: Option<u64>,
    /// Message whose reaction picker is open, if any.
    pub(crate) reaction_picker_id: Option<u64>,
    /// One-shot request from the Starred page: the message stream
    /// scrolls this message into view on the next draw, then
    /// clears the request.
    pub(crate) scroll_to_message: Option<u64>,
    /// Message currently wearing the locate highlight (set
    /// together with `scroll_to_message` by the Starred page);
    /// the stream fades it out and clears it.
    pub(crate) highlight_message: Option<u64>,
    /// egui time the locate highlight started, stamped by the
    /// stream on its first highlighted frame.
    pub(crate) highlight_started: Option<f64>,
    /// Settled row heights of the open
    /// conversation, keyed by row (see
    /// `conversation::anchor`). Measured rows replace their
    /// estimates as they render; the map is dropped when the
    /// open chat changes.
    pub(crate) stream_heights: std::collections::HashMap<crate::conversation::anchor::RowKey, f32>,
    /// The scroll anchor captured at the end
    /// of the last stream draw (row key + intra-row offset),
    /// the scroll offset it was captured at, and the chat it
    /// belongs to. A frame whose model moved rows above the
    /// anchor while the offset stood still (a history prepend,
    /// a measurement correction) restores the anchor's exact
    /// viewport position.
    pub(crate) stream_anchor: Option<(crate::conversation::anchor::RowKey, f32)>,
    /// The scroll offset the anchor was captured at.
    pub(crate) stream_anchor_offset: f32,
    /// The chat the anchor and heights belong to.
    pub(crate) stream_anchor_chat: u64,
    /// Last frame's scroll offset and viewport height, the
    /// window computation's inputs for this frame (one frame
    /// of lag, covered by the overscan).
    pub(crate) stream_last_offset: f32,
    /// Last frame's viewport height.
    pub(crate) stream_last_viewport: f32,
    /// Whether the last stream draw rested at the bottom:
    /// stick-to-bottom territory, where the anchor fix never
    /// applies (the stick owns the position there).
    pub(crate) stream_was_bottom: bool,
    /// The in-chat search session (section 25).
    pub(crate) chat_search: ChatSearch,
    /// The photo editor session (section 25), when open.
    pub(crate) photo_editor: Option<PhotoEditor>,
    /// A chat that can be open in the conversation view without
    /// belonging to the chat list: the community announcement
    /// chat. It lives in this slot instead of `chats` precisely so
    /// the list never renders it as a regular row; selection, the
    /// header and the profile resolve it through here.
    pub(crate) detached_chat: Option<Chat>,
    /// Data & Storage page sizes (archive bytes, account bytes,
    /// total bytes), measured once when the page opens and
    /// dropped when another settings page is shown: walking the
    /// whole data dir is far too expensive to repeat per repaint.
    /// In-flight staged album send: a worker thread reads the
    /// staged files off the UI thread and `poll_staged_send`
    /// applies the results in staging order (see attach.rs).
    pub(crate) staged_send: Option<StagedSendState>,
    /// Message whose context menu is open (secondary click), if any.
    pub(crate) bubble_menu: Option<u64>,
    /// A follow-up choice the context menu parked: the delete
    /// form picker or the pin duration picker, drawn as its own
    /// dialog by `draw_menu_choice` once the menu has closed.
    pub(crate) menu_choice: Option<MenuChoice>,
    /// The cross-message text selection, and the
    /// chat it was made in (a chat switch clears it).
    pub(crate) text_selection: Option<TextSelection>,
    pub(crate) selection_chat: Option<u64>,
    /// A selection drag is in progress (pointer down after a
    /// press that landed on a painted body).
    pub(crate) selection_drag: bool,
    /// Message id waiting for a forward target (picker popup).
    pub(crate) forward_from: Option<u64>,
    /// The chat the forwarded message lives in, when it is not
    /// the selected chat (the media hub forwards from any
    /// chat). `None` keeps the original rule: the selected
    /// chat's conversation.
    pub(crate) forward_source_chat: Option<u64>,
    /// The chat a composing chat-state was sent to and not yet
    /// paused, if any (typing-indicator de-duplication). Per-chat:
    /// a single global flag orphaned the composing state on the old
    /// chat and suppressed it on the new one.
    pub(crate) typing_sent_for: Option<u64>,
    /// The chat a recording chat-state was sent to and not yet
    /// paused, if any: the voice-note counterpart of
    /// `typing_sent_for`, with the same per-chat discipline.
    pub(crate) recording_sent_for: Option<u64>,
}
