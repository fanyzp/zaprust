//! Group, community, and channel event handlers: membership, group info, channel admin and counters.

use super::*;
use crate::state::App;

pub(super) mod channel_admin;

/// Applies one event of this family to the app. Returns the
/// event back when it belongs to another family; the sets are
/// disjoint and together cover every `BackendEvent` variant
/// (see `super::App::apply_event`).
pub(super) fn try_apply(
    app: &mut App,
    _ctx: &egui::Context,
    event: BackendEvent,
) -> Option<BackendEvent> {
    let event = channel_admin::try_apply(app, event)
        .and_then(|event| channel_admin::try_apply_mute(app, event))?;
    match event {
        BackendEvent::CommunityCreated { jid, name } => {
            app.register_created_community(&jid, &name);
        }
        BackendEvent::CommunityGroupsLinked { failed, .. } => {
            // The structure itself lands through the ChatCommunity events the backend emits per
            // linked group; this arm only speaks for the groups the server refused.
            if !failed.is_empty() {
                app.shell.notice = Some(Notice::info(crate::i18n::tf(
                    "community.link_failed",
                    "count",
                    &failed.len().to_string(),
                )));
            }
        }
        BackendEvent::CommunityGroupsUnlinked { failed, .. } => {
            if !failed.is_empty() {
                app.shell.notice = Some(Notice::info(crate::i18n::tf(
                    "community.unlink_failed",
                    "count",
                    &failed.len().to_string(),
                )));
            }
        }
        BackendEvent::CommunitySubgroupCreated { group, .. } => {
            // The roster entry carries its community parent,
            // so the plain upsert path files it under the community like any healed subgroup.
            app.apply_chat_upsert(&group);
            // The cached subgroup list predates the creation and would hide the new group from the home (the
            // derived view takes membership from the cache alone once it exists): file the created group
            // into the parent's cached list, so it renders alongside the subgroups already reported,
            // joined and unjoined alike.
            if let Some(parent) = &group.parent_jid {
                if let Some(subgroups) = app.session.community_subgroups.get_mut(&jid_id(parent)) {
                    if !subgroups.iter().any(|sg| sg.jid == group.jid) {
                        subgroups.push(backend::CommunitySubgroupInfo {
                            jid: group.jid.clone(),
                            subject: group.title.clone(),
                            participant_count: None,
                            is_default_sub_group: false,
                            is_general_chat: false,
                            is_hidden_group: false,
                        });
                    }
                }
            }
        }
        BackendEvent::CommunityQueryFailed { community_jid, message } => {
            // A failed query releases its own latch, so reopening the surface asks again instead of
            // waiting out the session; the failure itself surfaces like a backend error.
            match &community_jid {
                None => app.session.participating_requested = false,
                Some(jid) => {
                    app.session.community_query_requested.remove(&jid_id(jid));
                }
            }
            let message = core::crash::scrub_for_display(&message);
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::CommunityParticipantsRemoved { .. } => {
            // The parent group's refreshed member list follows as a GroupMembers event and does the
            // visible work; nothing else to apply.
        }
        BackendEvent::CommunityDeactivated { community_jid } => {
            app.apply_community_deactivated(&community_jid);
        }
        BackendEvent::ParticipatingCommunities { communities } => {
            apply_participating_communities(app, communities);
        }
        BackendEvent::CommunitySubgroups { community_jid, subgroups } => {
            apply_community_subgroups(app, &community_jid, subgroups);
        }
        BackendEvent::CommunitySubgroupJoined { group, .. } => {
            apply_community_subgroup_joined(app, &group);
        }
        BackendEvent::CommunitySubgroupJoinApprovalRequired { subgroup_jid, .. } => {
            apply_subgroup_join_approval_required(app, &subgroup_jid);
        }
        BackendEvent::CommunityLinkedParticipants { community_jid, members } => {
            apply_community_linked_participants(app, &community_jid, members);
        }
        BackendEvent::ChannelsListed { channels } => {
            app.panels.channel_find_loading = false;
            if let Some(session) = &mut app.session.live {
                for channel in channels {
                    session.channel_meta.insert(channel.jid.clone(), channel);
                }
            }
        }
        BackendEvent::ChannelsListFailed { message } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channels list failed: {message}");
            // The Find page asked for this list and shows its
            // skeleton while it is outstanding: a failure
            // settles that wait the way the answer does, so
            // the page states the error instead of drawing
            // the skeleton until the timeout.
            app.panels.channel_find_loading = false;
            app.panels.channel_panel_notice = Some(human_error(&message));
        }
        BackendEvent::ChannelFound { channel, code } => {
            // The card belongs to the latest submitted
            // query only: a late answer for a lookup the
            // user already superseded restores nothing.
            if app.panels.channel_lookup_submitted.as_deref() == Some(code.as_str()) {
                app.panels.channel_panel_notice = None;
                app.panels.channel_found_query = Some(code);
                app.panels.channel_found = Some(channel);
            }
        }
        BackendEvent::ChannelLookupFailed { message, code } => {
            // Same staleness rule as the found card: a
            // failure for a superseded lookup must not
            // clear the newer query's card or overwrite
            // the panel with its error.
            if app.panels.channel_lookup_submitted.as_deref() == Some(code.as_str()) {
                let message = core::crash::scrub_for_display(&message);
                tracing::warn!("channel lookup failed: {message}");
                app.panels.channel_found = None;
                app.panels.channel_found_query = None;
                app.panels.channel_panel_notice = Some(human_error(&message));
            }
        }
        BackendEvent::ChannelFollowed { channel } => {
            app.panels.channel_follow_pending.remove(&channel.jid);
            if let Some(session) = &mut app.session.live {
                session.channel_meta.insert(channel.jid.clone(), channel.clone());
            }
            if app.panels.channel_found.as_ref().is_some_and(|c| c.jid == channel.jid) {
                app.panels.channel_found = Some(channel);
            }
            app.panels.channel_panel_notice = None;
        }
        BackendEvent::ChannelFollowFailed { jid, message } => {
            app.panels.channel_follow_pending.remove(&jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel follow failed: {message}");
            app.panels.channel_panel_notice = Some(human_error(&message));
        }
        BackendEvent::ChannelUnfollowed { jid } => {
            if let Some(session) = &mut app.session.live {
                if let Some(meta) = session.channel_meta.get_mut(&jid) {
                    meta.role = backend::LiveChannelRole::Guest;
                }
            }
            if app.panels.channel_found.as_ref().is_some_and(|c| c.jid == jid) {
                if let Some(found) = &mut app.panels.channel_found {
                    found.role = backend::LiveChannelRole::Guest;
                }
            }
        }
        BackendEvent::ChannelUnfollowFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel unfollow failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelCreated { channel } => {
            if let Some(session) = &mut app.session.live {
                session.channel_meta.insert(channel.jid.clone(), channel.clone());
            }
            app.panels.channel_create_open = false;
            app.panels.channel_create_name.clear();
            app.panels.channel_create_desc.clear();
            app.panels.channel_create_error = None;
            // The backend filed the channel's chat row
            // ahead of this event; open it.
            let chat_id = jid_id(&channel.jid);
            if app.chatlist.chats.iter().any(|c| c.id == chat_id) {
                app.select_chat_now(chat_id);
            }
        }
        BackendEvent::ChannelCreateFailed { message } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel create failed: {message}");
            app.panels.channel_create_error = Some(human_error(&message));
            app.panels.channel_create_error_reportable = true;
        }
        BackendEvent::ChannelHistoryFetched { jid, end_of_history, .. } => {
            let chat_id = jid_id(&jid);
            if let Some(session) = &mut app.session.live {
                if end_of_history {
                    session.channel_history.insert(chat_id, HistoryFetch::Exhausted);
                } else {
                    session.channel_history.remove(&chat_id);
                }
            }
        }
        BackendEvent::ChannelHistoryFailed { jid, message } => {
            let chat_id = jid_id(&jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel history failed: {message}");
            // Back to idle: the next open or scroll to the top asks again, like a failed chat
            // history page.
            if let Some(session) = &mut app.session.live {
                session.channel_history.remove(&chat_id);
            }
        }
        BackendEvent::ChannelCountersUpdated { counters } => {
            app.apply_channel_counters(&counters);
        }
        BackendEvent::ChannelReactionSet { jid, server_id, .. } => {
            let chat_id = jid_id(&jid);
            if let Some(mid) = app
                .session
                .live
                .as_ref()
                .and_then(|s| s.server_ids.get(&(chat_id, server_id)).copied())
            {
                app.conversation.pending_reactions.remove(&mid);
                app.conversation.pending_channel_reactions.remove(&mid);
            }
        }
        BackendEvent::ChannelReactionFailed { jid, server_id, message } => {
            let chat_id = jid_id(&jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel reaction failed: {message}");
            let mid = app
                .session
                .live
                .as_ref()
                .and_then(|s| s.server_ids.get(&(chat_id, server_id)).copied());
            if let Some(mid) = mid {
                if let Some(previous) = app.conversation.pending_reactions.remove(&mid) {
                    match &previous {
                        Some(emoji) => {
                            app.conversation.my_reactions.insert(mid, emoji.clone());
                        }
                        None => {
                            app.conversation.my_reactions.remove(&mid);
                        }
                    }
                }
                if let Some(counts) = app.conversation.pending_channel_reactions.remove(&mid) {
                    app.set_message_reactions(chat_id, mid, counts);
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelPollCreated { jid, .. } => {
            // No local echo exists for a channel poll: pull the newest page so the poll lands in
            // the stream from the backend's own record.
            let chat_id = jid_id(&jid);
            if let Some(session) = &mut app.session.live {
                session.channel_history.remove(&chat_id);
            }
            app.fetch_channel_page(&jid, None);
        }
        BackendEvent::ChannelPollFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel poll create failed: {message}");
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelPollVoted { jid, server_id } => {
            let chat_id = jid_id(&jid);
            let mid = app
                .session
                .live
                .as_ref()
                .and_then(|s| s.server_ids.get(&(chat_id, server_id)).copied());
            if let Some(mid) = mid {
                if let Some(session) = &mut app.session.live {
                    session.pending_channel_votes.remove(&mid);
                }
            }
        }
        BackendEvent::ChannelPollVoteFailed { jid, server_id, message } => {
            let chat_id = jid_id(&jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel poll vote failed: {message}");
            let mid = app
                .session
                .live
                .as_ref()
                .and_then(|s| s.server_ids.get(&(chat_id, server_id)).copied());
            if let Some(mid) = mid {
                let previous =
                    app.session.live.as_mut().and_then(|s| s.pending_channel_votes.remove(&mid));
                if let Some(previous) = previous {
                    app.set_poll_my_votes(chat_id, mid, &previous);
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelUpdateEdited { jid, .. } => {
            // Converge on the backend's record of the
            // edit, like a created poll.
            let chat_id = jid_id(&jid);
            if let Some(session) = &mut app.session.live {
                session.channel_history.remove(&chat_id);
            }
            app.fetch_channel_page(&jid, None);
        }
        BackendEvent::ChannelUpdateEditFailed { jid, message_id: pid, message } => {
            let chat_id = jid_id(&jid);
            let mid = message_id(&jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel update edit failed: {message}");
            if let Some((body, edited)) = app.conversation.pending_edits.remove(&mid) {
                // The edit never reached the server: the update keeps its previous body, in the
                // session mirror and the open view alike (the failed chat edit's discipline).
                if let Some(entry) =
                    app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
                {
                    for (_, m) in entry.iter_mut() {
                        if m.id == mid {
                            m.body = body.clone();
                            m.edited = edited;
                        }
                    }
                }
                if app.chatlist.selected_chat == chat_id {
                    app.sync_conversation();
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelUpdateRevoked { jid, message_id: pid } => {
            let chat_id = jid_id(&jid);
            let mid = message_id(&jid, &pid);
            app.conversation.pending_revokes.remove(&mid);
            app.apply_revoke(chat_id, &jid, mid, &pid);
        }
        BackendEvent::ChannelUpdateRevokeFailed { jid, message_id: pid, message } => {
            let chat_id = jid_id(&jid);
            let mid = message_id(&jid, &pid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel update revoke failed: {message}");
            if let Some(previous) = app.conversation.pending_revokes.remove(&mid) {
                if let Some(entry) =
                    app.session.live.as_mut().and_then(|s| s.messages.get_mut(&chat_id))
                {
                    for (_, m) in entry.iter_mut() {
                        if m.id == mid {
                            m.deleted = previous;
                        }
                    }
                }
                if app.chatlist.selected_chat == chat_id {
                    app.sync_conversation();
                }
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ChannelInfoFetched { info } => {
            if let Some(session) = &mut app.session.live {
                session.channel_meta.insert(info.channel.jid.clone(), info.channel.clone());
                session.channel_infos.insert(info.channel.jid.clone(), info);
            }
        }
        BackendEvent::ChannelInfoFailed { message, .. } => {
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("channel info failed: {message}");
            app.panels.channel_info_for = None;
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::GroupInfoSaved { chat_jid } => {
            let chat_id = jid_id(&chat_jid);
            // Outcomes answer saves in dispatch order so this confirmation settles the
            // OLDEST queued save and applies only that save's subject; saves filed after it stay
            // queued for their own outcomes, and a later failure of one of them cannot strand a
            // subject the server never accepted.
            let mut had_entry = false;
            let mut subject: Option<String> = None;
            if let Some((_previous, queue)) = app.conversation.pending_group_info.get_mut(&chat_id)
            {
                had_entry = true;
                subject = queue.pop_front().flatten();
            }
            let drained = had_entry
                && app
                    .conversation
                    .pending_group_info
                    .get(&chat_id)
                    .is_some_and(|(_, queue)| queue.is_empty());
            if drained {
                app.conversation.pending_group_info.remove(&chat_id);
            }
            if had_entry {
                // The save landed: only now does its title apply, and only now is it announced.
                // (Not apply_chat_renamed: that is the heal
                // path, which never overwrites a real name; a
                // confirmed rename replaces it outright.)
                if let Some(subject) = subject {
                    if let Some(session) = &app.session.live {
                        if let Some(store) = &session.store {
                            let _ = store.rename_chat_authoritative(&chat_jid, &subject);
                        }
                    }
                    let mut renamed = false;
                    if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                        // A confirmed rename that lands is a
                        // roster change.
                        renamed = chat.title != subject;
                        chat.title = subject.clone();
                    }
                    if renamed {
                        if let Some(session) = &mut app.session.live {
                            session.note_roster_change();
                        }
                    }
                }
                app.shell.notice = Some(Notice::info("Group info saved.".to_owned()));
            }
        }
        BackendEvent::GroupInfoFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("group info failed: {message}");
            // The title was never applied at click time, so
            // a failure has nothing to restore; a field that
            // did land on the server reconciles through the
            // next group metadata fetch. The failure answers the oldest unsettled save: only
            // its queued subject is spent, and any save filed after it stays armed for its own
            // outcome.
            let drained = match app.conversation.pending_group_info.get_mut(&chat_id) {
                Some((_previous, queue)) => {
                    queue.pop_front();
                    queue.is_empty()
                }
                None => false,
            };
            if drained {
                app.conversation.pending_group_info.remove(&chat_id);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::LeaveGroupFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            let message = core::crash::scrub_for_display(&message);
            tracing::warn!("leave group failed: {message}");
            if let Some(previous) = app.conversation.pending_leave.remove(&chat_id) {
                // Still a member: the chat row's archived flag goes back, mirror and archive alike.
                // The flag is a filter input, so a rollback
                // that actually flips it is a roster change
                let mut restored = false;
                if let Some(c) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                    restored = c.archived != previous;
                    c.archived = previous;
                }
                if restored {
                    if let Some(session) = &mut app.session.live {
                        session.note_roster_change();
                    }
                }
                app.persist_chat_row(chat_id);
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::GroupPictureChanged { chat_jid } => {
            // Our own picture write landed (section 23):
            // reconcile through the avatar pipeline, never
            // by painting the picked bytes as server state.
            app.drop_avatar(&chat_jid);
            app.shell.notice = Some(Notice::info(crate::i18n::t("profile.group_picture_updated")));
        }
        BackendEvent::GroupPictureFailed { message, .. } => {
            app.shell.notice = Some(Notice::error(message));
        }
        BackendEvent::GroupChanged { chat_jid } => {
            // The cached member list for this group is stale: forget that it was fetched. The frame
            // loop's member sync refetches it while the group is open.
            app.panels.groups.members_requested.remove(&jid_id(&chat_jid));
        }
        BackendEvent::GroupMembers { chat_jid, members, own_admin, own_label } => {
            // A participant add's outcome refresh (P2-37):
            // only now does the input clear, and only if it still holds the address that was sent.
            if let Some((awaiting_chat, awaiting_addr)) =
                app.panels.groups.participant_add_awaiting.take()
            {
                if awaiting_chat == jid_id(&chat_jid)
                    && app.panels.add_participant_input.trim() == awaiting_addr
                {
                    app.panels.add_participant_input.clear();
                }
                app.clear_busy_notice();
            }
            app.panels.groups.own_admin.insert(jid_id(&chat_jid), own_admin);
            // The account's own member label rides the same answer; an unset label clears
            // any stale local copy.
            match own_label {
                Some(label) => {
                    app.panels.groups.own_member_labels.insert(jid_id(&chat_jid), label);
                }
                None => {
                    app.panels.groups.own_member_labels.remove(&jid_id(&chat_jid));
                }
            }
            // Member names join the name directory before
            // row resolution masks any of them: mentions of this group's members resolve from here.
            if let Some(session) = &mut app.session.live {
                for (jid, name, _admin, _label) in &members {
                    if !name.is_empty() && !is_unresolved_identifier(name) {
                        session.names.insert(jid.clone(), name.clone());
                    }
                }
            }
            let rows = app.resolve_member_rows(members);
            app.panels.groups.live_members.insert(jid_id(&chat_jid), rows);
        }
        BackendEvent::GroupInviteLink { chat_jid, link } => {
            app.panels.groups.invite_link = Some((jid_id(&chat_jid), link));
        }
        BackendEvent::GroupApprovalState { chat_jid, enabled } => {
            app.panels.groups.approval.insert(jid_id(&chat_jid), enabled);
        }
        BackendEvent::GroupModesState { chat_jid, announce, locked } => {
            app.panels.groups.modes.insert(jid_id(&chat_jid), (announce, locked));
        }
        BackendEvent::GroupPermissionsState {
            chat_jid,
            member_add_admins_only,
            member_link_admins_only,
            no_frequently_forwarded,
            allow_admin_reports,
            limit_sharing,
        } => {
            app.panels.groups.permissions.insert(
                jid_id(&chat_jid),
                crate::state::GroupPermissions {
                    member_add_admins_only,
                    member_link_admins_only,
                    no_frequently_forwarded,
                    allow_admin_reports,
                    limit_sharing,
                },
            );
        }
        BackendEvent::GroupInviteInfo { link, title, member_count, .. } => {
            app.panels.groups.join_preview = Some((link, title, member_count));
            app.panels.groups.join_link_error = None;
        }
        BackendEvent::GroupInviteInfoFailed { message, .. } => {
            app.panels.groups.join_preview = None;
            app.panels.groups.join_link_error = Some(message);
        }
        BackendEvent::GroupHistoryReported { chat_jid, added, refused, report } => {
            apply_group_history_reported(app, &chat_jid, &added, &refused, &report);
        }
        BackendEvent::ParticipantsRefused { op, refused, .. } => {
            // A participant change the server answered per
            // participant: the refused half is spoken by name and reason, one line per participant,
            // like the add-with-history refusals. The half
            // that landed shows in the refreshed member list, which is already on its way.
            let key = match op {
                backend::ParticipantOp::Add => "group.participant_refused_add",
                backend::ParticipantOp::Remove => "group.participant_refused_remove",
                backend::ParticipantOp::Promote => "group.participant_refused_promote",
                backend::ParticipantOp::Demote => "group.participant_refused_demote",
            };
            let lines: Vec<String> = refused
                .iter()
                .map(|(address, reason)| {
                    crate::i18n::tf(key, "address", address).replace("{reason}", reason)
                })
                .collect();
            if !lines.is_empty() {
                app.shell.notice = Some(Notice::error(lines.join(" ")));
            }
        }
        BackendEvent::MemberLabelSet { chat_jid, label } => {
            let chat_id = jid_id(&chat_jid);
            if app.panels.groups.member_label_pending == Some(chat_id) {
                app.panels.groups.member_label_pending = None;
            }
            if label.is_empty() {
                app.panels.groups.own_member_labels.remove(&chat_id);
                app.shell.notice = Some(Notice::info(crate::i18n::t("group.member_label_cleared")));
            } else {
                app.panels.groups.own_member_labels.insert(chat_id, label);
                app.shell.notice = Some(Notice::info(crate::i18n::t("group.member_label_set")));
            }
        }
        BackendEvent::MemberLabelFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            if app.panels.groups.member_label_pending == Some(chat_id) {
                app.panels.groups.member_label_pending = None;
            }
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::MemberLabelChanged { chat_jid, member_jid, label } => {
            // Another member's label changed (or our own,
            // from another device): the roster row follows.
            let chat_id = jid_id(&chat_jid);
            if let Some(rows) = app.panels.groups.live_members.get_mut(&chat_id) {
                if let Some(row) = rows.iter_mut().find(|r| r.address == member_jid) {
                    row.member_label = label;
                }
            }
        }
        BackendEvent::MessageReportedToAdmins { chat_jid: _, message_id: _ } => {
            app.shell.notice = Some(Notice::info(crate::i18n::t("group.report_sent")));
        }
        BackendEvent::ReportToAdminsFailed { message, .. } => {
            app.shell.notice = Some(Notice::error(human_error(&message)));
        }
        BackendEvent::ReportedMessages { chat_jid, reports } => {
            let chat_id = jid_id(&chat_jid);
            // Reporter labels resolve through the name directory when the reporter arrived as an
            // address; a name stays a name. The snippet comes from this device's archive when it
            // holds the message.
            let names: std::collections::HashMap<String, String> =
                app.session.live.as_ref().map(|session| session.names.clone()).unwrap_or_default();
            let archived: Vec<ReportedArchiveRow> = app
                .session
                .live
                .as_ref()
                .and_then(|session| session.store.as_ref())
                .and_then(|store| store.messages(&chat_jid).ok())
                .map(|rows| {
                    rows.into_iter()
                        .map(|(message, _)| {
                            // Kinds whose words live outside the body field (a carousel's
                            // body, a location's name) lend
                            // them to the snippet, so a
                            // reported card never reads as an
                            // empty quote.
                            let body = if message.body.is_empty() {
                                match &message.kind {
                                    backend::LiveMessageKind::Carousel { body, .. } => body.clone(),
                                    backend::LiveMessageKind::Location { name, .. } => name.clone(),
                                    _ => message.body.clone(),
                                }
                            } else {
                                message.body.clone()
                            };
                            (message.id, message.sender_jid, message.sender, message.from_me, body)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rows = reports
                .into_iter()
                .map(|entry| {
                    let reporters = entry
                        .reporters
                        .iter()
                        .map(|reporter| {
                            // An address resolves through
                            // the name directory and masks
                            // when unknown; a display name
                            // (the fake's form) stays as is.
                            if reporter.contains('@') {
                                resolve_person_label("", reporter, &names).0
                            } else {
                                reporter.clone()
                            }
                        })
                        .collect();
                    let snippet = archived.iter().find(|(id, ..)| *id == entry.message_id).map(
                        |(_, sender_jid, sender_name, from_me, body)| {
                            let sender = if *from_me {
                                crate::i18n::t("profile.my_default_name")
                            } else if let Some(name) = sender_name {
                                name.clone()
                            } else if let Some(jid) = sender_jid {
                                resolve_person_label("", jid, &names).0
                            } else {
                                String::new()
                            };
                            (sender, body.clone())
                        },
                    );
                    crate::state::ReportedRow { snippet, reporters }
                })
                .collect();
            if app.panels.groups.reported_error.as_ref().is_some_and(|(id, _)| *id == chat_id) {
                app.panels.groups.reported_error = None;
            }
            app.panels.groups.reported = Some((chat_id, rows));
        }
        BackendEvent::ReportedMessagesFailed { chat_jid, message } => {
            let chat_id = jid_id(&chat_jid);
            app.panels.groups.reported_error = Some((chat_id, human_error(&message)));
        }
        BackendEvent::JoinRequests { chat_jid, requests } => {
            let rows = app.resolve_request_rows(requests);
            app.panels.groups.join_requests = Some((jid_id(&chat_jid), rows));
        }
        BackendEvent::ChatCommunity { chat_jid, parent_jid, is_parent } => {
            let chat_id = jid_id(&chat_jid);
            if is_parent {
                app.session.chat_parents.insert(chat_id, chat_id);
            }
            if let Some(parent) = &parent_jid {
                app.session.chat_parents.insert(chat_id, jid_id(parent));
            }
            // The child's community tag is the parent's
            // title; the parent's tag is its own title.
            let tag = if is_parent {
                app.chatlist.chats.iter().find(|c| c.id == chat_id).map(|c| c.title.clone())
            } else if let Some(parent) = &parent_jid {
                let pid = jid_id(parent);
                app.chatlist.chats.iter().find(|c| c.id == pid).map(|c| c.title.clone())
            } else {
                None
            };
            if let Some(tag) = tag.filter(|t| !t.is_empty() && !is_unresolved_identifier(t)) {
                if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                    chat.community = Some(tag);
                }
            }
            if !is_parent && parent_jid.is_none() {
                // A group reporting no community stands
                // alone: an unlink (or a deactivation the
                // server already applied) clears the mapping
                // and the tag an earlier link had set.
                app.session.chat_parents.remove(&chat_id);
                if let Some(chat) = app.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                    chat.community = None;
                }
            }
        }
        event => return Some(event),
    }
    None
}

/// The group-history share outcome, spoken in parts: who was
/// added, who was refused and why, and what became of the
/// history share itself. Extracted from `try_apply` unchanged.
fn apply_group_history_reported(
    app: &mut App,
    chat_jid: &str,
    added: &[String],
    refused: &[(String, String)],
    report: &backend::HistoryShareReport,
) {
    let chat_id = jid_id(chat_jid);
    // The outcome speaks in parts, each one only
    // what the backend actually reported:
    // who was added, who was refused and why, and
    // what became of the history share itself.
    let mut parts: Vec<String> = Vec::new();
    if !added.is_empty() {
        parts.push(crate::i18n::tf("group.history_added", "count", &added.len().to_string()));
    }
    for (address, reason) in refused {
        parts.push(
            crate::i18n::tf("group.history_refused", "address", address)
                .replace("{reason}", reason),
        );
    }
    let mut failed = false;
    match report {
        backend::HistoryShareReport::Shared { messages } => {
            parts.push(crate::i18n::tf("group.history_shared", "count", &messages.to_string()));
            if app.panels.groups.history_retry_chat == Some(chat_id) {
                app.panels.groups.history_retry_chat = None;
            }
        }
        backend::HistoryShareReport::NotRequested => {}
        backend::HistoryShareReport::Skipped { reason } => {
            parts.push(crate::i18n::tf("group.history_skipped", "reason", reason));
        }
        backend::HistoryShareReport::Failed { error, retryable } => {
            failed = true;
            parts.push(error.clone());
            if *retryable {
                app.panels.groups.history_retry_chat = Some(chat_id);
            }
        }
    }
    if !parts.is_empty() {
        let text = parts.join(" ");
        app.shell.notice = Some(if failed { Notice::error(text) } else { Notice::info(text) });
    }
}

/// The reported participating set replaces the local one
/// wholesale: it is the server's answer to who this account
/// participates in, so a community missing from it stops being
/// offered even if roster tags still mention it.
fn apply_participating_communities(app: &mut App, communities: Vec<backend::CommunityOverview>) {
    for overview in &communities {
        let chat_id = jid_id(&overview.jid);
        if let Some(session) = &mut app.session.live {
            session.jids.insert(chat_id, overview.jid.clone());
        }
        app.session.chat_parents.insert(chat_id, chat_id);
        // The announcement chat must resolve for the home even
        // when the parent group never joined the roster: park
        // it in the session announcement slot, outside the chat
        // list, like a created community's announcement.
        let known = app.chatlist.chats.iter().any(|c| c.id == chat_id)
            || app.session.session_announcements.iter().any(|c| c.id == chat_id);
        if !known {
            if let Some(name) = overview.name.clone().filter(|n| !n.trim().is_empty()) {
                let avatar_seed = name.bytes().fold(0u8, u8::wrapping_add);
                app.session.session_announcements.push(core::model::Chat {
                    id: chat_id,
                    kind: core::model::ChatKind::Group,
                    title: crate::i18n::t("community.announcements"),
                    subtitle: "Community announcements".to_owned(),
                    preview: String::new(),
                    preview_sender: None,
                    preview_mine: false,
                    preview_delivery: None,
                    preview_media: None,
                    time: String::new(),
                    unread: 0,
                    mentions: 0,
                    pinned: false,
                    muted: false,
                    mute_until: 0,
                    favorite: false,
                    avatar_seed,
                    verified: false,
                    meta_ai: false,
                    community: Some(name),
                    archived: false,
                    locked: false,
                    ephemeral_secs: 0,
                    messages: Vec::new(),
                });
            }
        }
    }
    app.session.participating_communities = communities;
    app.session.participating_loaded = true;
}

/// One community's subgroup answer: subgroups the account has
/// not joined are held outside the chat list, with the
/// server-reported subject and count, until a join lands them
/// in the roster.
fn apply_community_subgroups(
    app: &mut App,
    community_jid: &str,
    subgroups: Vec<backend::CommunitySubgroupInfo>,
) {
    let parent_id = jid_id(community_jid);
    let parent_name = app
        .session
        .participating_communities
        .iter()
        .find(|o| o.jid == community_jid)
        .and_then(|o| o.name.clone())
        .or_else(|| app.chatlist.chats.iter().find(|c| c.id == parent_id).map(|c| c.title.clone()));
    for info in &subgroups {
        let sg_id = jid_id(&info.jid);
        if let Some(session) = &mut app.session.live {
            session.jids.insert(sg_id, info.jid.clone());
        }
        if !app.chatlist.chats.iter().any(|c| c.id == sg_id) && sg_id != parent_id {
            let chat = core::model::Chat {
                id: sg_id,
                kind: core::model::ChatKind::Group,
                title: info.subject.clone(),
                subtitle: String::new(),
                preview: match info.participant_count {
                    Some(count) => {
                        crate::i18n::tf("community.members_count", "count", &count.to_string())
                    }
                    None => String::new(),
                },
                preview_sender: None,
                preview_mine: false,
                preview_delivery: None,
                preview_media: None,
                time: String::new(),
                unread: 0,
                mentions: 0,
                pinned: false,
                muted: false,
                mute_until: 0,
                favorite: false,
                avatar_seed: info.jid.bytes().fold(0u8, u8::wrapping_add),
                verified: false,
                meta_ai: false,
                community: parent_name.clone(),
                archived: false,
                locked: false,
                ephemeral_secs: 0,
                messages: Vec::new(),
            };
            match app.session.community_other_chats.iter_mut().find(|c| c.id == sg_id) {
                Some(existing) => *existing = chat,
                None => app.session.community_other_chats.push(chat),
            }
        }
    }
    app.session.community_subgroups.insert(parent_id, subgroups);
}

/// A subgroup join landed: the roster entry carries its
/// community parent, so the plain upsert path files it under
/// the community; the not-joined holding entry goes.
fn apply_community_subgroup_joined(app: &mut App, group: &backend::LiveChat) {
    let chat_id = jid_id(&group.jid);
    app.session.community_other_chats.retain(|c| c.id != chat_id);
    app.panels.joined_community_groups.insert(chat_id);
    let title = group.title.clone();
    app.apply_chat_upsert(group);
    app.shell.notice = Some(Notice::info(crate::i18n::tf("community.joined", "name", &title)));
}

/// A subgroup join that first needs membership approval: the
/// account is not in the group, and the notice says the
/// request is pending instead of claiming a join.
fn apply_subgroup_join_approval_required(app: &mut App, subgroup_jid: &str) {
    let chat_id = jid_id(subgroup_jid);
    let title = app
        .session
        .community_other_chats
        .iter()
        .find(|c| c.id == chat_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    app.shell.notice =
        Some(Notice::info(crate::i18n::tf("community.join_approval", "name", &title)));
}

/// The participants across a community's linked groups land
/// as the community's member rows, with display names learned
/// into the session name cache on the way.
fn apply_community_linked_participants(
    app: &mut App,
    community_jid: &str,
    members: Vec<backend::GroupMemberRow>,
) {
    if let Some(session) = &mut app.session.live {
        for (jid, name, _admin, _label) in &members {
            if !name.is_empty() && !is_unresolved_identifier(name) {
                session.names.insert(jid.clone(), name.clone());
            }
        }
    }
    let rows = app.resolve_member_rows(members);
    app.session.community_linked_members.insert(jid_id(community_jid), rows);
}
