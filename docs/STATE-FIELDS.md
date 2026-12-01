# App state field partition map

Where every root `App` field lives after modularization step 3.
Parked branches rebase mechanically with this table: an access
`app.<field>` (or `self.<field>`) becomes the path in the right
column. Steps 3b and 3c extend the table as the remaining
partitions land.

## Step 3a (landed): session and services

| Old path | New path |
|---|---|
| `app.pair_mode` | `app.session.pair_mode` |
| `app.pair_phone` | `app.session.pair_phone` |
| `app.pair_country_iso` | `app.session.pair_country_iso` |
| `app.pair_national` | `app.session.pair_national` |
| `app.country_picker_open` | `app.session.country_picker_open` |
| `app.country_search` | `app.session.country_search` |
| `app.country_anchor` | `app.session.country_anchor` |
| `app.connect_card_rect` | `app.session.connect_card_rect` |
| `app.pair_code_shown` | `app.session.pair_code_shown` |
| `app.live_mode` | `app.session.live_mode` |
| `app.live` | `app.session.live` |
| `app.live_start_error` | `app.session.live_start_error` |
| `app.logged_out` | `app.session.logged_out` |
| `app.stored_session` | `app.session.stored_session` |
| `app.restore_gate` | `app.session.restore_gate` |
| `app.archive_load` | `app.session.archive_load` |
| `app.archive_load_gen` | `app.session.archive_load_gen` |
| `app.archive_reopen` | `app.session.archive_reopen` |
| `app.privacy_state` | `app.session.privacy_state` |
| `app.contact_about` | `app.session.contact_about` |
| `app.contact_about_requested` | `app.session.contact_about_requested` |
| `app.privacy_exception_lists` | `app.session.privacy_exception_lists` |
| `app.privacy_exceptions_open` | `app.session.privacy_exceptions_open` |
| `app.protocol_ids` | `app.session.protocol_ids` |
| `app.sender_jids` | `app.session.sender_jids` |
| `app.sender_msgs` | `app.session.sender_msgs` |
| `app.unread_live` | `app.session.unread_live` |
| `app.self_read_adopted` | `app.session.self_read_adopted` |
| `app.receipt_log` | `app.session.receipt_log` |
| `app.receipt_log_order` | `app.session.receipt_log_order` |
| `app.live_typing` | `app.session.live_typing` |
| `app.live_presence` | `app.session.live_presence` |
| `app.presence_watch` | `app.session.presence_watch` |
| `app.typing_names` | `app.session.typing_names` |
| `app.blocked_chats` | `app.session.blocked_chats` |
| `app.lock_code` | `app.session.lock_code` |
| `app.app_lock_enabled` | `app.session.app_lock_enabled` |
| `app.app_locked_now` | `app.session.app_locked_now` |
| `app.lock_logout_armed` | `app.session.lock_logout_armed` |
| `app.folder_unlocked` | `app.session.folder_unlocked` |
| `app.code_prompt` | `app.session.code_prompt` |
| `app.code_entry` | `app.session.code_entry` |
| `app.code_entry_repeat` | `app.session.code_entry_repeat` |
| `app.code_error` | `app.session.code_error` |
| `app.lock_current_entry` | `app.session.lock_current_entry` |
| `app.lock_new_entry` | `app.session.lock_new_entry` |
| `app.lock_form_error` | `app.session.lock_form_error` |
| `app.synced_sticker_favorites` | `app.session.synced_sticker_favorites` |
| `app.synced_recent_sticker_removals` | `app.session.synced_recent_sticker_removals` |
| `app.zip_gather` | `app.session.zip_gather` |
| `app.zip_export_rx` | `app.session.zip_export_rx` |
| `app.session_communities` | `app.session.session_communities` |
| `app.chat_parents` | `app.session.chat_parents` |
| `app.session_announcements` | `app.session.session_announcements` |
| `app.pending_notifications` | `app.session.pending_notifications` |
| `app.event_queue` | `app.session.event_queue` |
| `app.event_batch` | `app.session.event_batch` |
| `app.export_rx` | `app.session.export_rx` |
| `app.egui_ctx` | `app.services.egui_ctx` |
| `app.tray_residence` | `app.services.tray_residence` |
| `app.quit_requested` | `app.services.quit_requested` |
| `app.tray_hide_notice_shown` | `app.services.tray_hide_notice_shown` |
| `app.tray` | `app.services.tray` |
| `app.tray_last_unread` | `app.services.tray_last_unread` |
| `app.update` | `app.services.update` |

`SessionState` lives in `crates/app/src/state/session.rs`,
`Services` in `crates/app/src/state/services.rs`; both are
re-exported from `crate::state`. The backend command sender,
the store, and the clock are not root fields: they live inside
`crate::live::LiveSession`, reached as `app.session.live`.
