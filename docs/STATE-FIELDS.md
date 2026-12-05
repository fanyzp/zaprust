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
| `app.contact_about_bulk_requested` | `app.session.contact_about_bulk_requested` |
| `app.contact_info` | `app.session.contact_info` |
| `app.contact_info_requested` | `app.session.contact_info_requested` |
| `app.username_lookup_in_flight` | `app.session.username_lookup_in_flight` |
| `app.own_presence_sent` | `app.session.own_presence_sent` |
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
| `app.participating_communities` | `app.session.participating_communities` |
| `app.participating_loaded` | `app.session.participating_loaded` |
| `app.participating_requested` | `app.session.participating_requested` |
| `app.community_subgroups` | `app.session.community_subgroups` |
| `app.community_query_requested` | `app.session.community_query_requested` |
| `app.community_other_chats` | `app.session.community_other_chats` |
| `app.community_linked_members` | `app.session.community_linked_members` |
| `app.chat_parents` | `app.session.chat_parents` |
| `app.session_announcements` | `app.session.session_announcements` |
| `app.pending_notifications` | `app.session.pending_notifications` |
| `app.event_queue` | `app.session.event_queue` |
| `app.event_batch` | `app.session.event_batch` |
| `app.export_rx` | `app.session.export_rx` |
| `app.egui_ctx` | `app.services.egui_ctx` |
| `app.tray_residence` | `app.services.tray_residence` |
| `app.autostart` | `app.services.autostart` |
| `app.pending_link` | `app.services.pending_link` |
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

## Step 3b (landed): chatlist, conversation, panels

### `app.chatlist` (ChatListState, `crates/app/src/state/chatlist.rs`)

| Old path | New path |
|---|---|
| `app.chats` | `app.chatlist.chats` |
| `app.preview_sources` | `app.chatlist.preview_sources` |
| `app.fallback_chat` | `app.chatlist.fallback_chat` |
| `app.selected_chat` | `app.chatlist.selected_chat` |
| `app.pending_select_chat` | `app.chatlist.pending_select_chat` |
| `app.pending_community` | `app.chatlist.pending_community` |
| `app.filter` | `app.chatlist.filter` |
| `app.search` | `app.chatlist.search` |
| `app.qa_scroll_top` | `app.chatlist.qa_scroll_top` |
| `app.qa_scroll_to` | `app.chatlist.qa_scroll_to` |
| `app.keep_archived` | `app.chatlist.keep_archived` |
| `app.filter_memo` | `app.chatlist.filter_memo` |
| `app.header_menu_open` | `app.chatlist.header_menu_open` |

### `app.conversation` (ConversationState, `crates/app/src/state/conversation.rs`)

| Old path | New path |
|---|---|
| `app.conversation` | `app.conversation.conversation` |
| `app.composer` | `app.conversation.composer` |
| `app.unread_divider` | `app.conversation.unread_divider` |
| `app.scroll_bottom_requested` | `app.conversation.scroll_bottom_requested` |
| `app.sent_counter` | `app.conversation.sent_counter` |
| `app.last_expiry_scan` | `app.conversation.last_expiry_scan` |
| `app.last_expiry_reconcile` | `app.conversation.last_expiry_reconcile` |
| `app.expiry_anchor` | `app.conversation.expiry_anchor` |
| `app.reaction_actors` | `app.conversation.reaction_actors` |
| `app.recording_sent_for` | `app.conversation.recording_sent_for` |
| `app.my_reactions` | `app.conversation.my_reactions` |
| `app.pending_reactions` | `app.conversation.pending_reactions` |
| `app.pending_channel_reactions` | `app.conversation.pending_channel_reactions` |
| `app.pending_stars` | `app.conversation.pending_stars` |
| `app.pending_pins` | `app.conversation.pending_pins` |
| `app.pending_keeps` | `app.conversation.pending_keeps` |
| `app.pending_poll_votes` | `app.conversation.pending_poll_votes` |
| `app.pending_event_rsvps` | `app.conversation.pending_event_rsvps` |
| `app.pending_event_edits` | `app.conversation.pending_event_edits` |
| `app.event_edit_draft` | `app.conversation.event_edit_draft` |
| `app.event_guests` | `app.conversation.event_guests` |
| `app.pending_chat_actions` | `app.conversation.pending_chat_actions` |
| `app.pending_lock_actions` | `app.conversation.pending_lock_actions` |
| `app.pending_favorites` | `app.conversation.pending_favorites` |
| `app.pending_unread` | `app.conversation.pending_unread` |
| `app.pending_blocks` | `app.conversation.pending_blocks` |
| `app.pending_contact_remove` | `app.conversation.pending_contact_remove` |
| `app.contact_remove_seq` | `app.conversation.contact_remove_seq` |
| `app.pending_group_info` | `app.conversation.pending_group_info` |
| `app.pending_leave` | `app.conversation.pending_leave` |
| `app.pending_timers` | `app.conversation.pending_timers` |
| `app.pending_edits` | `app.conversation.pending_edits` |
| `app.pending_revokes` | `app.conversation.pending_revokes` |
| `app.pending_delete_for_me` | `app.conversation.pending_delete_for_me` |
| `app.pending_clears` | `app.conversation.pending_clears` |
| `app.pending_chat_deletes` | `app.conversation.pending_chat_deletes` |
| `app.picker` | `app.conversation.picker` |
| `app.message_info_id` | `app.conversation.message_info_id` |
| `app.reaction_picker_id` | `app.conversation.reaction_picker_id` |
| `app.scroll_to_message` | `app.conversation.scroll_to_message` |
| `app.highlight_message` | `app.conversation.highlight_message` |
| `app.highlight_started` | `app.conversation.highlight_started` |
| `app.stream_heights` | `app.conversation.stream_heights` |
| `app.stream_anchor` | `app.conversation.stream_anchor` |
| `app.stream_anchor_offset` | `app.conversation.stream_anchor_offset` |
| `app.stream_anchor_chat` | `app.conversation.stream_anchor_chat` |
| `app.stream_last_offset` | `app.conversation.stream_last_offset` |
| `app.stream_last_viewport` | `app.conversation.stream_last_viewport` |
| `app.stream_was_bottom` | `app.conversation.stream_was_bottom` |
| `app.chat_search` | `app.conversation.chat_search` |
| `app.photo_editor` | `app.conversation.photo_editor` |
| `app.detached_chat` | `app.conversation.detached_chat` |
| `app.staged_send` | `app.conversation.staged_send` |
| `app.bubble_menu` | `app.conversation.bubble_menu` |
| `app.menu_choice` | `app.conversation.menu_choice` |
| `app.text_selection` | `app.conversation.text_selection` |
| `app.selection_chat` | `app.conversation.selection_chat` |
| `app.selection_drag` | `app.conversation.selection_drag` |
| `app.forward_from` | `app.conversation.forward_from` |
| `app.typing_sent_for` | `app.conversation.typing_sent_for` |

