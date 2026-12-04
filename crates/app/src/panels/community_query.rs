//! Community query side wiring for the Communities surfaces:
//! the participating set the server reports, the per-community
//! subgroup and linked-participant fetches, and the live
//! subgroup join. Split out of `panels/communities.rs` so the
//! panel file keeps its pre-split size; the panel calls these
//! helpers at the points where the query state is consulted.

use crate::state::{App, MemberRow, Notice};
use crate::theme::{rgb, SP_1};
use core::model::{Chat, Community};
use core::theme::Tokens;
use eframe::egui::{self, FontId, RichText};

/// The communities derived from the server's participating
/// set, once that answer has landed: a community the fetch did
/// not report is not offered, however the roster tags read.
/// Subgroup membership comes from the query side's subgroup
/// list when it has landed for the community, and from the
/// learned parent structure until then.
pub(crate) fn participating_derived(app: &App) -> Vec<Community> {
    let mut derived: Vec<Community> = app
        .session
        .participating_communities
        .iter()
        .map(|overview| {
            let id = crate::live::jid_id(&overview.jid);
            let name = overview
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .or_else(|| app.chatlist.chats.iter().find(|c| c.id == id).map(|c| c.title.clone()))
                .unwrap_or_else(|| overview.jid.clone());
            let (mut group_chat_ids, mut other_group_ids) =
                match app.session.community_subgroups.get(&id) {
                    Some(subgroups) => {
                        let mut joined = Vec::new();
                        let mut other = Vec::new();
                        for sg in subgroups {
                            let sg_id = crate::live::jid_id(&sg.jid);
                            if sg_id == id {
                                continue;
                            }
                            if app.chatlist.chats.iter().any(|c| c.id == sg_id) {
                                joined.push(sg_id);
                            } else {
                                other.push(sg_id);
                            }
                        }
                        (joined, other)
                    }
                    None => {
                        let joined = app
                            .session
                            .chat_parents
                            .iter()
                            .filter(|(_, p)| **p == id)
                            .map(|(c, _)| *c)
                            .filter(|c| *c != id)
                            .collect::<Vec<u64>>();
                        (joined, Vec::new())
                    }
                };
            group_chat_ids.sort_unstable();
            group_chat_ids.dedup();
            other_group_ids.dedup();
            let avatar_seed = name.bytes().fold(0u8, u8::wrapping_add);
            Community {
                id,
                name,
                description: overview.description.clone(),
                avatar_seed,
                announcement_chat_id: id,
                group_chat_ids,
                other_group_ids,
            }
        })
        .collect();
    for created in &app.session.session_communities {
        if !derived.iter().any(|c| c.name == created.name) {
            derived.push(created.clone());
        }
    }
    derived
}

/// The not-yet-joined groups of a community in live mode,
/// resolved from the query side's subgroup reports (held
/// outside the chat list until joined).
pub(crate) fn live_other_groups(app: &App, community: &Community) -> Vec<Chat> {
    community
        .other_group_ids
        .iter()
        .filter(|id| !app.panels.joined_community_groups.contains(id))
        .filter_map(|id| app.session.community_other_chats.iter().find(|c| c.id == *id).cloned())
        .collect()
}

/// The query side's per-community fetches, once per community
/// per session: the subgroup list (which decides the
/// your-groups and other-groups sections) and the linked-group
/// participants (the member list's community-wide rows). The
/// marks stand only when the sends actually left.
pub(crate) fn send_community_query_fetches(app: &mut App, announcement_id: u64) {
    if app.session.live_mode && !app.session.community_query_requested.contains(&announcement_id) {
        if let Some(jid) = app.live_jid(announcement_id) {
            let subgroups_sent =
                app.send_backend_outcome(backend::BackendCommand::FetchCommunitySubgroups {
                    community_jid: jid.clone(),
                });
            let members_sent = app.send_backend_outcome(
                backend::BackendCommand::FetchCommunityLinkedParticipants { community_jid: jid },
            );
            if subgroups_sent && members_sent {
                app.session.community_query_requested.insert(announcement_id);
            }
        }
    }
}

/// Live mode refreshes the participating set from the server
/// once per session: until the answer lands the panel shows
/// the tag-derived set, and the answer then replaces it
/// wholesale.
pub(crate) fn refresh_participating_once(app: &mut App) {
    if app.session.live_mode
        && !app.session.participating_requested
        && app.send_backend_outcome(backend::BackendCommand::FetchParticipatingCommunities)
    {
        app.session.participating_requested = true;
    }
}

