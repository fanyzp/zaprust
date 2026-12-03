//! Chat list domain state: the chats model, the active
//! filter and search, and the selection. Owned by
//! [`crate::state::App`] as `app.chatlist`; see MODULES.md
//! rule 1 and docs/STATE-FIELDS.md for the partition map.

use core::filter::ChatFilter;
use core::model::Chat;

/// Chat list state, partitioned out of the root `App` struct
/// at modularization step 3b.
pub(crate) struct ChatListState {
    pub(crate) chats: Vec<Chat>,
    /// The chat list preview's source per chat (newest stamp,
    /// message id, author JID when known): the selection the
    /// removal refresh computes, memoized so the per-upsert
    /// freshness judgment stays O(1) even for paged chats,
    /// whose mirror holds the whole history. Maintained at
    /// placement and at every removal refresh; an absent entry
    /// is recomputed once by scan. The JID leg names the
    /// sender the row's composed preview sender was built
    /// from, so a refresh keeps the "~" push-name marker only
    /// for that same sender (see preview_sender_for_label).
    pub(crate) preview_sources: std::collections::HashMap<u64, (i64, u64, Option<String>)>,
    /// Placeholder returned by `selected()` when the chat list is
    /// empty (live mode before the first chat arrives).
    pub(crate) fallback_chat: Chat,
    pub(crate) selected_chat: u64,
    /// Deferred `--select-chat` for live mode: backend chats arrive
    /// via events after startup, so the selection is applied by
    /// `poll_backend` once the chat exists.
    pub(crate) pending_select_chat: Option<u64>,
    /// Deferred `--community` for live mode: the community list
    /// derives from the chat list, which the deferred archive
    /// load fills after startup, so the open is applied by the
    /// load's completion instead of at argument time.
    pub(crate) pending_community: Option<u64>,
    pub(crate) filter: ChatFilter,
    pub(crate) search: String,
    /// QA hook (--scroll-top): open conversations at the top
    /// instead of sticking to the newest message.
    pub(crate) qa_scroll_top: bool,
    /// QA hook (--scroll-to N): locate the Nth message of the
    /// first conversation opened, once.
    pub(crate) qa_scroll_to: Option<usize>,
    pub(crate) keep_archived: bool,
    /// Memoized chat-list filter result: the key it was
    /// computed under (the live
    /// session's roster generation, or the roster fingerprint
    /// in demo mode), and the visible chats' indices into
    /// `chats`. Recomputed only when the key moves, so a
    /// steady frame does no filtering (and none of its
    /// per-chat lowercase allocations) and allocates no
    /// result Vec.
    pub(crate) filter_memo: std::cell::RefCell<Option<crate::chat_list::FilterMemo>>,
    pub(crate) header_menu_open: bool,
}
