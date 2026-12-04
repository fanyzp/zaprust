//! The profile dock itself: `App::draw_profile_dock` composes the
//! building blocks from `super::dock` into the per-kind info
//! surface, and the App methods under it apply the actions the
//! dock gathers (group edits, participant ops, block toggles).

use super::dock::{
    dock_card_section, dock_info_row, dock_prose, dock_row, dock_separator, ephemeral_value,
    info_bottom_rows, on_off, profile_ai_body, profile_counts_section, profile_header,
    profile_user_body, InfoDanger, DOCK_LABEL_X,
};
use super::{
    group_permissions::{draw_group_mode_rows, draw_group_permission_rows},
    profile_kind, ProfileIntents, ProfileKind,
};
use crate::icons::Icon;
use crate::state::{App, Notice, UiConfirm};
use crate::theme::{rgb, SP_1, SP_2, SP_3};
use crate::widgets::{button, text_field, Btn};
use core::model::ChatKind;
use eframe::egui::{self, RichText};

impl App {
    /// Whether a group member row names the contact whose
    /// dock this is. Member rows carry full JIDs (the backend
    /// emits them and the member resolver preserves them), so
    /// the comparison is JID to JID, never against a bare
    /// user part: device suffixes are stripped on both sides,
    /// and the session's saved contact forms bridge the
    /// phone and LID forms of the same person.
    pub(crate) fn member_row_is_contact(&self, address: &str, contact_jid: &str) -> bool {
        fn bare(jid: &str) -> String {
            match jid.split_once('@') {
                Some((user, server)) => {
                    format!("{}@{server}", user.split(':').next().unwrap_or(user))
                }
                None => jid.to_owned(),
            }
        }
        let address = bare(address);
        let contact = bare(contact_jid);
        if address == contact {
            return true;
        }
        if let Some(session) = &self.session.live {
            let canonical = |j: &str| {
                session
                    .saved_contact_forms
                    .get(j)
                    .map_or_else(|| j.to_owned(), Clone::clone)
            };
            if canonical(&address) == canonical(&contact) {
                return true;
            }
        }
        false
    }

    /// The phone number to prefill for a contact JID, or an
    /// empty string when the contact has no known number
    /// form: the JID itself when it is a number JID, else the
    /// saved form that resolves to or from it. An @lid JID's
    /// own digits are not a phone number and never land in
    /// the phone field.
    pub(crate) fn contact_phone_form(&self, jid: &str) -> String {
        let digits = |j: &str| j.split(['@', ':']).next().unwrap_or(j).to_owned();
        if jid.ends_with("@s.whatsapp.net") {
            return digits(jid);
        }
        if let Some(session) = &self.session.live {
            if let Some(canonical) = session
                .saved_contact_forms
                .get(jid)
                .filter(|c| c.ends_with("@s.whatsapp.net"))
            {
                return digits(canonical);
            }
            if let Some((form, _)) = session
                .saved_contact_forms
                .iter()
                .find(|(form, canonical)| canonical == &jid && form.ends_with("@s.whatsapp.net"))
            {
                return digits(form);
            }
        }
        String::new()
    }