/// The community's member rows in live mode: the linked-group
/// participants are the community's member list; the parent
/// group's own list is the fallback until that answer lands
/// (and the whole list when the community has no linked
/// groups).
pub(crate) fn linked_members_or_fallback(app: &App, announcement_id: u64) -> Vec<MemberRow> {
    match app.session.community_linked_members.get(&announcement_id) {
        Some(rows) if !rows.is_empty() => rows.clone(),
        _ => app.panels.groups.live_members.get(&announcement_id).cloned().unwrap_or_default(),
    }
}

/// A live join goes through the library's subgroup join: the
/// group joins the chat list only when the backend's joined
/// answer lands (or reports that approval is required first).
pub(crate) fn handle_live_join(app: &mut App, announcement_id: u64, id: u64, other_owned: &[Chat]) {
    let joined_title = other_owned.iter().find(|c| c.id == id).map(|c| c.title.clone());
    if let (Some(parent_jid), Some(subgroup_jid)) =
        (app.live_jid(announcement_id), app.live_jid(id))
    {
        if app.send_backend_outcome(backend::BackendCommand::JoinCommunitySubgroup {
            community_jid: parent_jid,
            subgroup_jid,
        }) {
            app.shell.notice = Some(Notice::busy(crate::i18n::tf(
                "community.joining",
                "name",
                &joined_title.unwrap_or_default(),
            )));
        }
    }
}

/// The community query state belonged to the ended session:
/// the next session re-fetches its own participating set and
/// subgroup lists.
pub(crate) fn reset_query_state(app: &mut App) {
    app.session.participating_communities = Vec::new();
    app.session.participating_loaded = false;
    app.session.participating_requested = false;
    app.session.community_subgroups.clear();
    app.session.community_query_requested.clear();
    app.session.community_other_chats = Vec::new();
    app.session.community_linked_members.clear();
}

/// The demo cover photo is demo-only: live rows resolve each
/// community's own picture through the avatar pipeline.
pub(crate) fn ensure_demo_cover(app: &mut App, ctx: &egui::Context) {
    if !app.session.live_mode && app.media.photo_texture.is_none() {
        app.media.photo_texture = Some(crate::media::demo_photo(ctx));
    }
}

/// A section caption on the community home ("Announcements",
/// "Groups you're in"). Moved unchanged from
/// `panels/communities.rs`.
pub(crate) fn section_label(ui: &mut egui::Ui, t: Tokens, text: &str) {
    ui.label(RichText::new(text).font(FontId::proportional(14.0)).color(rgb(t.text_secondary)));
    ui.add_space(SP_1);
}

/// Moved unchanged from `panels/communities.rs`.
pub(crate) fn collapsed_description(desc: &str) -> String {
    if desc.chars().count() <= crate::community::DESC_COLLAPSED_CHARS {
        return desc.to_owned();
    }
    let cut = crate::widgets::truncate_chars(desc, crate::community::DESC_COLLAPSED_CHARS);
    // Back the cut up to the last word boundary inside it, so the
    // ellipsis never lands mid-word. A single word longer than
    // the whole budget has no boundary to back up to and keeps
    // the hard char cut.
    let cut = match cut.rfind(char::is_whitespace) {
        Some(idx) => &cut[..idx],
        None => &cut[..],
    };
    let cut = cut.trim_end();
    format!("{cut}...")
}

/// The parent group's member fetch, once per home session:
/// the fetch-once mark stands only when the fetch actually
/// left. Moved unchanged from `draw_community_home`.
pub(crate) fn send_parent_members_fetch(app: &mut App, announcement_id: u64) {
    if app.session.live_mode && !app.panels.groups.members_requested.contains(&announcement_id) {
        if let Some(jid) = app.live_jid(announcement_id) {
            if app
                .send_backend_outcome(backend::BackendCommand::FetchGroupMembers { chat_jid: jid })
            {
                app.panels.groups.members_requested.insert(announcement_id);
            }
        }
    }
}

/// The menu hairline before a danger item, in the standard
/// soft form (design standard, hairline discipline): inset to
/// the item text line at the soft alpha. Moved unchanged from
/// `panels/communities.rs`.
pub(crate) fn menu_hairline(ui: &mut egui::Ui, t: Tokens) {
    ui.add_space(SP_1);
    let (line, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    let inset = crate::theme::LIST_PANEL_INSET_X as f32;
    let c = rgb(t.border);
    ui.painter().hline(
        (line.left() + inset)..=(line.right() - inset),
        line.center().y,
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 100)),
    );
    ui.add_space(SP_1);
}