### `app.panels` (PanelState, `crates/app/src/state/panels.rs`)

| Old path | New path |
|---|---|
| `app.starred_search` | `app.panels.starred_search` |
| `app.updates` | `app.panels.updates` |
| `app.qa_community_scroll` | `app.panels.qa_community_scroll` |
| `app.groups` | `app.panels.groups` |
| `app.new_chat` | `app.panels.new_chat` |
| `app.business` | `app.panels.business` |
| `app.settings_blocked_open` | `app.panels.settings_blocked_open` |
| `app.block_picker_open` | `app.panels.block_picker_open` |
| `app.profile_form_for` | `app.panels.profile_form_for` |
| `app.contact_picker_open` | `app.panels.contact_picker_open` |
| `app.add_participant_input` | `app.panels.add_participant_input` |
| `app.group_subject_edit` | `app.panels.group_subject_edit` |
| `app.group_desc_edit` | `app.panels.group_desc_edit` |
| `app.group_desc_edit_open` | `app.panels.group_desc_edit_open` |
| `app.add_member_open` | `app.panels.add_member_open` |
| `app.profile_open` | `app.panels.profile_open` |
| `app.profile_verify` | `app.panels.profile_verify` |
| `app.my_profile` | `app.panels.my_profile` |
| `app.my_profile_open` | `app.panels.my_profile_open` |
| `app.joined_community_groups` | `app.panels.joined_community_groups` |
| `app.community_desc_expanded` | `app.panels.community_desc_expanded` |
| `app.open_community` | `app.panels.open_community` |
| `app.community_home_from_overview` | `app.panels.community_home_from_overview` |
| `app.global_search` | `app.panels.global_search` |
| `app.gallery_section` | `app.panels.gallery_section` |
| `app.media_hub` | `app.panels.media_hub` |
| `app.forward_source_chat` | `app.conversation.forward_source_chat` |
| `app.community_origin` | `app.panels.community_origin` |
| `app.channel_find_open` | `app.panels.channel_find_open` |
| `app.channel_search` | `app.panels.channel_search` |
| `app.channel_find_text` | `app.panels.channel_find_text` |
| `app.channel_found` | `app.panels.channel_found` |
| `app.channel_panel_notice` | `app.panels.channel_panel_notice` |
| `app.channel_create_open` | `app.panels.channel_create_open` |
| `app.channel_create_name` | `app.panels.channel_create_name` |
| `app.channel_create_desc` | `app.panels.channel_create_desc` |
| `app.channel_create_error` | `app.panels.channel_create_error` |
| `app.channel_edit_name` | `app.panels.channel_edit_name` |
| `app.channel_edit_desc` | `app.panels.channel_edit_desc` |
| `app.channel_edit_seed_desc` | `app.panels.channel_edit_seed_desc` |
| `app.channel_edit_seed_name` | `app.panels.channel_edit_seed_name` |
| `app.channel_edit_seeded_for` | `app.panels.channel_edit_seeded_for` |
| `app.channel_admin_target` | `app.panels.channel_admin_target` |
| `app.channel_create_error_reportable` | `app.panels.channel_create_error_reportable` |
| `app.channel_info_for` | `app.panels.channel_info_for` |
| `app.channel_poll_for` | `app.panels.channel_poll_for` |
| `app.channel_poll_question` | `app.panels.channel_poll_question` |
| `app.channel_poll_options` | `app.panels.channel_poll_options` |
| `app.channel_poll_multiple` | `app.panels.channel_poll_multiple` |
| `app.community_create_open` | `app.panels.community_create_open` |
| `app.community_create_name` | `app.panels.community_create_name` |
| `app.community_create_error` | `app.panels.community_create_error` |
| `app.community_link_picker_open` | `app.panels.community_link_picker_open` |
| `app.community_subgroup_name` | `app.panels.community_subgroup_name` |
| `app.starred_memo` | `app.panels.starred_memo` |

