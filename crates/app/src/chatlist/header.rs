use crate::state::App;
use crate::theme::rgb;
use core::filter::ChatFilter;
use core::theme::Tokens;
use eframe::egui::{self, RichText};

impl App {
    /// The single-pane chat list header: the app name on the
    /// left and a kebab menu on the right carrying the
    /// destinations the rail holds in two-pane mode (New
    /// chat, Starred, Settings), the phone pattern of one
    /// title and one menu.
    /// On a filtered page (Channels, Groups, Archived) the
    /// header is instead a back chevron and the destination's
    /// own title: those pages are full-screen here, and the
    /// chevron is the way back to the chat list.
    pub(super) fn draw_chat_list_header_portrait(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let mut go: Option<crate::state::Screen> = None;
        let mut new_chat = false;
        ui.horizontal(|ui| {
            if self.shell.screen.is_filtered_list() {
                if crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::ChevronLeft,
                    32.0,
                    &crate::i18n::t("common.back"),
                    None,
                )
                .clicked()
                {
                    go = Some(crate::state::Screen::Chats);
                }
                ui.label(
                    RichText::new(crate::i18n::t(self.shell.screen.filtered_title_key()))
                        .font(crate::theme::medium(15.0))
                        .color(rgb(t.text_primary)),
                );
                return;
            }
            // The app name is the title, like the phone client:
            // the brand is a name, not a localized string.
            ui.label(
                RichText::new("WhatsHeaven")
                    .font(crate::theme::semibold(19.0))
                    .color(rgb(t.text_primary)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kebab = crate::widgets::icon_button(
                    ui,
                    t,
                    crate::icons::Icon::MoreVert,
                    32.0,
                    &crate::i18n::t("conversation.more_options"),
                    None,
                );
                egui::Popup::menu(&kebab)
                    .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
                    .width(220.0)
                    .show(|ui| {
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Chat),
                            &crate::i18n::t("chats.new_chat"),
                            None,
                        )
                        .clicked()
                        {
                            new_chat = true;
                            ui.close();
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Star),
                            &crate::i18n::t("nav.starred"),
                            None,
                        )
                        .clicked()
                        {
                            go = Some(crate::state::Screen::Starred);
                            ui.close();
                        }
                        if crate::widgets::menu_item_icon(
                            ui,
                            t,
                            Some(crate::icons::Icon::Settings),
                            &crate::i18n::t("nav.settings"),
                            None,
                        )
                        .clicked()
                        {
                            go = Some(crate::state::Screen::Settings);
                            ui.close();
                        }
                    });
                crate::anim::stock_popup_enter(
                    ui.ctx(),
                    egui::Popup::default_response_id(&kebab),
                    kebab.rect.center(),
                );
            });
        });
        if new_chat {
            self.panels.new_chat.open = true;
        }
        if let Some(screen) = go {
            self.shell.screen = screen;
            if screen == crate::state::Screen::Chats {
                self.chatlist.filter = ChatFilter::All;
            }
        }
    }
}