    /// The messages the profile dock's counts and gallery
    /// describe: the loaded conversation, falling back to the
    /// chat's archived messages when nothing is loaded, so a
    /// count can never contradict the conversation it
    /// describes.
    pub(crate) fn profile_count_source<'a>(
        &'a self,
        chat: &'a core::model::Chat,
    ) -> &'a [core::model::Message] {
        if self.conversation.conversation.is_empty() {
            &chat.messages
        } else {
            &self.conversation.conversation
        }
    }

    /// The chat info surface, drawn into the docked right panel
    /// the conversation reserves for it (see `draw_conversation`,
    /// which owns the panel and its width animation). The dock
    /// header carries the info title and the close button; the
    /// body below scrolls inside the panel. While `exiting` (the
    /// close animation is playing out) the body still renders, so
    /// the panel never blanks mid-slide, but every intent it
    /// gathers is discarded, the same contract the old popup
    /// exit used.
    pub(crate) fn draw_profile_dock(&mut self, ui: &mut egui::Ui, exiting: bool) {
        let Some(chat) =
            self.chatlist.chats.iter().find(|c| c.id == self.chatlist.selected_chat).cloned()
        else {
            self.panels.profile_open = false;
            return;
        };
        // The dock's counts and gallery index the chat's whole
        // history: page the archive into the mirror before
        // either reads the conversation, or both would
        // silently describe only the retained window.
        // The latch makes the repeat calls here no-ops.
        if self.session.live_mode {
            self.page_chat_fully(chat.id);
        }
        let t = self.tokens();
        let kind = profile_kind(&chat);
        // A failed-fetch latch belongs to the chat the dock
        // shows: painting the dock for another chat ends the
        // latched chat's visit, so its latch releases here,
        // the way the close leg releases the shown chat's.
        // The shown chat's own latch stands, so
        // staying on it does not redispatch.
        if self.session.live.is_some() {
            let shown_jid = self.live_jid(chat.id);
            self.panels.business.profiles_failed.retain(|jid, _| Some(jid) == shown_jid.as_ref());
        }
        let ctx = ui.ctx().clone();
        let header_photo = self.chat_avatar_photo(&ctx, &chat);
        // Live group: fetch the real member list once per opening.
        if chat.kind == ChatKind::Group
            && self.session.live.is_some()
            && !self.panels.groups.members_requested.contains(&chat.id)
        {
            if let Some(jid) = self.live_jid(chat.id) {
                // The fetch-once mark stands only when the
                // fetch actually left.
                if self.send_backend_outcome(backend::BackendCommand::FetchGroupMembers {
                    chat_jid: jid,
                }) {
                    self.panels.groups.members_requested.insert(chat.id);
                }
            }
        }
        // Live contact: fetch the business profile once per
        // opening (parity P10, row 130). A contact with no
        // business profile answers None and gets no section.
        if kind == ProfileKind::User {
            if let Some(jid) = self.live_jid(chat.id) {
                self.ensure_business_profile(&jid);
                // QA hook (--catalog): stage the catalog open
                // for this chat and kick its fetches, exactly
                // as the section's catalog row does on click.
                if self.panels.business.catalog_qa_open
                    && self.panels.business.catalog_open_for.is_none()
                {
                    self.panels.business.catalog_open_for = Some(jid.clone());
                    let plan =
                        self.panels.business.catalogs.get(&jid).map(|state| state.fetch_plan());
                    let (fetch_catalog, fetch_collections) = match plan {
                        None => (true, true),
                        Some((catalog, collections)) => (catalog, collections),
                    };
                    let collections_sent = fetch_collections
                        && self.send_backend_outcome(backend::BackendCommand::FetchCollections {
                            chat_jid: jid.clone(),
                        });
                    if fetch_catalog
                        && self.send_backend_outcome(backend::BackendCommand::FetchCatalog {
                            chat_jid: jid.clone(),
                            after: None,
                        })
                    {
                        self.panels.business.catalogs.entry(jid.clone()).or_insert_with(|| {
                            crate::state::CatalogState {
                                products: Vec::new(),
                                after: None,
                                loading: true,
                                failed: None,
                                collections: None,
                                collections_loading: false,
                                landed: false,
                            }
                        });
                    }
                    if collections_sent {
                        if let Some(state) = self.panels.business.catalogs.get_mut(&jid) {
                            state.collections_loading = true;
                        }
                    }
                }
            }
        }
        if self.panels.profile_form_for != Some(chat.id) {
            // The gallery belongs to the chat it was opened
            // from; switching chats starts back at the profile.
            // The first open of a chat (no previous form) keeps
            // a section seeded for it, which is how the QA
            // flags stage the gallery.
            if matches!(self.panels.profile_form_for, Some(prev) if prev != chat.id) {
                self.panels.gallery_section = None;
                self.shell.disappearing_open = false;
                self.panels.profile_starred = false;
                self.panels.profile_chat_lock = false;
            }
            self.panels.profile_form_for = Some(chat.id);
            self.panels.group_subject_edit = chat.title.clone();
            self.panels.group_desc_edit = String::new();
            self.panels.add_participant_input = String::new();
            self.panels.add_member_open = false;
            self.panels.groups.member_search.clear();
            self.panels.groups.member_search_open = false;
            self.panels.groups.members_expanded = false;
            self.panels.groups.member_label_open = false;
            // The member-label draft reseeds for the new chat.
            self.panels.groups.member_label_draft_chat = None;
        }
        let live_members = self.panels.groups.live_members.get(&chat.id).cloned();
        let mut close = false;
        // The docked header's edit pencil was clicked: applied
        // after the draw like the other header actions.
        let mut edit_pencil = false;
        let mut toggle_mute = false;
        let mut export = false;
        let mut open_sibling: Option<u64> = None;
        // The group settings' Change photo button defers its
        // file pick to after the dock draw (the pick is a
        // blocking OS dialog; the section closures only record
        // the intent).
        let mut group_photo_pick = false;
        let mut intents = ProfileIntents::default();
        // Gallery clicks (section 25), applied after the draw.
        let mut gallery_actions = super::gallery::GalleryActions::default();
        // Disappearing-panel clicks, applied the same way.
        let mut disappearing_actions = super::disappearing::DisappearingActions::default();
        // Dock sub-page clicks (starred page), applied the same way.
        let mut subpage_actions = super::subpages::DockSubpageActions::default();
        // Backend commands the business surfaces queue during
        // the draw; sent when the draw is done.
        let mut dock_commands: Vec<backend::BackendCommand> = Vec::new();
        // Whether demo fixtures may stand in as content in the
        // gallery's tiles (the one predicate every fixture
        // lookup gates on).
        let demo_allowed = self.demo_fixtures_allowed();
        // The business Share row was clicked: the notice is
        // posted after the draw, like every dock outcome.
        let mut business_share = false;
        // The business Add circle was clicked: the contact
        // form opens after the draw, like every dock outcome.
        let mut add_contact = false;

        // Member names for groups: the subtitle lists participants
        // in demo data; in live mode fall back to recent senders.
        let members: Vec<String> = if chat.kind == ChatKind::Group {
            if chat.subtitle.contains(',') && !chat.subtitle.contains("live") {
                chat.subtitle
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.starts_with('+'))
                    .map(str::to_owned)
                    .collect()
            } else {
                let mut seen: Vec<String> = Vec::new();
                for m in &self.conversation.conversation {
                    if let Some(s) = &m.sender {
                        if !seen.contains(s) {
                            seen.push(s.clone());
                        }
                    }
                }
                seen
            }
        } else {
            Vec::new()
        };
        let extra_members = chat
            .subtitle
            .split(',')
            .find_map(|part| {
                let part = part.trim();
                part.strip_prefix('+').and_then(|n| n.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        // The counts come from the conversation's own messages:
        // the loaded conversation, falling back to the chat's
        // archived messages when nothing is loaded, so a count
        // can never contradict the conversation it describes.
        let count_source = self.profile_count_source(&chat);
        let counts = core::model::conversation_counts(count_source);
        let (media_count, link_count, doc_count) = (counts.media, counts.links, counts.docs);
        // Cloned first: resolving textures borrows the
        // media state mutably, which the borrowed count
        // source would forbid.
        let strip_msgs: Vec<core::model::Message> = core::model::gallery_media(count_source)
            .into_iter()
            .rev()
            .filter(|m| !m.is_view_once())
            .take(4)
            .cloned()
            .collect();
        let strip_tiles =
            super::members_panel::group_strip_tiles(self, &chat, &strip_msgs, demo_allowed, &ctx);
        let siblings: Vec<(u64, String)> = chat
            .community
            .as_ref()
            .map(|name| {
                self.chatlist
                    .chats
                    .iter()
                    .filter(|c| c.id != chat.id && c.community.as_deref() == Some(name.as_str()))
                    .map(|c| (c.id, c.title.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // The user variant's identifier line: the live JID
        // when live, nothing otherwise (demo data has no
        // address to show, and no caption stands in for one).
        let user_id_line: Option<String> =
            if kind == ProfileKind::User { self.live_jid(chat.id) } else { None };
        // Header status line + variant inputs, resolved per kind.
        let subtitle = match kind {
            ProfileKind::Group => {
                let n = members.len() + extra_members;
                if n > 0 {
                    crate::i18n::tf("profile.member_count", "count", &n.to_string())
                } else {
                    "Group".to_string()
                }
            }
            ProfileKind::Channel => {
                // Live channels carry no subtitle (the backend
                // surfaces no subscriber count), so the line is
                // the bare kind word rather than a dangling
                // separator after nothing.
                if chat.subtitle.is_empty() {
                    crate::i18n::t("profile.channel_plain")
                } else {
                    crate::i18n::tf("profile.channel_line", "subtitle", &chat.subtitle)
                }
            }
            ProfileKind::Ai => crate::i18n::t("profile.meta_ai_line"),
            // Native prints the contact's number centered
            // under the name; presence stays in the
            // conversation header, where it belongs. Demo
            // chats carry no address, so their line stays the
            // header line (the fixture's status text).
            ProfileKind::User => match &user_id_line {
                Some(jid) => super::identity::format_phone_number(jid),
                None => self.header_subtitle(&chat),
            },
        };
        // The user variant's About text.
        // In live mode the About is the contact's fetched About
        // (the backend's USync read), never the header subtitle:
        // the subtitle is presence ("online", "last seen ..."),
        // and deriving About from it conflated the two, showing
        // a presence line as an About or hiding a real About
        // behind one. The fetch is asked for once per contact
        // per session, below; until its answer lands in the
        // cache there is no About section. Demo mode has no
        // fetch, so its About stays the fixture's status line:
        // the section appears when the subtitle is a status line
        // rather than a presence line.
        let user_about: Option<String> = if kind == ProfileKind::User {
            if self.session.live_mode {
                user_id_line
                    .as_ref()
                    .and_then(|jid| self.session.contact_about.get(jid))
                    .filter(|about| !about.trim().is_empty())
                    .cloned()
            } else {
                let s = chat.subtitle.trim();
                let presence = s == "online"
                    || s.starts_with("last seen")
                    || s.starts_with("typing")
                    || s.is_empty();
                if presence {
                    None
                } else {
                    Some(chat.subtitle.clone())
                }
            }
        } else {
            None
        };
        let user_username =
            super::identity::contact_username_fetch(self, kind, &user_id_line, &mut dock_commands);
        // Groups in common with this contact, from real
        // membership data: live mode matches the contact's
        // number against each group's fetched member rows
        // (a group whose members were never fetched shows
        // nothing rather than a guess); demo mode reads the
        // fixture's member lists (see contact.rs).
        let common_groups: Vec<super::contact::CommonGroup> = if kind == ProfileKind::User {
            let shared: Vec<(u64, String, Option<String>, String)> =
                if let Some(jid) = &user_id_line {
                    self.chatlist
                        .chats
                        .iter()
                        .filter(|c| c.kind == core::model::ChatKind::Group && !c.locked)
                        .filter_map(|c| {
                            let rows = self.panels.groups.live_members.get(&c.id)?;
                            let names: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
                            rows.iter()
                                .any(|r| self.member_row_is_contact(&r.address, jid))
                                .then(|| {
                                    (c.id, c.title.clone(), c.community.clone(), names.join(", "))
                                })
                        })
                        .collect()
                } else {
                    let first = chat.title.split_whitespace().next().unwrap_or("");
                    super::contact::demo_common_groups(&self.chatlist.chats, first)
                };
            shared
                .into_iter()
                .filter_map(|(id, _, _, members_line)| {
                    let group = self.chatlist.chats.iter().find(|c| c.id == id).cloned()?;
                    let photo = self.chat_avatar_photo(&ctx, &group);
                    Some(super::contact::CommonGroup {
                        caption: group.community.clone(),
                        chat: group,
                        members_line,
                        photo,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let contact_rows = super::dock::ContactRows {
            name: chat.title.clone(),
            blocked: self.session.blocked_chats.contains(&chat.id),
        };
        let ai_description: String = if self.session.live_mode {
            crate::i18n::t("profile.meta_ai_desc")
        } else {
            crate::i18n::t("profile.meta_ai_desc_demo")
        };
        let ai_suggestions: Vec<String> = [
            "profile.meta_suggest_1",
            "profile.meta_suggest_2",
            "profile.meta_suggest_3",
            "profile.meta_suggest_4",
        ]
        .iter()
        .map(|k| crate::i18n::t(k))
        .collect();

        // Dock header: the info title for this kind of chat and
        // the close button only. Mute is a row in the body
        // below, where the dock's other settings live.
        let info_title = match kind {
            ProfileKind::Group => crate::i18n::t("profile.group_info"),
            ProfileKind::Channel => crate::i18n::t("profile.channel_info"),
            ProfileKind::User | ProfileKind::Ai => crate::i18n::t("profile.contact_info"),
        };
        // A takeover body (the catalog, the disappearing
        // panel, the gallery) carries its own header: a back
        // arrow and its own title. While one is active the
        // info header above it must not stack, so the dock
        // shows only the takeover's header, like the native
        // standalone panels.
        let catalog_takeover = kind == ProfileKind::User
            && user_id_line
                .as_deref()
                .is_some_and(|jid| self.panels.business.catalog_open_for.as_deref() == Some(jid));
        let takeover = catalog_takeover
            || self.shell.disappearing_open
            || self.panels.gallery_section.is_some();
        // The header row is allocated at a fixed height (the
        // buttons' 28 px): a bare `with_layout` would hand the
        // child the panel's whole remaining rect and centre the
        // row across all of it. The same applies to every
        // horizontal row in the dock (name row, member rows, the
        // add forms): all go through `allocate_ui_with_layout`
        // with an explicit height.
        if !takeover {
            // Native header anatomy: the close (or, on a drilled
            // sub-page, back) button sits at the left edge and
            // the title follows it. The verify panel's header is
            // two lines: its title and the chat's display name
            // under it; the starred and chat lock pages carry
            // their own one-line titles the same way.
            let verify = self.panels.profile_verify;
            let starred_page = self.panels.profile_starred;
            let lock_page = self.panels.profile_chat_lock;
            let subpage = verify || starred_page || lock_page;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), if verify { 40.0 } else { 28.0 }),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let (btn_icon, btn_tip) = if subpage {
                        (Icon::ArrowBack, crate::i18n::t("common.back"))
                    } else {
                        (Icon::X, crate::i18n::t("common.close"))
                    };
                    if crate::widgets::icon_button(ui, t, btn_icon, 28.0, &btn_tip, None).clicked()
                        && !exiting
                    {
                        if verify {
                            self.panels.profile_verify = false;
                        } else if starred_page {
                            self.panels.profile_starred = false;
                        } else if lock_page {
                            self.panels.profile_chat_lock = false;
                        } else {
                            close = true;
                        }
                    }
                    ui.add_space(SP_2);
                    if verify {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(crate::i18n::t("profile.verify_title"))
                                    .font(crate::theme::semibold(15.0))
                                    .color(rgb(t.text_primary)),
                            );
                            ui.label(
                                RichText::new(self.display_chat_title(&chat))
                                    .size(12.0)
                                    .color(rgb(t.text_secondary)),
                            );
                        });
                    } else if starred_page || lock_page {
                        let page_title = crate::i18n::t(if starred_page {
                            "profile.starred_messages"
                        } else {
                            "profile.chat_lock"
                        });
                        ui.label(
                            RichText::new(page_title)
                                .font(crate::theme::semibold(15.0))
                                .color(rgb(t.text_primary)),
                        );
                    } else {
                        ui.label(
                            RichText::new(info_title)
                                .font(crate::theme::semibold(15.0))
                                .color(rgb(t.text_primary)),
                        );
                        // The docked (overlay) placement's header
                        // carries the edit pencil at its far right,
                        // the native narrow-window anatomy. The
                        // pencil exists only where the panel has a
                        // real edit entry: a live group's
                        // description editor (the same action the
                        // description row's own pencil performs)
                        // or the own chat's profile editor. A plain
                        // contact has no edit surface in this
                        // client, so it gets no pencil rather than
                        // a dead one.
                        let can_edit = (kind == ProfileKind::Group && self.session.live.is_some())
                            || self.is_own_chat(&chat);
                        if self.panels.profile_dock_overlay && can_edit {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::widgets::icon_button(
                                        ui,
                                        t,
                                        Icon::Edit,
                                        28.0,
                                        &crate::i18n::t("common.edit"),
                                        None,
                                    )
                                    .clicked()
                                        && !exiting
                                    {
                                        edit_pencil = true;
                                    }
                                },
                            );
                        }
                    }
                },
            );
            ui.add_space(SP_2);
        }
        // Escape closes the dock, like the other surfaces,
        // unless the confirmation modal is up: there Escape
        // belongs to the modal (it cancels the action, and the
        // dock stays where it was).
        if !exiting
            && self.shell.ui_confirm.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            // With the gallery open, Escape steps back to the
            // profile first; only the profile's Escape closes
            // the dock.
            if self.panels.business.catalog_open_for.is_some() {
                self.panels.business.catalog_open_for = None;
            } else if self.shell.disappearing_open {
                self.shell.disappearing_open = false;
            } else if self.panels.gallery_section.is_some() {
                self.panels.gallery_section = None;
            } else if self.panels.profile_starred {
                self.panels.profile_starred = false;
            } else if self.panels.profile_chat_lock {
                self.panels.profile_chat_lock = false;
            } else if self.panels.profile_verify {
                self.panels.profile_verify = false;
            } else {
                close = true;
            }
        }
        // The body scrolls inside the dock: the ScrollArea takes
        // the height the panel leaves under the header, so the
        // wheel always engages and the group management and
        // member rows stay reachable (the old centered window
        // needed an explicit height clamp for the same reason).
        crate::widgets::show_scroll_area(
            ui,
            "profile_dock_scroll",
            egui::ScrollArea::vertical(),
            |ui| {
                // The catalog (parity P10) takes the dock body over
                // while it is open for this chat, like the gallery.
                if kind == ProfileKind::User {
                    if let Some(jid) = &user_id_line {
                        if self.panels.business.catalog_open_for.as_deref() == Some(jid.as_str()) {
                            let jid = jid.clone();
                            super::business::catalog_body(
                                ui,
                                t,
                                &mut self.panels.business,
                                &jid,
                                &mut dock_commands,
                            );
                            return;
                        }
                    }
                }
                if self.shell.disappearing_open {
                    // The disappearing-messages panel takes the
                    // dock body over, like the gallery; its back
                    // row returns to the profile.
                    super::disappearing::disappearing_panel_body(
                        ui,
                        t,
                        chat.ephemeral_secs,
                        &mut disappearing_actions,
                    );
                    return;
                }
                if self.panels.profile_starred {
                    // The starred page takes the dock body over
                    // from the Starred messages row: this chat's
                    // starred entries only, read from the same
                    // message source the info body's counts use
                    // (the open conversation's working copy),
                    // borrowed, not cloned per repaint.
                    let source = self.profile_count_source(&chat);
                    super::subpages::starred_dock_body(ui, t, source, &mut subpage_actions);
                    return;
                }
                if self.panels.profile_chat_lock {
                    // The chat lock page takes the dock body
                    // over from the Chat lock row: the
                    // explanation and the switch.
                    super::subpages::chat_lock_body(ui, t, chat.locked, &mut intents);
                    return;
                }
                if self.panels.profile_verify {
                    // The verify panel takes the dock body over
                    // from the Encryption row that opened it. No
                    // safety-number material exists in the
                    // backend today, so it renders its honest
                    // empty state (see verify_body).
                    let title = self.display_chat_title(&chat);
                    super::dock::verify_body(ui, t, &title, self.is_own_chat(&chat), None);
                    return;
                }
                if let Some(section) = self.panels.gallery_section {
                    // The gallery (section 25) takes the dock body
                    // over from the counts rows that opened it; the
                    // back row inside it returns to the profile.
                    let source = self.profile_count_source(&chat).to_vec();
                    super::gallery::profile_gallery_body(
                        ui,
                        t,
                        &mut self.media,
                        self.session.live.as_ref(),
                        demo_allowed,
                        &source,
                        section,
                        &mut gallery_actions,
                    );
                    return;
                }
                // The header paints the shared display title,
                // not the stored one, so the self chat reads
                // the same here as in the list.
                let header_title = self.display_chat_title(&chat);
                profile_header(
                    ui,
                    t,
                    &chat,
                    &header_title,
                    &subtitle,
                    header_photo,
                    self.is_own_chat(&chat),
                );
                // Mute as a body row for the channel and AI
                // variants only: the native contact panel has no
                // mute row (its settings rows carry the state),
                // and the native group panel carries it as its
                // Notification settings row, composed in the
                // group arm below. The click routes through the
                // same apply_chat_action path as the header menu.
                if matches!(kind, ProfileKind::Channel | ProfileKind::Ai) {
                    ui.add_space(SP_3);
                    let (mute_icon, mute_key) = if chat.muted {
                        (Icon::Bell, "conversation.unmute_notifications")
                    } else {
                        (Icon::BellOff, "conversation.mute_notifications")
                    };
                    if dock_row(
                        ui,
                        t,
                        Some((mute_icon, t.text_secondary)),
                        &crate::i18n::t(mute_key),
                        t.text_primary,
                        false,
                    )
                    .clicked()
                        && !exiting
                    {
                        toggle_mute = true;
                    }
                }
                match kind {
                    ProfileKind::Ai => {
                        profile_ai_body(ui, t, &ai_description, &ai_suggestions, &mut intents);
                    }
                    ProfileKind::User => {
                        // The business surfaces lead the panel,
                        // as native orders them: the category
                        // and open lines and the Add / Share
                        // circles under the name, then the
                        // business section in the upper half,
                        // before the Media row. A contact with
                        // no business profile gets none of it.
                        let biz_profile = user_id_line.as_deref().and_then(|jid| {
                            super::business::business_profile(&self.panels.business, jid)
                        });
                        if let Some(jid) = &user_id_line {
                            let jid = jid.clone();
                            let number = jid.split(['@', ':']).next().unwrap_or(&jid);
                            let share_text = format!("{header_title}\n+{number}");
                            if let Some(profile) = &biz_profile {
                                let actions = super::business::business_identity_lines(
                                    ui,
                                    t,
                                    profile,
                                    &share_text,
                                );
                                if actions.share {
                                    business_share = true;
                                }
                                if actions.add {
                                    add_contact = true;
                                }
                            }
                            super::business::business_section(
                                ui,
                                t,
                                &mut self.panels.business,
                                &jid,
                                &mut dock_commands,
                            );
                        }
                        profile_user_body(
                            ui,
                            t,
                            user_username.as_deref(),
                            user_about.as_deref(),
                            (media_count, link_count, doc_count),
                            chat.favorite,
                            chat.locked,
                            super::remove_contact::is_saved_contact(self, chat.id),
                            chat.ephemeral_secs,
                            chat.muted,
                            biz_profile.is_some(),
                            &common_groups,
                            &contact_rows,
                            &mut intents,
                        );
                    }
                    ProfileKind::Group | ProfileKind::Channel => {
                        // The native group info structure, top to
                        // bottom: description with its edit pencil,
                        // the single Media row with its thumbnail
                        // strip, the settings rows, the member
                        // list, the bottom action group, and only
                        // then this client's group management
                        // blocks (Community, Group settings,
                        // reported messages, join requests), so
                        // the native sequence leads and the member
                        // list lands in the first scrolled frame.
                        // Two native bottom elements are absent
                        // honestly: "View membership changes" (no
                        // membership-change data reaches the app)
                        // and the "Group created by ..." footer
                        // (no creator or creation date is carried
                        // by the group data the backend reports:
                        // GroupMembers carries only the member
                        // rows, their admin flags and labels).
                        if chat.kind == ChatKind::Group {
                            ui.add_space(SP_3);
                            let desc = if self.panels.group_desc_edit.is_empty() {
                                crate::i18n::t("profile.no_description")
                            } else {
                                self.panels.group_desc_edit.clone()
                            };
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 28.0),
                                egui::Layout::left_to_right(egui::Align::Min),
                                |ui| {
                                    ui.label(
                                        RichText::new(desc).size(13.0).color(rgb(t.text_primary)),
                                    );
                                    if self.session.live.is_some() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Min),
                                            |ui| {
                                                if crate::widgets::icon_button(
                                                    ui,
                                                    t,
                                                    Icon::Edit,
                                                    28.0,
                                                    &crate::i18n::t("profile.description"),
                                                    None,
                                                )
                                                .clicked()
                                                {
                                                    self.panels.group_desc_edit_open =
                                                        !self.panels.group_desc_edit_open;
                                                }
                                            },
                                        );
                                    }
                                },
                            );
                            if self.panels.group_desc_edit_open && self.session.live.is_some() {
                                ui.add_space(SP_1);
                                let w = ui.available_width();
                                text_field(ui, t, &mut self.panels.group_desc_edit, "", w);
                                if button(
                                    ui,
                                    t,
                                    &crate::i18n::t("profile.save_group_info"),
                                    Btn::Secondary,
                                )
                                .clicked()
                                {
                                    self.save_group_description(chat.id);
                                    self.panels.group_desc_edit_open = false;
                                }
                            }
                            ui.add_space(SP_2);
                            dock_separator(ui, t);
                            let total = media_count + link_count + doc_count;
                            if dock_info_row(
                                ui,
                                t,
                                Some((Icon::Image, t.text_secondary)),
                                &crate::i18n::t("profile.media"),
                                None,
                                Some(&total.to_string()),
                                t.text_primary,
                            )
                            .clicked()
                            {
                                intents.gallery = Some(crate::state::GallerySection::Media);
                            }
                            super::dock::media_thumb_strip(ui, t, &strip_tiles, &mut intents);
                            dock_separator(ui, t);
                            if dock_info_row(
                                ui,
                                t,
                                Some((Icon::Star, t.text_secondary)),
                                &crate::i18n::t("profile.starred_messages"),
                                None,
                                None,
                                t.text_primary,
                            )
                            .clicked()
                            {
                                intents.open_starred = true;
                            }
                            // The notifications row is a mute
                            // toggle, presented the way the
                            // native business contact panel
                            // presents it (bell + switch): this
                            // client has no per-chat
                            // notification settings surface for
                            // it to open, so it wears no
                            // "settings" label.
                            let bell_icon = if chat.muted { Icon::BellOff } else { Icon::Bell };
                            if super::dock::dock_toggle_row(
                                ui,
                                t,
                                Some((bell_icon, t.text_secondary)),
                                &crate::i18n::t("profile.mute_notifications"),
                                chat.muted,
                            ) && !exiting
                            {
                                toggle_mute = true;
                            }
                            if dock_info_row(
                                ui,
                                t,
                                Some((Icon::Schedule, t.text_secondary)),
                                &crate::i18n::t("profile.disappearing"),
                                Some(&ephemeral_value(chat.ephemeral_secs)),
                                None,
                                t.text_primary,
                            )
                            .clicked()
                            {
                                intents.open_disappearing = true;
                            }
                            if dock_info_row(
                                ui,
                                t,
                                Some((Icon::Shield, t.text_secondary)),
                                &crate::i18n::t("profile.chat_lock"),
                                Some(&on_off(chat.locked)),
                                None,
                                t.text_primary,
                            )
                            .clicked()
                            {
                                intents.open_chat_lock = true;
                            }
                            if dock_info_row(
                                ui,
                                t,
                                Some((Icon::Lock, t.text_secondary)),
                                &crate::i18n::t("profile.encryption"),
                                Some(&crate::i18n::t("profile.encryption_more")),
                                None,
                                t.text_primary,
                            )
                            .clicked()
                            {
                                intents.open_verify = true;
                            }
                            dock_separator(ui, t);
                        }

                        if chat.kind == ChatKind::Group
                            && super::members_panel::members_section(
                                self,
                                ui,
                                t,
                                &chat,
                                &live_members,
                                &members,
                                extra_members,
                                &ctx,
                            )
                        {
                            close = true;
                        }

                        // Channels keep the counts section (their
                        // info surface is out of this program's
                        // scope); groups close with the native
                        // bottom action group instead.
                        if chat.kind == ChatKind::Group {
                            dock_separator(ui, t);
                            info_bottom_rows(
                                ui,
                                t,
                                chat.favorite,
                                InfoDanger::ExitGroup,
                                None,
                                &mut intents,
                            );
                        } else {
                            profile_counts_section(
                                ui,
                                t,
                                media_count,
                                link_count,
                                doc_count,
                                &mut intents,
                            );
                        }
                        // Community + sibling groups.
                        if let Some(name) = &chat.community {
                            let name = name.clone();
                            dock_card_section(
                                ui,
                                t,
                                &crate::i18n::t("profile.community"),
                                None,
                                |ui| {
                                    dock_prose(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("Community · {name}"))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                    });
                                    ui.add_space(SP_1);
                                    for (i, (id, title)) in siblings.iter().enumerate() {
                                        if i > 0 {
                                            dock_separator(ui, t);
                                        }
                                        if dock_row(
                                            ui,
                                            t,
                                            Some((Icon::Group, t.text_secondary)),
                                            title,
                                            t.text_primary,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            open_sibling = Some(*id);
                                        }
                                    }
                                },
                            );
                        }

                        // Live group management (live chats only).
                        // Form fields take the dock's full content
                        // width, whatever it currently is: the fixed
                        // widths this section used before were sized
                        // for the old popup's stage and overflowed
                        // the dock at narrow window sizes.
                        if chat.kind == ChatKind::Group {
                            if self.session.live.is_some() {
                                // Read before the settings section opens:
                                // the requests section below it keys off
                                // the same value.
                                let approval_on = self
                                    .panels
                                    .groups
                                    .approval
                                    .get(&chat.id)
                                    .copied()
                                    .unwrap_or(false);
                                dock_card_section(
                                    ui,
                                    t,
                                    &crate::i18n::t("profile.group_settings"),
                                    None,
                                    |ui| {
                                        // The group's picture, changed from
                                        // the group's own surface (design
                                        // standard section 23): the same
                                        // avatar the header paints. Change
                                        // picks a file (prepared exactly like
                                        // the account's own photo); Remove
                                        // confirms first, like every
                                        // destructive action.
                                        ui.label(
                                            RichText::new(crate::i18n::t("profile.group_photo"))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                        ui.horizontal(|ui| {
                                            if button(
                                                ui,
                                                t,
                                                &crate::i18n::t("profile.change_photo"),
                                                Btn::Secondary,
                                            )
                                            .clicked()
                                            {
                                                group_photo_pick = true;
                                            }
                                            if header_photo.is_some()
                                                && button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.remove_photo"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                            {
                                                self.shell.ui_confirm =
                                                    Some(UiConfirm::RemoveGroupPhoto {
                                                        chat_id: chat.id,
                                                        name: chat.title.clone(),
                                                    });
                                            }
                                        });
                                        ui.add_space(SP_2);
                                        ui.label(
                                            RichText::new(crate::i18n::t("profile.name_label"))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                        text_field(
                                            ui,
                                            t,
                                            &mut self.panels.group_subject_edit,
                                            "",
                                            ui.available_width(),
                                        );
                                        ui.label(
                                            RichText::new(crate::i18n::t(
                                                "profile.description_label",
                                            ))
                                            .size(12.0)
                                            .color(rgb(t.text_secondary)),
                                        );
                                        text_field(
                                            ui,
                                            t,
                                            &mut self.panels.group_desc_edit,
                                            "",
                                            ui.available_width(),
                                        );
                                        ui.label(
                                RichText::new(
                                    "Leave the description empty to keep the current one.",
                                )
                                .size(10.0)
                                .color(rgb(t.text_faint)),
                            );
                                        ui.add_space(SP_2);
                                        ui.horizontal(|ui| {
                                            if button(
                                                ui,
                                                t,
                                                &crate::i18n::t("profile.save_group_info"),
                                                Btn::Secondary,
                                            )
                                            .clicked()
                                            {
                                                self.save_group_info(chat.id);
                                            }
                                        });
                                        ui.add_space(SP_3);
                                        ui.label(
                                            RichText::new(crate::i18n::t(
                                                "profile.add_participant",
                                            ))
                                            .size(12.0)
                                            .color(rgb(t.text_secondary)),
                                        );
                                        // The button keeps its natural size on
                                        // the right; the field flexes into the
                                        // width that remains.
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 40.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if button(ui, t, "Add", Btn::Secondary).clicked() {
                                                    self.group_participant_op(
                                                        chat.id,
                                                        None,
                                                        backend::ParticipantOp::Add,
                                                    );
                                                }
                                                let w = ui.available_width();
                                                text_field(
                                                    ui,
                                                    t,
                                                    &mut self.panels.add_participant_input,
                                                    "Phone number or address",
                                                    w,
                                                );
                                            },
                                        );
                                        ui.add_space(SP_3);
                                        // Share recent messages with new
                                        // members (row 64): the switch arms
                                        // the add above; the records ride
                                        // the add command itself.
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 28.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let mut on = self.panels.groups.share_history;
                                                crate::widgets::switch(ui, &mut on, t);
                                                if on != self.panels.groups.share_history {
                                                    self.panels.groups.share_history = on;
                                                }
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.share_history",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_primary)),
                                                );
                                            },
                                        );
                                        ui.label(
                                            RichText::new(crate::i18n::t(
                                                "profile.share_history_caption",
                                            ))
                                            .size(10.0)
                                            .color(rgb(t.text_faint)),
                                        );
                                        if self.panels.groups.history_retry_chat == Some(chat.id) {
                                            ui.add_space(SP_2);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.history_failed",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_secondary)),
                                                );
                                                if button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.history_retry"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::RetryGroupHistoryShare {
                                                    chat_jid: jid,
                                                },
                                            );
                                                    }
                                                }
                                            });
                                        }
                                        ui.add_space(SP_3);
                                        // Invite link: fetched on demand;
                                        // copy and reset act on the link the
                                        // backend last reported for this chat.
                                        ui.label(
                                            RichText::new(crate::i18n::t("profile.invite_link"))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                        let invite = self
                                            .panels
                                            .groups
                                            .invite_link
                                            .as_ref()
                                            .filter(|(id, _)| *id == chat.id)
                                            .map(|(_, link)| link.clone());
                                        if let Some(link) = invite {
                                            ui.label(
                                                RichText::new(link.clone())
                                                    .size(10.0)
                                                    .color(rgb(t.text_faint)),
                                            );
                                            ui.horizontal(|ui| {
                                                if button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.copy_link"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                                {
                                                    ui.ctx().copy_text(link.clone());
                                                    self.shell.notice = Some(Notice::info(
                                                        crate::i18n::t("profile.link_copied"),
                                                    ));
                                                }
                                                if button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.reset_link"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::FetchGroupInviteLink {
                                                    chat_jid: jid,
                                                    reset: true,
                                                },
                                            );
                                                    }
                                                }
                                            });
                                        } else if button(
                                            ui,
                                            t,
                                            &crate::i18n::t("profile.show_link"),
                                            Btn::Secondary,
                                        )
                                        .clicked()
                                        {
                                            if let Some(jid) = self.live_jid(chat.id) {
                                                self.send_backend(
                                                    backend::BackendCommand::FetchGroupInviteLink {
                                                        chat_jid: jid,
                                                        reset: false,
                                                    },
                                                );
                                            }
                                        }
                                        ui.add_space(SP_3);
                                        // Membership approval switch (the
                                        // requests themselves get their own
                                        // section below, when approval is on).
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 28.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let mut on = approval_on;
                                                crate::widgets::switch(ui, &mut on, t);
                                                if on != approval_on {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::SetMembershipApproval {
                                                    chat_jid: jid,
                                                    enabled: on,
                                                },
                                            );
                                                    }
                                                }
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.approve_members",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_primary)),
                                                );
                                            },
                                        );
                                        draw_group_mode_rows(self, chat.id, t, ui);
                                        draw_group_permission_rows(self, chat.id, t, ui);
                                        // Your member label in this group
                                        // (row 65): the label other members
                                        // see on your roster row. The draft
                                        // seeds from the label the backend
                                        // last reported for this group;
                                        // saving an empty field clears it.
                                        if self.panels.groups.member_label_draft_chat
                                            != Some(chat.id)
                                        {
                                            self.panels.groups.member_label_draft = self
                                                .panels
                                                .groups
                                                .own_member_labels
                                                .get(&chat.id)
                                                .cloned()
                                                .unwrap_or_default();
                                            self.panels.groups.member_label_draft_chat =
                                                Some(chat.id);
                                        }
                                        ui.label(
                                            RichText::new(crate::i18n::t("profile.member_label"))
                                                .size(12.0)
                                                .color(rgb(t.text_secondary)),
                                        );
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 40.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let pending =
                                                    self.panels.groups.member_label_pending
                                                        == Some(chat.id);
                                                let unchanged =
                                                    self.panels.groups.member_label_draft.trim()
                                                        == self
                                                            .panels
                                                            .groups
                                                            .own_member_labels
                                                            .get(&chat.id)
                                                            .map_or("", String::as_str);
                                                ui.add_enabled_ui(!pending && !unchanged, |ui| {
                                                    if button(
                                                        ui,
                                                        t,
                                                        &crate::i18n::t(
                                                            "profile.member_label_save",
                                                        ),
                                                        Btn::Secondary,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.set_own_member_label(chat.id);
                                                    }
                                                });
                                                let w = ui.available_width();
                                                text_field(
                                                    ui,
                                                    t,
                                                    &mut self.panels.groups.member_label_draft,
                                                    &crate::i18n::t("profile.member_label_hint"),
                                                    w,
                                                );
                                            },
                                        );
                                    },
                                );
                                // Reported messages (row 65): an
                                // admin-only section. The fetch runs
                                // once per panel session; the rows
                                // are what the backend answered, with
                                // the archived body when this device
                                // holds the message.
                                if self
                                    .panels
                                    .groups
                                    .own_admin
                                    .get(&chat.id)
                                    .copied()
                                    .unwrap_or(false)
                                {
                                    if !self.panels.groups.reported_requested.contains(&chat.id) {
                                        self.panels.groups.reported_requested.insert(chat.id);
                                        if let Some(jid) = self.live_jid(chat.id) {
                                            // The fetch-once mark stands
                                            // only when the command
                                            // actually left:
                                            // a dead channel removes it
                                            // and records the failure, so
                                            // the section's Retry
                                            // affordance renders.
                                            if !self.send_backend_outcome(
                                                backend::BackendCommand::FetchReportedMessages {
                                                    chat_jid: jid,
                                                },
                                            ) {
                                                self.panels
                                                    .groups
                                                    .reported_requested
                                                    .remove(&chat.id);
                                                self.panels.groups.reported_error = Some((
                                                    chat.id,
                                                    crate::i18n::t("notice.dispatch_failed"),
                                                ));
                                            }
                                        }
                                    }
                                    let reported_rows = self
                                        .panels
                                        .groups
                                        .reported
                                        .as_ref()
                                        .filter(|(id, _)| *id == chat.id)
                                        .map(|(_, rows)| rows.clone());
                                    let reported_error = self
                                        .panels
                                        .groups
                                        .reported_error
                                        .as_ref()
                                        .filter(|(id, _)| *id == chat.id)
                                        .map(|(_, message)| message.clone());
                                    dock_card_section(
                                        ui,
                                        t,
                                        &crate::i18n::t("profile.reported_messages"),
                                        None,
                                        |ui| {
                                            if let Some(message) = &reported_error {
                                                ui.label(
                                                    RichText::new(message.clone())
                                                        .size(12.0)
                                                        .color(rgb(t.text_secondary)),
                                                );
                                                if button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.reported_retry"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                                {
                                                    self.panels.groups.reported_error = None;
                                                    self.panels
                                                        .groups
                                                        .reported_requested
                                                        .remove(&chat.id);
                                                }
                                            } else if let Some(rows) = &reported_rows {
                                                if rows.is_empty() {
                                                    ui.label(
                                                        RichText::new(crate::i18n::t(
                                                            "profile.reported_empty",
                                                        ))
                                                        .size(12.0)
                                                        .color(rgb(t.text_faint)),
                                                    );
                                                }
                                                for row in rows {
                                                    match &row.snippet {
                                                        Some((sender, body)) => {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{sender}: {body}"
                                                                ))
                                                                .size(12.0)
                                                                .color(rgb(t.text_primary)),
                                                            );
                                                        }
                                                        None => {
                                                            ui.label(
                                                        RichText::new(crate::i18n::t(
                                                            "profile.reported_not_on_device",
                                                        ))
                                                        .size(12.0)
                                                        .color(rgb(t.text_secondary)),
                                                    );
                                                        }
                                                    }
                                                    if !row.reporters.is_empty() {
                                                        ui.label(
                                                            RichText::new(crate::i18n::tf(
                                                                "profile.reported_by",
                                                                "names",
                                                                &row.reporters.join(", "),
                                                            ))
                                                            .size(10.0)
                                                            .color(rgb(t.text_faint)),
                                                        );
                                                    }
                                                    ui.add_space(SP_1);
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.reported_loading",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_faint)),
                                                );
                                            }
                                        },
                                    );
                                }
                                if approval_on {
                                    dock_card_section(
                                        ui,
                                        t,
                                        &crate::i18n::t("profile.member_requests"),
                                        None,
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.add_space(DOCK_LABEL_X);
                                                if button(
                                                    ui,
                                                    t,
                                                    &crate::i18n::t("profile.review_requests"),
                                                    Btn::Secondary,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::FetchJoinRequests {
                                                    chat_jid: jid,
                                                },
                                            );
                                                    }
                                                }
                                            });
                                            let requests = self
                                                .panels
                                                .groups
                                                .join_requests
                                                .as_ref()
                                                .filter(|(id, _)| *id == chat.id)
                                                .map(|(_, rows)| rows.clone());
                                            if let Some(rows) = requests {
                                                if rows.is_empty() {
                                                    ui.label(
                                                        RichText::new(crate::i18n::t(
                                                            "profile.no_requests",
                                                        ))
                                                        .size(10.0)
                                                        .color(rgb(t.text_faint)),
                                                    );
                                                }
                                                for (jid, name) in rows {
                                                    ui.horizontal(|ui| {
                                            // The name is a truncating
                                            // galley bounded by both
                                            // buttons' reserve: an
                                            // unbounded
                                            // label pushes Reject off
                                            // the dock row.
                                            let approve_label =
                                                crate::i18n::t("profile.approve");
                                            let reject_label =
                                                crate::i18n::t("profile.reject");
                                            let spacing = ui.spacing().item_spacing.x;
                                            let name_max = (ui.available_width()
                                                - crate::widgets::button_width(
                                                    ui,
                                                    &approve_label,
                                                )
                                                - spacing
                                                - crate::widgets::button_width(
                                                    ui,
                                                    &reject_label,
                                                )
                                                - spacing)
                                                .max(0.0);
                                            let mut job =
                                                egui::text::LayoutJob::single_section(
                                                    name.clone(),
                                                    egui::TextFormat {
                                                        font_id:
                                                            egui::FontId::proportional(12.0),
                                                        color: rgb(t.text_primary),
                                                        ..Default::default()
                                                    },
                                                );
                                            job.wrap =
                                                egui::text::TextWrapping::from_wrap_mode_and_width(
                                                    egui::TextWrapMode::Truncate,
                                                    name_max,
                                                );
                                            let galley = ui.painter().layout_job(job);
                                            let (rect, _) = ui.allocate_exact_size(
                                                galley.size(),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter()
                                                .galley(rect.min, galley, rgb(t.text_primary));
                                            if button(ui, t, &approve_label, Btn::Primary)
                                                .clicked()
                                            {
                                                if let Some(gjid) = self.live_jid(chat.id) {
                                                    self.send_backend(backend::BackendCommand::ReviewJoinRequest {
                                                        chat_jid: gjid,
                                                        participant: jid.clone(),
                                                        approve: true,
                                                    });
                                                }
                                            }
                                            if button(ui, t, &reject_label, Btn::Secondary)
                                                .clicked()
                                            {
                                                if let Some(gjid) = self.live_jid(chat.id) {
                                                    self.send_backend(backend::BackendCommand::ReviewJoinRequest {
                                                        chat_jid: gjid,
                                                        participant: jid.clone(),
                                                        approve: false,
                                                    });
                                                }
                                            }
                                        });
                                                }
                                            }
                                        },
                                    );
                                }
                                // Leaving the group lives in the
                                // bottom action group below (the
                                // native Exit group row), confirmed
                                // by the house modal there.
                            } else {
                                ui.add_space(SP_3);
                                ui.label(
                                    RichText::new(crate::i18n::t(
                                        "profile.group_management_live_only",
                                    ))
                                    .size(12.0)
                                    .color(rgb(t.text_faint)),
                                );
                            }
                        }
                    }
                }
            },
        );

        if exiting {
            // The exit run only replays the panel; every intent
            // gathered during it is discarded.
            return;
        }
        if disappearing_actions.back {
            self.shell.disappearing_open = false;
        }
        if let Some(secs) = disappearing_actions.pick {
            self.set_disappearing_timer(chat.id, secs);
        }
        if disappearing_actions.open_settings {
            // The footer's link lands on the default-timer row
            // of Settings > Privacy & Security, the real
            // account default this panel's footer names.
            self.shell.disappearing_open = false;
            self.panels.profile_open = false;
            self.shell.screen = crate::state::Screen::Settings;
            self.open_setting("Privacy & Security", "privacy.default_timer", ctx.input(|i| i.time));
        }
        self.apply_gallery_actions(gallery_actions);
        if intents.toggle_block {
            self.toggle_block_contact(chat.id);
        }
        if intents.report {
            self.report_chat(chat.id);
        }
        if intents.open_verify {
            self.panels.profile_verify = true;
        }
        if intents.open_starred {
            self.panels.profile_starred = true;
        }
        if intents.open_chat_lock {
            self.panels.profile_chat_lock = true;
        }
        if let Some(msg_id) = subpage_actions.open_message {
            // A starred entry click locates the message in the
            // conversation and closes the dock onto it, the way
            // the global starred panel treats the open chat.
            self.conversation.scroll_to_message = Some(msg_id);
            self.conversation.highlight_message = Some(msg_id);
            self.conversation.highlight_started = None;
            self.panels.profile_starred = false;
            close = true;
        }
        if intents.toggle_favorite {
            self.apply_favorite(chat.id, !chat.favorite);
        }
        if intents.open_labels {
            // The Add to list row opens the same label
            // checklist the chat row menu's Labels entry opens.
            self.panels.business.label_picker =
                Some(crate::state::LabelPickerTarget::Chat(chat.id));
        }
        if let Some(id) = intents.open_chat {
            open_sibling = Some(id);
        }
        if intents.toggle_lock {
            self.request_lock_chat(chat.id, !chat.locked);
        }
        if intents.toggle_mute {
            toggle_mute = true;
        }
        if business_share {
            self.shell.notice = Some(Notice::info(crate::i18n::t("business.profile_copied")));
        }
        if add_contact {
            // The Add circle opens the app's add-contact
            // path, the new-contact form, prefilled with this
            // contact's name and number; its save sends the
            // SaveContact command. The dock closes onto it.
            // The prefill number is the contact's phone form
            // (never an @lid's digits), and the form takes
            // over the shared new-chat state clean: a lookup
            // or save still in flight from the form's previous
            // use is keyed on the markers below, and its late
            // outcome would otherwise act on this form (a
            // landed save starts a lookup for this number, a
            // landed lookup opens the old contact's chat).
            let number = user_id_line
                .as_deref()
                .map(|jid| self.contact_phone_form(jid))
                .unwrap_or_default();
            self.panels.new_chat.first_name = chat.title.clone();
            self.panels.new_chat.surname = String::new();
            self.panels.new_chat.phone = number;
            self.panels.new_chat.save_error = None;
            self.panels.new_chat.error = None;
            self.panels.new_chat.not_found = None;
            self.panels.new_chat.checking = None;
            self.panels.new_chat.saving = None;
            self.panels.new_chat.username_checking = None;
            self.panels.new_chat.open = true;
            self.panels.new_chat.step = crate::state::NewChatStep::ContactForm;
            close = true;
        }
        if intents.clear_chat {
            // Same reset the chat-list and conversation entry
            // points perform: the confirm's Keep-starred toggle
            // starts from its default, not from whatever state
            // a previous clear left in the shared flag.
            self.shell.clear_keep_starred = true;
            self.shell.ui_confirm =
                Some(UiConfirm::ClearChat { chat_id: chat.id, name: chat.title.clone() });
        }
        if intents.delete_chat {
            self.shell.ui_confirm =
                Some(UiConfirm::DeleteChat { chat_id: chat.id, name: chat.title.clone() });
        }
        if intents.exit_group {
            self.shell.ui_confirm =
                Some(UiConfirm::LeaveGroup { chat_id: chat.id, name: chat.title.clone() });
        }
        if intents.remove_contact {
            self.shell.ui_confirm = Some(UiConfirm::RemoveContact {
                chat_id: chat.id,
                name: self.display_chat_title(&chat),
            });
        }
        if let Some(secs) = intents.ephemeral_pick {
            self.set_disappearing_timer(chat.id, secs);
        }
        if intents.open_disappearing {
            self.shell.disappearing_open = true;
        }
        if intents.export {
            export = true;
        }
        if let Some(section) = intents.gallery {
            self.panels.gallery_section = Some(section);
        }
        if toggle_mute {
            // Same routing as the header menu: apply_chat_action
            // flips locally at once and sends the backend command
            // in live mode.
            self.apply_chat_action(chat.id, chat.archived, chat.pinned, !chat.muted);
        }
        if export {
            self.export_current_chat();
            close = true;
        }
        if let Some(id) = open_sibling {
            self.select_chat_now(id);
            close = true;
        }
        if group_photo_pick {
            // The pick itself: a blocking OS dialog, then the
            // own-profile preparation (square 640 JPEG), then
            // the command. A file that cannot be read or is not
            // an image is an honest error before anything is
            // sent, in the preparation's own words.
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
                .pick_file()
            {
                match std::fs::read(&path) {
                    Ok(bytes) => match super::my_profile::prepare_profile_jpeg(&bytes) {
                        Ok(jpeg) => self.set_group_picture(chat.id, Some(jpeg)),
                        Err(e) => self.shell.notice = Some(Notice::error(e)),
                    },
                    Err(e) => {
                        self.shell.notice =
                            Some(Notice::error(format!("Could not read that file: {e}")));
                    }
                }
            }
        }
        if intents.focus_search {
            // The dock's Search action promises search inside
            // this conversation (its placement beside the call
            // action says so): open the in-chat search panel for
            // the chat the dock describes (the panel takes the
            // dock slot over), and close the dock back onto the
            // conversation. (Before this fix the action focused
            // the chat-list search instead, which searches other
            // chats entirely.)
            self.open_chat_search();
            self.conversation.chat_search.chat_id = self.chatlist.selected_chat;
            close = true;
        }
        if let Some(text) = intents.suggestion {
            self.conversation.composer.draft = text;
            close = true;
        }
        if intents.start_call {
            self.start_call_from_header();
        }
        self.dispatch_dock_commands(dock_commands);
        if edit_pencil {
            // The header pencil performs the panel's own edit
            // action: for a group it toggles the description
            // editor, exactly like the pencil beside the
            // description; for the own chat it opens the own
            // profile editor.
            if kind == ProfileKind::Group {
                self.panels.group_desc_edit_open = !self.panels.group_desc_edit_open;
            } else {
                self.open_my_profile();
            }
        }
        if close || intents.close {
            self.panels.profile_open = false;
            self.panels.business.catalog_open_for = None;
            self.panels.gallery_section = None;
            self.shell.disappearing_open = false;
            self.panels.profile_starred = false;
            self.panels.profile_chat_lock = false;
            self.panels.profile_form_for = None;
            self.panels.groups.members_requested.remove(&chat.id);
            if let Some(jid) = self.live_jid(chat.id) {
                self.panels.business.profiles_failed.remove(&jid);
            }
        }
    }

    /// Sends the commands a dock draw queued. A catalog
    /// fetch whose dispatch fails releases its loading flag
    /// here: the flag arms during draw, and only
    /// the fetch's answer events clear it, which a dead
    /// channel can never produce. The failure lands as the
    /// catalog's failure text, so the load-more row (or a
    /// reopen) is the retry. The collections leg follows
    /// the same rule: clearing the collections
    /// loading flag is what puts the leg back
    /// in the reopen fetch plan, since fetch_plan asks for
    /// collections that never landed and are not in flight.
    /// A product image fetch that never left settles its
    /// image to Failed,
    /// releasing the Loading state the catalog
    /// paint armed for it. A contact About fetch that never
    /// left releases its fetch-once mark, so a
    /// later dock opening asks again.
    pub(crate) fn dispatch_dock_commands(&mut self, commands: Vec<backend::BackendCommand>) {
        for cmd in commands {
            if let backend::BackendCommand::FetchCatalog { chat_jid, .. } = &cmd {
                let chat_jid = chat_jid.clone();
                if !self.send_backend_outcome(cmd) {
                    if let Some(state) = self.panels.business.catalogs.get_mut(&chat_jid) {
                        state.loading = false;
                        state.failed = Some(crate::i18n::t("notice.dispatch_failed"));
                    }
                }
                continue;
            }
            if let backend::BackendCommand::FetchCollections { chat_jid } = &cmd {
                let chat_jid = chat_jid.clone();
                if !self.send_backend_outcome(cmd) {
                    if let Some(state) = self.panels.business.catalogs.get_mut(&chat_jid) {
                        state.collections_loading = false;
                    }
                } else {
                    // The fetch is in flight from here: the
                    // entry is created if the answer
                    // arms would be its first sight of the chat,
                    // like the failure entries.
                    let state =
                        self.panels.business.catalogs.entry(chat_jid).or_insert_with(|| {
                            crate::state::CatalogState {
                                products: Vec::new(),
                                after: None,
                                loading: false,
                                failed: None,
                                collections: None,
                                collections_loading: false,
                                landed: false,
                            }
                        });
                    state.collections_loading = true;
                }
                continue;
            }
            if let backend::BackendCommand::FetchProductImage { url } = &cmd {
                let url = url.clone();
                if !self.send_backend_outcome(cmd) {
                    self.panels
                        .business
                        .product_images
                        .insert(url, crate::state::ProductImageState::Failed);
                }
                continue;
            }
            let cmd = match super::identity::dispatch_contact_fetch(self, cmd) {
                Some(cmd) => cmd,
                None => continue,
            };
            self.send_backend(cmd);
        }
    }

    /// Sets one chat's disappearing-messages timer from the
    /// info dock. State, archive and the system notice update
    /// immediately in both modes through
    /// [`App::apply_disappearing_changed`]; live mode also sends
    /// the protocol command, whose DisappearingChanged echo then
    /// finds the value already in place and stays silent.
    pub(crate) fn set_disappearing_timer(&mut self, chat_id: u64, duration_secs: u32) {
        let previous = self.ephemeral_secs_of(chat_id);
        if previous == duration_secs {
            return;
        }
        // Dispatch first: the apply below writes
        // state and archive at once, while the failure event
        // that would roll it back can only answer a command
        // that left.
        if let Some(jid) = self.live_jid(chat_id) {
            if !self.send_backend_outcome(backend::BackendCommand::SetDisappearingTimer {
                chat_jid: jid,
                duration_secs,
            }) {
                return;
            }
        }
        if self.session.live.is_some() {
            self.conversation.pending_timers.entry(chat_id).or_insert(previous);
        }
        self.apply_disappearing_changed(chat_id, duration_secs);
    }

    /// Saves the edited group subject/description through the
    /// backend (live groups only). Nothing is claimed at click
    /// time: the title keeps its previous value and no notice
    /// speaks until the backend answers, GroupInfoSaved
    /// applying the new title with the saved notice and
    /// GroupInfoFailed speaking the failure. A title asserted
    /// before its outcome existed was a fake success.
    /// Saves from the description pencil editor, which opens
    /// only the description field: the command carries no
    /// subject, so a stale subject buffer can never revert a
    /// rename made elsewhere while the editor stood open.
    pub(crate) fn save_group_description(&mut self, chat_id: u64) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let description = self.panels.group_desc_edit.trim().to_owned();
        let description = if description.is_empty() { None } else { Some(description) };
        if !self.send_backend_outcome(backend::BackendCommand::SetGroupInfo {
            chat_jid: jid,
            subject: None,
            description,
        }) {
            return;
        }
        // The pending queue settles saves in order; this save
        // carries no subject, so its slot applies none.
        let previous_title = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let entry = self
            .conversation
            .pending_group_info
            .entry(chat_id)
            .or_insert_with(|| (previous_title, std::collections::VecDeque::new()));
        entry.1.push_back(None);
    }

    pub(crate) fn save_group_info(&mut self, chat_id: u64) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let subject = self.panels.group_subject_edit.trim().to_owned();
        let description = self.panels.group_desc_edit.trim().to_owned();
        let previous_title = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let new_subject = if subject.is_empty() { None } else { Some(subject) };
        // An empty field keeps the current description; the
        // form never clears it implicitly (data-loss guard).
        let description = if description.is_empty() { None } else { Some(description) };
        // Dispatch first: the pending snapshot
        // below is the rollback the failure event restores
        // from, and that event can only answer a command
        // that left. A snapshot filed for a save that never
        // left would poison the next save's rollback.
        if !self.send_backend_outcome(backend::BackendCommand::SetGroupInfo {
            chat_jid: jid,
            subject: new_subject.clone(),
            description,
        }) {
            return;
        }
        // A save filed while an earlier one is unsettled
        // queues behind it: the first save's
        // previous title stays the entry's rollback anchor,
        // and each save's subject waits its turn, so each
        // outcome settles the oldest queued save and applies
        // or spends only that save's subject.
        let entry = self
            .conversation
            .pending_group_info
            .entry(chat_id)
            .or_insert_with(|| (previous_title, std::collections::VecDeque::new()));
        entry.1.push_back(new_subject);
    }

    /// Sets or removes a group's profile picture through the
    /// backend (design standard section 23). `image` is the
    /// prepared square JPEG (the own-profile preparation), or
    /// None to remove. The write can outlast a breath, so a
    /// Busy notice starts it; the outcome events replace it:
    /// GroupPictureChanged refreshes the picture through the
    /// avatar pipeline, GroupPictureFailed surfaces the
    /// refusal or the transport failure in the backend's words.
    pub(crate) fn set_group_picture(&mut self, chat_id: u64, image: Option<Vec<u8>>) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let removing = image.is_none();
        // The Busy notice arms only when the command
        // actually left: the outcome events are
        // the only thing that can replace it, and a failed
        // dispatch produces none, so arming it
        // unconditionally overwrote the dispatch error with
        // a Busy nothing could clear.
        if !self
            .send_backend_outcome(backend::BackendCommand::SetGroupPicture { chat_jid: jid, image })
        {
            return;
        }
        self.shell.notice = Some(Notice::busy(crate::i18n::t(if removing {
            "profile.group_picture_removing"
        } else {
            "profile.group_picture_updating"
        })));
    }

    /// One participant operation from the profile panel. `address`
    /// None means: take the address from the add-participant input.
    pub(crate) fn group_participant_op(
        &mut self,
        chat_id: u64,
        address: Option<String>,
        op: backend::ParticipantOp,
    ) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let target = address.unwrap_or_else(|| self.panels.add_participant_input.trim().to_owned());
        if target.is_empty() {
            self.shell.notice =
                Some(Notice::info("Type a phone number or address first.".to_owned()));
            return;
        }
        let is_add = matches!(op, backend::ParticipantOp::Add);
        if is_add && self.panels.groups.share_history {
            // Add with history (row 64): the records come from
            // this device's archive, and the outcome arrives
            // as a GroupHistoryReported event (the refreshed
            // member list still lands through the fetch below).
            let history = self.history_records(&jid);
            if self.send_backend_outcome(backend::BackendCommand::AddGroupParticipantsWithHistory {
                chat_jid: jid.clone(),
                participants: vec![target.clone()],
                history,
            }) {
                // The refresh is outcome-gated too: the
                // awaiting flag, the cached list's removal and
                // the Busy notice settle only in the
                // GroupMembers arm, so all three arm only when
                // the refresh actually left. On a failed
                // dispatch the error send_backend_outcome set
                // stands and the cached list stays.
                if self.send_backend_outcome(backend::BackendCommand::FetchGroupMembers {
                    chat_jid: jid,
                }) {
                    self.panels.groups.participant_add_awaiting = Some((chat_id, target));
                    self.panels.groups.live_members.remove(&chat_id);
                    self.shell.notice =
                        Some(Notice::busy(crate::i18n::t("notice.updating_members")));
                }
            }
            return;
        }
        let dispatched = self.send_backend_outcome(backend::BackendCommand::GroupParticipants {
            chat_jid: jid.clone(),
            participants: vec![target.clone()],
            op,
        });
        if !dispatched {
            return;
        }
        // Refresh the member list so the panel shows the
        // result. The refresh is outcome-gated, like the
        // history leg above: the awaiting flag, the cached
        // list's removal and the Busy notice settle only in
        // the GroupMembers arm, so all three arm only when
        // the refresh actually left. On a failed dispatch
        // the error send_backend_outcome set stands and the
        // cached list stays, for every op sharing this tail.
        if !self.send_backend_outcome(backend::BackendCommand::FetchGroupMembers { chat_jid: jid })
        {
            return;
        }
        if is_add {
            // The input clears when the refreshed member list
            // lands, not now: at send time the outcome
            // is unknown, and clearing here would eat the typed
            // address of a failed add.
            self.panels.groups.participant_add_awaiting = Some((chat_id, target));
        }
        self.panels.groups.live_members.remove(&chat_id);
        self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.updating_members")));
    }

    /// The shareable history records for a group, from this
    /// device's archive (row 64): plain-text messages only,
    /// the newest 100, oldest first, in the exact shapes the
    /// backend contract carries. The library applies its own
    /// eligibility rules on top; this only bounds and shapes
    /// what the archive can offer.
    fn history_records(&self, chat_jid: &str) -> Vec<backend::HistoryMessageRecord> {
        let Some(store) = self.session.live.as_ref().and_then(|session| session.store.as_ref())
        else {
            return Vec::new();
        };
        let Ok(messages) = store.messages(chat_jid) else {
            return Vec::new();
        };
        let mut records: Vec<backend::HistoryMessageRecord> = messages
            .into_iter()
            .map(|(message, _)| message)
            .filter(|message| {
                matches!(message.kind, backend::LiveMessageKind::Text)
                    && !message.body.trim().is_empty()
            })
            .map(|message| backend::HistoryMessageRecord {
                id: message.id,
                author_jid: message.sender_jid,
                from_me: message.from_me,
                timestamp: message.timestamp,
                body: message.body,
                mentions: message.mentions,
                delivery: message.delivery,
            })
            .collect();
        let excess = records.len().saturating_sub(100);
        records.drain(..excess);
        records
    }

    /// Sends the member-label editor's draft for a group
    /// (row 65): the trimmed text, empty clearing the label.
    /// The outcome event speaks and clears the pending flag;
    /// nothing is applied locally before it lands.
    pub(crate) fn set_own_member_label(&mut self, chat_id: u64) {
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let label = self.panels.groups.member_label_draft.trim().to_owned();
        // The pending flag arms only when the command
        // actually left: it clears only in the
        // outcome events, and the editor's Save stays
        // disabled while it stands.
        if self.send_backend_outcome(backend::BackendCommand::SetOwnMemberLabel {
            chat_jid: jid,
            label,
        }) {
            self.panels.groups.member_label_pending = Some(chat_id);
        }
    }

    /// Leaves a live group and archives the local row. The
    /// archive is optimistic: a LeaveGroupFailed restores the
    /// row's previous archived flag, since a failed leave means
    /// the account is still a member.
    pub(crate) fn leave_group(&mut self, chat_id: u64) {
        if let Some(jid) = self.live_jid(chat_id) {
            // Dispatch first: the archive flip
            // below persists, while the failure event that
            // would roll it back can only answer a command
            // that left.
            if !self.send_backend_outcome(backend::BackendCommand::LeaveGroup { chat_jid: jid }) {
                return;
            }
            let previous =
                self.chatlist.chats.iter().find(|c| c.id == chat_id).is_some_and(|c| c.archived);
            self.conversation.pending_leave.entry(chat_id).or_insert(previous);
        }
        // Archive locally WITHOUT routing through apply_chat_action:
        // its three-way diff also fired Unpin/Unmute (and a backend
        // Archive) for a group the user simply left (logic review
        // F19). Local state + archive write only.
        let mut flipped = false;
        if let Some(c) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            flipped = !c.archived;
            c.archived = true;
        }
        // The archived flag is a filter input, so an archive
        // that actually flips it is a roster change: without
        // the bump the visible-chats memo would keep serving
        // the left group under the unarchived filters
        // (mirroring the LeaveGroupFailed rollback).
        if flipped {
            if let Some(session) = &mut self.session.live {
                session.note_roster_change();
            }
        }
        let snapshot = self.session.live.as_ref().and_then(|session| {
            let jid = session.jids.get(&chat_id)?.clone();
            let ts = session.times.get(&chat_id).copied().unwrap_or(0);
            let chat = self.chatlist.chats.iter().find(|c| c.id == chat_id)?.clone();
            Some((chat, jid, ts))
        });
        if let Some((chat, jid, ts)) = snapshot {
            // The parentage-preserving conversion: the
            // plain one strips community
            // parentage on this write path too.
            let row = self.chat_row_to_live(&chat, &jid, ts);
            if let Some(session) = &self.session.live {
                if let Some(store) = &session.store {
                    let _ = store.upsert_chat(&row);
                }
            }
        }
        if self.session.live.is_none() {
            self.shell.notice = Some(Notice::info("You left the group.".to_owned()));
        }
    }

    /// Reports a DM contact from the info dock's Report row.
    /// The report flow is the message menu's own: a
    /// confirmation modal naming the contact, then the
    /// ReportSpam command over a real message. The dock names
    /// no message, so the chat's latest incoming message with
    /// an archived protocol identity carries the report (the
    /// report sends the message with it, as the modal's text
    /// says). A chat with nothing reportable answers with the
    /// honest refusal instead of opening a modal that could
    /// only fail; until this routing existed, the dock's
    /// Report row blocked the contact, which its label never
    /// said.
    pub(crate) fn report_chat(&mut self, chat_id: u64) {
        if self.session.live.is_none() {
            self.shell.notice =
                Some(Notice::error(crate::i18n::t("notice.report_needs_connection")));
            return;
        }
        let candidate = self
            .session
            .live
            .as_ref()
            .and_then(|s| s.messages.get(&chat_id))
            .and_then(|msgs| msgs.iter().rev().find(|(_, m)| m.sender.is_some()).map(|(_, m)| m.id))
            .filter(|id| self.session.protocol_ids.contains_key(id));
        let Some(msg_id) = candidate else {
            self.shell.notice = Some(Notice::error(crate::i18n::t("notice.report_unavailable")));
            return;
        };
        let name = self
            .chatlist
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "this contact".to_owned());
        self.shell.ui_confirm = Some(crate::state::UiConfirm::ReportSpam { chat_id, msg_id, name });
    }

    /// Blocks/unblocks a DM contact: local state plus the backend
    /// command in live mode. The set flips at once, but in live
    /// mode the success is announced only when the server's
    /// Blocklist report confirms the toggle, and a BlockFailed
    /// restores the set: a "Contact blocked." spoken at click
    /// time was a claim the server had not yet agreed to. Demo
    /// mode has no server to wait for, so its notice stays
    /// immediate and local, like the demo's other truths.
    pub(crate) fn toggle_block_contact(&mut self, chat_id: u64) {
        let was_blocked = self.session.blocked_chats.contains(&chat_id);
        let now_blocked = !was_blocked;
        let mut sent = false;
        if let Some(jid) = self.live_jid(chat_id) {
            // Dispatch first: the set flip below
            // is persisted at once, while the failure event
            // that would roll it back can only answer a
            // command that left.
            if !self.send_backend_outcome(backend::BackendCommand::BlockContact {
                chat_jid: jid,
                block: now_blocked,
            }) {
                return;
            }
            self.conversation.pending_blocks.entry(chat_id).or_insert(was_blocked);
            sent = true;
        }
        if was_blocked {
            self.session.blocked_chats.remove(&chat_id);
        } else {
            self.session.blocked_chats.insert(chat_id);
        }
        // The set is persisted (to the encrypted archive store)
        // so the panel still shows the right
        // state after a restart, before (or without) the
        // backend's connect-time blocklist fetch.
        self.persist_blocked_chats();
        if !sent {
            self.shell.notice = Some(Notice::info(if now_blocked {
                "Contact blocked.".to_owned()
            } else {
                "Contact unblocked.".to_owned()
            }));
        }
    }
}