## Step 3c (landed): calls, settings, media, shell

### `app.settings` (SettingsState, `crates/app/src/state/settings.rs`)

| Old path | New path |
|---|---|
| `app.settings_search` | `app.settings.settings_search` |
| `app.settings_highlight` | `app.settings.settings_highlight` |
| `app.zoom_percent` | `app.settings.zoom_percent` |
| `app.enter_sends` | `app.settings.enter_sends` |
| `app.spell_check` | `app.settings.spell_check` |
| `app.spell_personal` | `app.settings.spell_personal` |
| `app.spell_personal_text` | `app.settings.spell_personal_text` |
| `app.spell_checker` | `app.settings.spell_checker` |
| `app.spell_names_chat` | `app.settings.spell_names_chat` |
| `app.replace_emoticons` | `app.settings.replace_emoticons` |
| `app.animated_autoplay` | `app.settings.animated_autoplay` |
| `app.settings_tab` | `app.settings.settings_tab` |
| `app.notify_messages` | `app.settings.notify_messages` |
| `app.notify_groups` | `app.settings.notify_groups` |
| `app.notify_sound` | `app.settings.notify_sound` |
| `app.notify_preview` | `app.settings.notify_preview` |
| `app.read_receipts` | `app.settings.read_receipts` |
| `app.default_ephemeral_secs` | `app.settings.default_ephemeral_secs` |
| `app.chat_doodle` | `app.settings.chat_doodle` |
| `app.saturation` | `app.settings.saturation` |
| `app.contrast` | `app.settings.contrast` |
| `app.treatment_override` | `app.settings.treatment_override` |
| `app.link_previews` | `app.settings.link_previews` |
| `app.link_previews_synced` | `app.settings.link_previews_synced` |
| `app.motion` | `app.settings.motion` |
| `app.notify_snapshot` | `app.settings.notify_snapshot` |

### `app.shell` (ShellState, `crates/app/src/state/shell.rs`)

| Old path | New path |
|---|---|
| `app.screen` | `app.shell.screen` |
| `app.theme_choice` | `app.shell.theme_choice` |
| `app.tokens` | `app.shell.tokens` |
| `app.theme_fade_from` | `app.shell.theme_fade_from` |
| `app.theme_fade_target` | `app.shell.theme_fade_target` |
| `app.theme_fade_start` | `app.shell.theme_fade_start` |
| `app.single_pane` | `app.shell.single_pane` |
| `app.portrait` | `app.shell.portrait` |
| `app.list_panel_pref` | `app.shell.list_panel_pref` |
| `app.conversation_open` | `app.shell.conversation_open` |
| `app.settings_page_open` | `app.shell.settings_page_open` |
| `app.settings_dest_open` | `app.shell.settings_dest_open` |
| `app.shortcuts_open` | `app.shell.shortcuts_open` |
| `app.shortcuts_page_seen` | `app.shell.shortcuts_page_seen` |
| `app.settings_painted_frame` | `app.shell.settings_painted_frame` |
| `app.account_menu_open` | `app.shell.account_menu_open` |
| `app.account_menu_open_frame` | `app.shell.account_menu_open_frame` |
| `app.profile_anchor` | `app.shell.profile_anchor` |
| `app.notice` | `app.shell.notice` |
| `app.error_copied_at` | `app.shell.error_copied_at` |
| `app.crash_report` | `app.shell.crash_report` |
| `app.crash_details_open` | `app.shell.crash_details_open` |
| `app.crash_copied` | `app.shell.crash_copied` |
| `app.ui_confirm` | `app.shell.ui_confirm` |
| `app.clear_keep_starred` | `app.shell.clear_keep_starred` |
| `app.anim` | `app.shell.anim` |
| `app.disappearing_open` | `app.shell.disappearing_open` |
| `app.debug` | `app.shell.debug` |

### `app.media` (MediaState, `crates/app/src/state/media.rs`)

The `media` field already held the partition struct; its
definition moved out of `state/mod.rs` and one root field
folded into it:

| Old path | New path |
|---|---|
| `app.recorder` | `app.media.recorder` |

### `app.calls` (CallState, `crates/app/src/state/calls.rs`)

No access path changed: the `calls` field already held the
partition struct. Its type was renamed `CallsState` ->
`CallState` and the definition moved out of `state/mod.rs`.
Its 21 fields are frozen as `CallState` in the manifest.

After step 3c the root `App` struct holds exactly the nine
domain fields: `session`, `services`, `chatlist`,
`conversation`, `calls`, `panels`, `settings`, `media`,
`shell`.
