//! The profile dock itself: `App::draw_profile_dock` composes the
//! building blocks from `super::dock` into the per-kind info
//! surface, and the App methods under it apply the actions the
//! dock gathers (group edits, participant ops, block toggles).

use super::dock::{
    dock_card_section, dock_info_row, dock_member_row, dock_member_row_labeled, dock_prose,
    dock_row, dock_separator, ephemeral_menu, ephemeral_value, info_bottom_rows, on_off,
    profile_ai_body, profile_counts_section, profile_header, profile_user_body, InfoDanger,
    DOCK_LABEL_X,
};
use super::{profile_kind, MemberAction, ProfileIntents, ProfileKind};
use crate::icons::Icon;
use crate::state::{App, Notice, UiConfirm};
use crate::theme::{rgb, SP_1, SP_2, SP_3};
use crate::widgets::{button, text_field, Btn};
use core::model::ChatKind;
use eframe::egui::{self, RichText};

impl App {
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
            }
            self.panels.profile_form_for = Some(chat.id);
            self.panels.group_subject_edit = chat.title.clone();
            self.panels.group_desc_edit = String::new();
            self.panels.add_participant_input = String::new();
            self.panels.add_member_open = false;
            // The member-label draft reseeds for the new chat.
            self.panels.groups.member_label_draft_chat = None;
        }
        let live_members = self.panels.groups.live_members.get(&chat.id).cloned();
        let mut close = false;
        let mut toggle_mute = false;
        let mut export = false;
        let mut open_sibling: Option<u64> = None;
        // The group settings' Change photo button defers its
        // file pick to after the dock draw (the pick is a
        // blocking OS dialog; the section closures only record
        // the intent).
        let mut group_photo_pick = false;
        let mut intents = ProfileIntents::default();
        // Gallery clicks (section 25), applied after the draw
        // like the intents.
        let mut gallery_actions = super::gallery::GalleryActions::default();
        // Disappearing-panel clicks, applied the same way.
        let mut disappearing_actions = super::disappearing::DisappearingActions::default();
        // Backend commands the business surfaces queue during
        // the draw (the scroll closure cannot reach the
        // session); sent when the draw is done.
        let mut dock_commands: Vec<backend::BackendCommand> = Vec::new();
        // Whether demo fixtures may stand in as content in the
        // gallery's tiles (the one predicate every fixture
        // lookup gates on).
        let demo_allowed = self.demo_fixtures_allowed();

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
            // The same line the conversation header shows: the
            // chat's own in demo mode, the watched contact's
            // real presence in live mode.
            ProfileKind::User => self.header_subtitle(&chat),
        };
        // The user variant's identifier line and About text: the
        // live JID when live, nothing otherwise (demo data has
        // no address to show, and no caption stands in for one).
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
        let user_id_line: Option<String> =
            if kind == ProfileKind::User { self.live_jid(chat.id) } else { None };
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
        if kind == ProfileKind::User && self.session.live_mode {
            if let Some(jid) = &user_id_line {
                if self.session.contact_about_requested.insert(jid.clone()) {
                    dock_commands
                        .push(backend::BackendCommand::FetchContactAbout { chat_jid: jid.clone() });
                }
            }
        }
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
            // Native header anatomy: the close (or, on the verify
            // panel, back) button sits at the left edge and the
            // title follows it. The verify panel's header is two
            // lines: its title and the chat's display name under it.
            let verify = self.panels.profile_verify;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), if verify { 40.0 } else { 28.0 }),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let (btn_icon, btn_tip) = if verify {
                        (Icon::ChevronLeft, crate::i18n::t("common.back"))
                    } else {
                        (Icon::X, crate::i18n::t("common.close"))
                    };
                    if crate::widgets::icon_button(ui, t, btn_icon, 28.0, &btn_tip, None).clicked()
                        && !exiting
                    {
                        if verify {
                            self.panels.profile_verify = false;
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
                    } else {
                        ui.label(
                            RichText::new(info_title)
                                .font(crate::theme::semibold(15.0))
                                .color(rgb(t.text_primary)),
                        );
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
                        profile_user_body(
                            ui,
                            t,
                            user_id_line.as_deref(),
                            user_about.as_deref(),
                            (media_count, link_count, doc_count),
                            chat.favorite,
                            chat.locked,
                            chat.ephemeral_secs,
                            &mut intents,
                        );
                        if let Some(jid) = &user_id_line {
                            let jid = jid.clone();
                            super::business::business_section(
                                ui,
                                t,
                                &mut self.panels.business,
                                &jid,
                                &mut dock_commands,
                            );
                        }
                    }
                    ProfileKind::Group | ProfileKind::Channel => {
                        // The native group info structure, top to
                        // bottom: description with its edit pencil,
                        // the single Media row, the settings rows,
                        // then this client's group management and
                        // member sections, then the bottom action
                        // group. (The native media thumbnail strip
                        // is not painted here: the dock has no
                        // thumbnail paint path of its own, and the
                        // Media row opens the gallery where the
                        // real thumbnails live.)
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
                                    self.save_group_info(chat.id);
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
                            let (bell_icon, _) =
                                if chat.muted { (Icon::BellOff, ()) } else { (Icon::Bell, ()) };
                            if dock_info_row(
                                ui,
                                t,
                                Some((bell_icon, t.text_secondary)),
                                &crate::i18n::t("profile.notification_settings"),
                                None,
                                None,
                                t.text_primary,
                            )
                            .clicked()
                                && !exiting
                            {
                                toggle_mute = true;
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
                            let resp = dock_info_row(
                                ui,
                                t,
                                Some((Icon::Schedule, t.text_secondary)),
                                &crate::i18n::t("profile.disappearing"),
                                Some(&ephemeral_value(chat.ephemeral_secs)),
                                None,
                                t.text_primary,
                            );
                            ephemeral_menu(t, &resp, chat.ephemeral_secs, &mut intents);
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
                                intents.toggle_lock = true;
                            }
                            dock_separator(ui, t);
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
                                        // Announcement and locked modes.
                                        let (announce_on, locked_on) = self
                                            .panels
                                            .groups
                                            .modes
                                            .get(&chat.id)
                                            .copied()
                                            .unwrap_or((false, false));
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 28.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let mut on = announce_on;
                                                crate::widgets::switch(ui, &mut on, t);
                                                if on != announce_on {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::SetGroupAnnounce {
                                                    chat_jid: jid,
                                                    announce: on,
                                                },
                                            );
                                                    }
                                                }
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.announce_mode",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_primary)),
                                                );
                                            },
                                        );
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 28.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let mut on = locked_on;
                                                crate::widgets::switch(ui, &mut on, t);
                                                if on != locked_on {
                                                    if let Some(jid) = self.live_jid(chat.id) {
                                                        self.send_backend(
                                                backend::BackendCommand::SetGroupLocked {
                                                    chat_jid: jid,
                                                    locked: on,
                                                },
                                            );
                                                    }
                                                }
                                                ui.label(
                                                    RichText::new(crate::i18n::t(
                                                        "profile.locked_mode",
                                                    ))
                                                    .size(12.0)
                                                    .color(rgb(t.text_primary)),
                                                );
                                            },
                                        );
                                        ui.add_space(SP_3);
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

                        // Members (live list wins over demo names).
                        // Each row is one clean unit; every per-member
                        // action lives in the row's kebab menu.
                        if chat.kind == ChatKind::Group {
                            if let Some(live_list) = &live_members {
                                // The painted list is capped:
                                // a group can exceed 1,000 members,
                                // and painting every row (plus a
                                // per-member avatar lookup) every
                                // frame degrades the whole panel. The
                                // tail states the remainder honestly,
                                // the demo fallback's own pattern.
                                const MEMBER_LIST_CAP: usize = 200;
                                let shown = live_list.len().min(MEMBER_LIST_CAP);
                                let member_photos: Vec<Option<egui::TextureId>> = live_list
                                    .iter()
                                    .take(shown)
                                    .map(|row| {
                                        self.member_avatar_photo(&ctx, &row.address, &row.label)
                                    })
                                    .collect();
                                let mut member_action: Option<MemberAction> = None;
                                dock_card_section(
                                    ui,
                                    t,
                                    &crate::i18n::tf(
                                        "profile.members_count",
                                        "count",
                                        &live_list.len().to_string(),
                                    ),
                                    None,
                                    |ui| {
                                        for (row, photo) in
                                            live_list.iter().take(shown).zip(member_photos.iter())
                                        {
                                            let Some(kebab) = dock_member_row_labeled(
                                                ui,
                                                t,
                                                &row.label,
                                                row.detail.as_deref(),
                                                row.admin,
                                                true,
                                                *photo,
                                                row.member_label.as_deref(),
                                            ) else {
                                                continue;
                                            };
                                            egui::Popup::menu(&kebab)
                                                .frame(crate::theme::glass_panel_frame(
                                                    t,
                                                    crate::theme::RADIUS_PANEL,
                                                ))
                                                .width(208.0)
                                                .show(|ui| {
                                                    // Message is offered
                                                    // only when a DM chat
                                                    // with this member
                                                    // actually exists.
                                                    let dm_id =
                                                        self.session.live.as_ref().and_then(|s| {
                                                            s.jids
                                                                .iter()
                                                                .find(|(_, jid)| {
                                                                    **jid == row.address
                                                                })
                                                                .map(|(id, _)| *id)
                                                        });
                                                    if let Some(dm_id) = dm_id {
                                                        if crate::widgets::menu_item_icon(
                                                            ui,
                                                            t,
                                                            Some(Icon::Chat),
                                                            &crate::i18n::t("profile.message"),
                                                            None,
                                                        )
                                                        .clicked()
                                                        {
                                                            member_action =
                                                                Some(MemberAction::Message(dm_id));
                                                            ui.close();
                                                        }
                                                    }
                                                    let (label_key, op) = if row.admin {
                                                        (
                                                            "profile.remove_admin",
                                                            backend::ParticipantOp::Demote,
                                                        )
                                                    } else {
                                                        (
                                                            "profile.make_admin",
                                                            backend::ParticipantOp::Promote,
                                                        )
                                                    };
                                                    if crate::widgets::menu_item_icon(
                                                        ui,
                                                        t,
                                                        Some(Icon::Shield),
                                                        &crate::i18n::t(label_key),
                                                        None,
                                                    )
                                                    .clicked()
                                                    {
                                                        member_action = Some(MemberAction::Op(
                                                            row.address.clone(),
                                                            op,
                                                        ));
                                                        ui.close();
                                                    }
                                                    // A painted hairline, not
                                                    // ui.separator(): the split
                                                    // before the danger item
                                                    // takes the standard soft
                                                    // form, inset to the item
                                                    // text line at the soft
                                                    // alpha (design standard,
                                                    // hairline discipline).
                                                    ui.add_space(SP_1);
                                                    let (line, _) = ui.allocate_exact_size(
                                                        egui::vec2(ui.available_width(), 1.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let inset =
                                                        crate::theme::LIST_PANEL_INSET_X as f32;
                                                    let c = rgb(t.border);
                                                    ui.painter().hline(
                                                        (line.left() + inset)
                                                            ..=(line.right() - inset),
                                                        line.center().y,
                                                        egui::Stroke::new(
                                                            1.0_f32,
                                                            egui::Color32::from_rgba_unmultiplied(
                                                                c.r(),
                                                                c.g(),
                                                                c.b(),
                                                                100,
                                                            ),
                                                        ),
                                                    );
                                                    ui.add_space(SP_1);
                                                    if crate::widgets::menu_item_danger(
                                                        ui,
                                                        t,
                                                        Icon::Delete,
                                                        &crate::i18n::t("common.remove"),
                                                    )
                                                    .clicked()
                                                    {
                                                        member_action = Some(MemberAction::Remove(
                                                            row.address.clone(),
                                                            row.label.clone(),
                                                        ));
                                                        ui.close();
                                                    }
                                                });
                                            crate::anim::stock_popup_enter(
                                                ui.ctx(),
                                                egui::Popup::default_response_id(&kebab),
                                                kebab.rect.center(),
                                            );
                                            ui.add_space(SP_1);
                                        }
                                        if live_list.len() > shown {
                                            ui.label(
                                                RichText::new(format!(
                                                    "… and {} more",
                                                    live_list.len() - shown
                                                ))
                                                .size(12.0)
                                                .color(rgb(t.text_faint)),
                                            );
                                        }
                                    },
                                );
                                match member_action {
                                    Some(MemberAction::Message(dm_id)) => {
                                        self.select_chat_now(dm_id);
                                        close = true;
                                    }
                                    Some(MemberAction::Op(address, op)) => {
                                        self.group_participant_op(chat.id, Some(address), op);
                                    }
                                    Some(MemberAction::Remove(address, name)) => {
                                        self.shell.ui_confirm = Some(UiConfirm::RemoveMember {
                                            chat_id: chat.id,
                                            address,
                                            name,
                                        });
                                    }
                                    None => {}
                                }
                            }
                        }
                        // Members (demo names from the subtitle).
                        // Demo rows carry no actions (there is no
                        // backend behind them), so they render
                        // without a kebab: a menu with no working
                        // items would be a dead control.
                        if chat.kind == ChatKind::Group
                            && live_members.is_none()
                            && !members.is_empty()
                        {
                            dock_card_section(
                                ui,
                                t,
                                &crate::i18n::tf(
                                    "profile.members_count",
                                    "count",
                                    &(members.len() + extra_members).to_string(),
                                ),
                                None,
                                |ui| {
                                    // Add member row: in live groups it
                                    // opens the inline add form right here;
                                    // demo mode says group management is
                                    // live-only.
                                    if dock_row(
                                        ui,
                                        t,
                                        Some((Icon::Plus, t.accent)),
                                        &crate::i18n::t("profile.add_member"),
                                        t.accent,
                                        false,
                                    )
                                    .on_hover_text(crate::i18n::t("profile.add_member_caption"))
                                    .clicked()
                                    {
                                        if self.session.live.is_some() {
                                            self.panels.add_member_open =
                                                !self.panels.add_member_open;
                                            self.panels.add_participant_input.clear();
                                        } else {
                                            self.shell.notice = Some(Notice::info(crate::i18n::t(
                                                "profile.add_member_caption",
                                            )));
                                        }
                                    }
                                    if self.panels.add_member_open && self.session.live.is_some() {
                                        ui.add_space(SP_1);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 40.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if button(ui, t, "Add", Btn::Primary).clicked() {
                                                    self.group_participant_op(
                                                        chat.id,
                                                        None,
                                                        backend::ParticipantOp::Add,
                                                    );
                                                    self.panels.add_participant_input.clear();
                                                    self.panels.add_member_open = false;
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
                                    }
                                    for (i, name) in members.iter().enumerate() {
                                        if i > 0 {
                                            dock_separator(ui, t);
                                        }
                                        let photo = self.demo_avatar(&ctx, name);
                                        dock_member_row(ui, t, name, None, i == 0, false, photo);
                                        ui.add_space(SP_1);
                                    }
                                    if extra_members > 0 {
                                        ui.horizontal(|ui| {
                                            ui.add_space(DOCK_LABEL_X);
                                            ui.label(
                                                RichText::new(format!(
                                                    "See all ({extra_members} more)"
                                                ))
                                                .size(12.0)
                                                .color(rgb(t.accent)),
                                            );
                                        });
                                    }
                                },
                            );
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
        if gallery_actions.back {
            self.panels.gallery_section = None;
        }
        if let Some(section) = gallery_actions.section {
            self.panels.gallery_section = Some(section);
        }
        if let Some(id) = gallery_actions.view_photo {
            self.media.viewing_photo = Some(id);
        }
        if let Some(id) = gallery_actions.locate {
            self.conversation.scroll_to_message = Some(id);
            self.conversation.highlight_message = Some(id);
            self.conversation.highlight_started = None;
        }
        for id in gallery_actions.fetch_photos {
            self.ensure_photo_fetch(id);
        }
        for id in gallery_actions.fetch_stickers {
            self.ensure_sticker_fetch(id);
        }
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
            self.shell.screen = crate::state::Screen::Starred;
            close = true;
        }
        if intents.toggle_favorite {
            self.apply_favorite(chat.id, !chat.favorite);
        }
        if intents.toggle_lock {
            self.request_lock_chat(chat.id, !chat.locked);
        }
        if intents.clear_chat {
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
        if let Some(secs) = intents.ephemeral_pick {
            self.set_disappearing_timer(chat.id, secs);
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
            // action says so): open the in-chat search strip for
            // the chat the dock describes, with focus armed, and
            // close the dock back onto the conversation. (Before
            // this fix the action focused the chat-list search
            // instead, which searches other chats entirely.)
            self.conversation.chat_search.open = true;
            self.conversation.chat_search.chat_id = self.chatlist.selected_chat;
            self.conversation.chat_search.focus_armed = true;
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
        if close || intents.close {
            self.panels.profile_open = false;
            self.panels.business.catalog_open_for = None;
            self.panels.gallery_section = None;
            self.shell.disappearing_open = false;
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
            if let backend::BackendCommand::FetchContactAbout { chat_jid } = &cmd {
                let chat_jid = chat_jid.clone();
                if !self.send_backend_outcome(cmd) {
                    self.session.contact_about_requested.remove(&chat_jid);
                }
                continue;
            }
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
