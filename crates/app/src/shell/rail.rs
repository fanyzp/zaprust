use crate::state::{App, Screen, RAIL_WIDTH};
use crate::theme::{rgb, SP_1, SP_2};
use crate::widgets::rail_button;
use core::filter::total_unread;
use eframe::egui::{self, Align, Layout, Sense, Vec2};

impl App {
    // Rail: the reference client's left-edge navigation
    // column. The phone arrangement (portrait mode) has no
    // rail at all (the bottom bar takes its place); every
    // other mode draws it, single-pane included.
    //
    // Lower-rail disposition: the reference rail's lower set is
    // not shipped as dead buttons. Its gallery icon opens the
    // cross-chat Media hub (see `profile::media_hub`), shipped
    // as its own slice; its glyph is the tree's existing Image
    // glyph (the official Material "image" glyph, U+E3F4).
    // The account-swap icon's function is not available on
    // linked devices (account switching is a phone-side
    // feature), so it does not ship until it can do its real
    // work. The Meta AI flower sits in the lower set above the
    // media entry, and only while the server offers this
    // account the bot (see `meta_ai_chat_id`): no offer, no
    // entry, never a dead button.
    pub(crate) fn draw_rail(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let unread = total_unread(&self.chatlist.chats);
        let status_unviewed = self.updates_has_unviewed();
        let channels_unread = core::filter::channels_has_unread(&self.chatlist.chats);
        let panel = egui::Panel::left("rail")
            .exact_size(RAIL_WIDTH)
            .resizable(false)
            .frame(egui::Frame::new().fill(rgb(t.bg_app)))
            .show(root, |ui| {
                ui.vertical_centered(|ui| {
                    // No app logo, the rail starts straight with navigation.
                    ui.add_space(SP_2);
                    // The reference client's rail set, in its
                    // order: Chats, Calls, Status, Channels,
                    // Communities. Starred, Archived and the
                    // group filter live in the chat list's own
                    // surfaces, not on the rail.
                    let rail_labels = [
                        (Screen::Chats, crate::icons::Icon::ChatLines, crate::i18n::t("nav.chats")),
                        (Screen::Calls, crate::icons::Icon::Phone, crate::i18n::t("nav.calls")),
                        (
                            Screen::Updates,
                            crate::icons::Icon::Status,
                            crate::i18n::t("nav.updates"),
                        ),
                        (
                            Screen::Channels,
                            crate::icons::Icon::Channel,
                            crate::i18n::t("nav.channels"),
                        ),
                        (
                            Screen::Communities,
                            crate::icons::Icon::Communities,
                            crate::i18n::t("nav.communities"),
                        ),
                    ];
                    for (screen, icon, label) in &rail_labels {
                        let screen = *screen;
                        // The badge language: Chats carries the
                        // total unread count pill; Status carries
                        // the plain accent dot while an unviewed
                        // update exists, and Channels carries the
                        // same dot while a followed channel has
                        // unread posts (the reference marks both);
                        // no marker anywhere else.
                        let count = match screen {
                            Screen::Chats => unread,
                            _ => 0,
                        };
                        let dot = (screen == Screen::Updates && status_unviewed)
                            || (screen == Screen::Channels && channels_unread);
                        if rail_button(ui, *icon, label, self.shell.screen == screen, count, dot, t)
                        {
                            self.shell.screen = screen;
                            // Rail navigation lands on the new
                            // screen's list; only in single-pane
                            // mode does that close the conversation.
                            if self.shell.single_pane {
                                self.shell.conversation_open = false;
                            }
                            self.chatlist.filter = screen.filter();
                            self.panels.open_community = None;
                            self.panels.community_home_from_overview = false;
                            self.panels.community_origin = None;
                        }
                        ui.add_space(SP_1);
                    }
                    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                        ui.add_space(SP_2);
                        // Profile lives at the very bottom, like a desktop client should.
                        {
                            // The allocation is the rail button's
                            // 40 so the bottom cluster keeps the
                            // rail's rhythm; the disc painted in
                            // it is the native profile disc,
                            // measured at 24 points across.
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                            self.shell.profile_anchor = Some(rect.center());
                            // Pointer feedback: a halo wash behind
                            // the disc, crossfading on the shared
                            // factors like every other rail control.
                            let hov = crate::anim::hover_factor(
                                ui,
                                "rail_profile_avatar",
                                resp.hovered(),
                            );
                            let press = crate::anim::press_factor(
                                ui,
                                "rail_profile_avatar",
                                resp.is_pointer_button_down_on(),
                            );
                            if press > 0.001 {
                                ui.painter().circle_filled(
                                    rect.center(),
                                    15.0,
                                    crate::theme::glass_wash(
                                        t,
                                        t.bg_panel_alt,
                                        (press * 170.0) as u8,
                                    ),
                                );
                            } else if hov > 0.001 {
                                ui.painter().circle_filled(
                                    rect.center(),
                                    15.0,
                                    crate::theme::glass_wash(
                                        t,
                                        t.bg_panel_alt,
                                        (hov * 115.0) as u8,
                                    ),
                                );
                            }
                            crate::profile::paint_my_avatar_disc(
                                ui.painter(),
                                rect.center(),
                                12.0,
                                &self.panels.my_profile,
                                t,
                            );
                            if resp.clicked() {
                                // The avatar is the Settings door:
                                // the account modal opens from the
                                // Settings home's profile header.
                                self.shell.screen = Screen::Settings;
                                self.shell.conversation_open = false;
                            }
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(crate::i18n::t("nav.settings"));
                        }
                        ui.add_space(SP_1);
                        // The gallery entry: the media hub.
                        if self.rail_media_entry(ui, t) {
                            self.open_media_hub();
                        }
                        // The Meta AI entry, above the media
                        // entry in the lower set, present only
                        // while the bot is offered (or its chat
                        // already stands in the roster).
                        if let Some(meta_id) = self.meta_ai_chat_id() {
                            ui.add_space(SP_1);
                            let selected = self.shell.screen == Screen::Chats
                                && self.chatlist.selected_chat == meta_id;
                            let label = crate::i18n::t("nav.meta_ai");
                            if rail_button(
                                ui,
                                crate::icons::Icon::MetaAi,
                                &label,
                                selected,
                                0,
                                false,
                                t,
                            ) {
                                self.open_meta_ai_chat();
                            }
                        }
                    });
                });
            });
        // The rail sits one ladder step above the panel; the
        // crisp column line closes the step so the boundary
        // reads as a deliberate line.
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
    }

    /// The Meta AI chat's ID when the entry may show: the bot
    /// the backend's directory read offered this account, or a
    /// bot chat already standing in the roster (an account with
    /// history with the assistant keeps its entry even before a
    /// fresh directory answer lands). No offer and no chat: no
    /// entry.
    pub(crate) fn meta_ai_chat_id(&self) -> Option<u64> {
        if let Some(session) = &self.session.live {
            if let Some(jid) = &session.meta_ai_jid {
                return Some(crate::live::jid_id(jid));
            }
        }
        self.chatlist.chats.iter().find(|c| c.meta_ai).map(|c| c.id)
    }

    /// Opens the Meta AI chat from the rail entry. A chat
    /// already in the roster is selected in place; an offered
    /// chat never opened stands in the detached slot (the
    /// community announcement pattern) until its first messages
    /// land it in the roster.
    pub(crate) fn open_meta_ai_chat(&mut self) {
        let Some(id) = self.meta_ai_chat_id() else {
            return;
        };
        if !self.chatlist.chats.iter().any(|c| c.id == id)
            && self.conversation.detached_chat.as_ref().is_none_or(|c| c.id != id)
        {
            let offered =
                self.session.live.as_ref().is_some_and(|session| session.meta_ai_jid.is_some());
            if offered {
                self.conversation.detached_chat = Some(core::model::Chat {
                    id,
                    kind: core::model::ChatKind::Dm,
                    title: "Meta AI".to_owned(),
                    subtitle: String::new(),
                    preview: String::new(),
                    preview_sender: None,
                    preview_mine: false,
                    preview_delivery: None,
                    preview_media: None,
                    time: String::new(),
                    unread: 0,
                    mentions: 0,
                    pinned: false,
                    archived: false,
                    locked: false,
                    ephemeral_secs: 0,
                    muted: false,
                    mute_until: 0,
                    favorite: false,
                    avatar_seed: (id % 251) as u8,
                    verified: true,
                    meta_ai: true,
                    community: None,
                    messages: Vec::new(),
                });
            }
        }
        self.shell.screen = Screen::Chats;
        if self.shell.single_pane {
            self.shell.conversation_open = true;
        }
        self.chatlist.filter = Screen::Chats.filter();
        self.panels.open_community = None;
        self.panels.community_home_from_overview = false;
        self.panels.community_origin = None;
        self.select_chat_now(id);
    }
}
