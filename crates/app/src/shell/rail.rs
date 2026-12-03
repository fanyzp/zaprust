use crate::state::{App, Screen, RAIL_WIDTH};
use crate::theme::{rgb, SP_1, SP_2};
use crate::widgets::rail_button;
use core::filter::total_unread;
use eframe::egui::{self, Align, Layout, Sense, Vec2};

impl App {
    // Rail: the reference client's left-edge navigation
    // column. Single-pane mode has no rail at all (the bottom
    // bar takes its place).
    //
    // Lower-rail disposition: the reference rail's lower set is
    // not shipped as dead buttons. Its gallery icon opens the
    // cross-chat Media hub (see `profile::media_hub`), shipped
    // as its own slice; its glyph is the tree's existing Image
    // glyph (the official Material "image" glyph, U+E3F4).
    // The account-swap icon's function is not available on
    // linked devices (account switching is a phone-side
    // feature), so it does not ship until it can do its real
    // work. Meta AI is skipped by owner decision.
    pub(crate) fn draw_rail(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let unread = total_unread(&self.chatlist.chats);
        let status_unviewed = self.updates_has_unviewed();
        let channels_unread = core::filter::channels_has_unread(&self.chatlist.chats);
        let panel = egui::Panel::left("rail")
            .exact_size(RAIL_WIDTH)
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
                            // screen's list: in single-pane mode
                            // an open conversation closes back to
                            // it. The flag is NOT ignored in
                            // two-pane mode (the layout, the
                            // router and the conversation
                            // shortcuts all read it), so it is
                            // only cleared where closing is the
                            // meaning: single-pane.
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
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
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
                                    21.5,
                                    crate::theme::glass_wash(
                                        t,
                                        t.bg_panel_alt,
                                        (press * 170.0) as u8,
                                    ),
                                );
                            } else if hov > 0.001 {
                                ui.painter().circle_filled(
                                    rect.center(),
                                    21.5,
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
                                19.0,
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
                    });
                });
            });
        // The rail sits one ladder step above the panel; the
        // crisp column line closes the step so the boundary
        // reads as a deliberate line.
        crate::widgets::soft_right_edge(root, panel.response.rect, t);
    }
}
