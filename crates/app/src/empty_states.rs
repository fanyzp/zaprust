//! Per-destination empty states for the content pane, plus the
//! end-to-end encryption footers (NUI-9).
//!
//! The native Windows client gives every rail destination its
//! own right-side empty state instead of one generic placeholder:
//! Chats carries a row of shortcut circles, Calls three large
//! tiles, Status and Channels a glyph with two shortcut circles,
//! and Communities a glyph with no actions at all. Each variant
//! ends with the destination's end-to-end encryption line at the
//! foot of the pane. The Chats circles are Send document, Add
//! contact and Invite friends; the native fourth circle (Ask
//! Meta AI) is skipped by the owner's ruling, and Invite friends
//! is omitted too: the app has no invite or share flow to point
//! it at, and an empty-state button must never be dead.
//!
//! The same encryption line also sits at the foot of the Chats
//! list panel and the Calls panel, painted over the panel's
//! bottom edge by [`paint_panel_e2ee_footer`].

use crate::state::{App, NewChatStep, Screen};
use crate::theme::rgb;
use core::theme::Tokens;
use eframe::egui::{self, Align2, FontId, Pos2, Sense, Vec2};

/// One shortcut on an empty state. Every variant performs the
/// real action it names; there are no decorative buttons here.
#[derive(Clone, Copy)]
enum EmptyAction {
    /// Open the new-chat picker (Send document lands here too:
    /// a document is sent into a chat, so the picker is the
    /// first real step of that flow).
    NewChatPicker,
    /// Open the new-chat popup on its new-contact form.
    AddContact,
    /// Open the Calls panel's contact picker to start a call.
    StartCall,
    /// Open the call-link creation dialog.
    NewCallLink,
    /// Open the status text composer.
    TextStatus,
    /// Open the system picker for a photo or video status.
    MediaStatus,
    /// Open the Channels panel's create form.
    CreateChannel,
    /// Open the Channels panel's find-by-link form.
    ExploreChannels,
}

/// The end-to-end encryption line for a surface: a lock glyph
/// and one sentence whose encryption phrase carries the accent,
/// the native construction. `prefix` is the locale-resolved
/// lead-in; the phrase itself is its own key so every surface
/// shares the exact wording.
fn e2ee_layout_job(t: Tokens, prefix: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = FontId::proportional(12.5);
    job.append(
        prefix,
        0.0,
        egui::text::TextFormat {
            font_id: font.clone(),
            color: rgb(t.text_secondary),
            ..Default::default()
        },
    );
    job.append(
        &crate::i18n::t("e2ee.phrase"),
        0.0,
        egui::text::TextFormat { font_id: font, color: rgb(t.accent), ..Default::default() },
    );
    job
}

/// Paints the encryption line centred in a strip of `strip_h`
/// at the bottom of `rect`. The strip is first filled with
/// `fill`, so the line owns its strip instead of painting over
/// whatever the surface left there.
fn paint_e2ee_strip(
    painter: &egui::Painter,
    rect: egui::Rect,
    t: Tokens,
    prefix: &str,
    fill: egui::Color32,
) {
    let strip = egui::Rect::from_min_size(
        Pos2::new(rect.left(), rect.bottom() - 30.0),
        Vec2::new(rect.width(), 30.0),
    );
    painter.rect_filled(strip, egui::CornerRadius::ZERO, fill);
    let galley = painter.layout_job(e2ee_layout_job(t, prefix));
    let total_w = 14.0 + 6.0 + galley.size().x;
    let cy = strip.center().y;
    let mut x = strip.center().x - total_w / 2.0;
    crate::icons::draw(
        painter,
        crate::icons::Icon::Lock,
        Pos2::new(x + 7.0, cy),
        13.0,
        rgb(t.text_secondary),
        fill,
    );
    x += 14.0 + 6.0;
    painter.galley(Pos2::new(x, cy - galley.size().y / 2.0), galley, rgb(t.text_secondary));
}

/// The encryption footer at the foot of a list panel (Chats,
/// Calls): painted after the panel, from the panel's own rect.
pub(crate) fn paint_panel_e2ee_footer(
    root: &egui::Ui,
    panel_rect: egui::Rect,
    t: Tokens,
    prefix: &str,
) {
    paint_e2ee_strip(root.painter(), panel_rect, t, prefix, rgb(t.bg_panel));
}

/// One shortcut circle: a filled disc on the top ladder rung
/// (`bg_search`) with its glyph, and its label centred under it.
/// Returns true on click.
fn shortcut_circle(
    ui: &mut egui::Ui,
    t: Tokens,
    id: &str,
    icon: crate::icons::Icon,
    label: &str,
    center_x: f32,
    top: f32,
) -> bool {
    const D: f32 = 56.0;
    let rect = egui::Rect::from_min_size(Pos2::new(center_x - D / 2.0, top), Vec2::splat(D));
    let resp = ui.interact(rect, egui::Id::unique(("empty_circle", id)), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("empty_circle_hov", id), resp.hovered());
    let fill = rgb(core::theme::mix(t.bg_search, t.text_primary, 0.07 * hov));
    ui.painter().circle_filled(rect.center(), D / 2.0, fill);
    crate::icons::draw(ui.painter(), icon, rect.center(), 24.0, rgb(t.text_primary), fill);
    ui.painter().text(
        Pos2::new(center_x, top + D + 14.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        rgb(t.text_primary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One Calls tile: a large rounded rect on the same ladder rung,
/// glyph above its label, both centred. Returns true on click.
fn shortcut_tile(
    ui: &mut egui::Ui,
    t: Tokens,
    id: &str,
    icon: crate::icons::Icon,
    label: &str,
    left: f32,
    top: f32,
) -> bool {
    const W: f32 = 132.0;
    const H: f32 = 104.0;
    let rect = egui::Rect::from_min_size(Pos2::new(left, top), Vec2::new(W, H));
    let resp = ui.interact(rect, egui::Id::unique(("empty_tile", id)), Sense::click());
    let hov = crate::anim::hover_factor(ui, ("empty_tile_hov", id), resp.hovered());
    let fill = rgb(core::theme::mix(t.bg_search, t.text_primary, 0.07 * hov));
    ui.painter().rect_filled(rect, egui::CornerRadius::same(14), fill);
    let cx = rect.center().x;
    crate::icons::draw(
        ui.painter(),
        icon,
        Pos2::new(cx, top + 34.0),
        26.0,
        rgb(t.text_primary),
        fill,
    );
    ui.painter().text(
        Pos2::new(cx, top + 74.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        rgb(t.text_primary),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// The content pane's empty state for the active
    /// destination, replacing the old single generic placeholder
    /// (brand mark, product name, one link) that every
    /// destination shared. Shown while no conversation is open
    /// in the pane; the layout is the native one per destination
    /// (see the module note), centred in the pane with the
    /// encryption line at its foot. In single-pane mode a back
    /// chevron at the top returns to the list, mirroring the
    /// conversation header.
    pub(crate) fn draw_conversation_placeholder(&mut self, root: &mut egui::Ui) {
        let t = self.tokens();
        let screen = self.shell.screen;
        let mut action: Option<EmptyAction> = None;
        // The pane fill is the app background, not the chat
        // ground: the native empty right side measures #1D1F1F
        // (the rail rung, bg_app), while the open conversation's
        // ground measures #161717 (bg_chat). See
        // riset-nui/PALETTE-RECHECK-1.md.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(rgb(t.bg_app))).show(
            root,
            |ui| {
                if self.shell.single_pane {
                    ui.horizontal(|ui| {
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
                            self.shell.conversation_open = false;
                        }
                    });
                }
                let rect = ui.available_rect_before_wrap();
                let cx = rect.center().x;
                // The destination's glyph, heading and subheading,
                // where the native state carries them. Chats has
                // none of the three: its native state is the circles
                // row alone (the owner's screenshots), so nothing is
                // invented above it here.
                let (glyph, heading, sub): (
                    Option<crate::icons::Icon>,
                    Option<String>,
                    Option<String>,
                ) = match screen {
                    Screen::Calls => (Some(crate::icons::Icon::Phone), None, None),
                    Screen::Updates => (
                        Some(crate::icons::Icon::Status),
                        Some(crate::i18n::t("empty.status_title")),
                        Some(crate::i18n::t("empty.status_sub")),
                    ),
                    Screen::Channels => (
                        Some(crate::icons::Icon::Channel),
                        Some(crate::i18n::t("empty.channels_title")),
                        Some(crate::i18n::t("empty.channels_sub")),
                    ),
                    Screen::Communities => (
                        Some(crate::icons::Icon::Communities),
                        Some(crate::i18n::t("empty.communities_title")),
                        Some(crate::i18n::t("empty.communities_sub")),
                    ),
                    _ => (None, None, None),
                };
                // Vertical budget: glyph disc, heading, subheading,
                // then the action row; the block is centred as one.
                let sub_galley = sub.as_ref().map(|s| {
                    ui.painter().layout(
                        s.clone(),
                        FontId::proportional(14.0),
                        rgb(t.text_secondary),
                        420.0,
                    )
                });
                let mut block_h = 0.0;
                if glyph.is_some() {
                    block_h += 72.0 + 18.0;
                }
                if heading.is_some() {
                    block_h += 30.0 + 8.0;
                }
                if let Some(g) = &sub_galley {
                    block_h += g.size().y + 20.0;
                }
                block_h += if screen == Screen::Calls { 104.0 } else { 56.0 + 28.0 };
                let mut y = rect.top() + ((rect.height() - 30.0 - block_h) / 2.0).max(0.0);
                if let Some(icon) = glyph {
                    let center = Pos2::new(cx, y + 36.0);
                    ui.painter().circle_filled(center, 36.0, rgb(t.bg_panel_alt));
                    crate::icons::draw(
                        ui.painter(),
                        icon,
                        center,
                        34.0,
                        rgb(t.text_faint),
                        rgb(t.bg_panel_alt),
                    );
                    y += 72.0 + 18.0;
                }
                if let Some(heading) = &heading {
                    ui.painter().text(
                        Pos2::new(cx, y + 15.0),
                        Align2::CENTER_CENTER,
                        heading,
                        crate::theme::semibold(22.0),
                        rgb(t.text_primary),
                    );
                    y += 30.0 + 8.0;
                }
                if let Some(g) = sub_galley {
                    let size = g.size();
                    ui.painter().galley(Pos2::new(cx - size.x / 2.0, y), g, rgb(t.text_secondary));
                    y += size.y + 20.0;
                }
                // The action row, per destination.
                match screen {
                    Screen::Calls => {
                        let total_w = 132.0 * 3.0 + 16.0 * 2.0;
                        let mut x = cx - total_w / 2.0;
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_start",
                            crate::icons::Icon::Phone,
                            &crate::i18n::t("empty.calls_start"),
                            x,
                            y,
                        ) {
                            action = Some(EmptyAction::StartCall);
                        }
                        x += 132.0 + 16.0;
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_link",
                            crate::icons::Icon::Link,
                            &crate::i18n::t("empty.calls_link"),
                            x,
                            y,
                        ) {
                            action = Some(EmptyAction::NewCallLink);
                        }
                        x += 132.0 + 16.0;
                        if shortcut_tile(
                            ui,
                            t,
                            "calls_dial",
                            crate::icons::Icon::AddCall,
                            &crate::i18n::t("empty.calls_dial"),
                            x,
                            y,
                        ) {
                            action = Some(EmptyAction::StartCall);
                        }
                    }
                    Screen::Updates => {
                        if shortcut_circle(
                            ui,
                            t,
                            "status_text",
                            crate::icons::Icon::Edit,
                            &crate::i18n::t("empty.status_text"),
                            cx - 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::TextStatus);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "status_media",
                            crate::icons::Icon::PhotoCamera,
                            &crate::i18n::t("empty.status_media"),
                            cx + 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::MediaStatus);
                        }
                    }
                    Screen::Channels => {
                        if shortcut_circle(
                            ui,
                            t,
                            "channels_create",
                            crate::icons::Icon::Plus,
                            &crate::i18n::t("empty.channels_create"),
                            cx - 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::CreateChannel);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "channels_explore",
                            crate::icons::Icon::Search,
                            &crate::i18n::t("empty.channels_explore"),
                            cx + 64.0,
                            y,
                        ) {
                            action = Some(EmptyAction::ExploreChannels);
                        }
                    }
                    Screen::Communities => {
                        // No actions: the native Communities empty
                        // state carries none.
                    }
                    _ => {
                        // Chats (and the filtered chat-list modes):
                        // Send document, Add contact. Invite friends
                        // is omitted: no invite flow exists to wire
                        // it to (see the module note).
                        if shortcut_circle(
                            ui,
                            t,
                            "chats_document",
                            crate::icons::Icon::Document,
                            &crate::i18n::t("empty.chats_document"),
                            cx - 72.0,
                            y,
                        ) {
                            action = Some(EmptyAction::NewChatPicker);
                        }
                        if shortcut_circle(
                            ui,
                            t,
                            "chats_add_contact",
                            crate::icons::Icon::GroupAdd,
                            &crate::i18n::t("chats.add_contact"),
                            cx + 72.0,
                            y,
                        ) {
                            action = Some(EmptyAction::AddContact);
                        }
                    }
                }
                // The encryption line at the foot of the pane, in
                // the destination's own variant.
                let prefix = match screen {
                    Screen::Calls => crate::i18n::t("e2ee.calls_prefix"),
                    Screen::Communities => crate::i18n::t("e2ee.communities_prefix"),
                    _ => crate::i18n::t("e2ee.messages_prefix"),
                };
                paint_e2ee_strip(ui.painter(), rect, t, &prefix, rgb(t.bg_chat));
            },
        );
        match action {
            Some(EmptyAction::NewChatPicker) => {
                self.panels.new_chat.open = true;
            }
            Some(EmptyAction::AddContact) => {
                self.panels.new_chat.open = true;
                self.panels.new_chat.step = NewChatStep::ContactForm;
            }
            Some(EmptyAction::StartCall) => {
                self.calls.picker_search.clear();
                self.calls.picker_open = true;
            }
            Some(EmptyAction::NewCallLink) => {
                self.calls.link_create_open = true;
                self.calls.link_created = None;
            }
            Some(EmptyAction::TextStatus) => {
                self.panels.updates.composer_open = true;
                self.panels.updates.error = None;
            }
            Some(EmptyAction::MediaStatus) => {
                self.pick_status_media();
            }
            Some(EmptyAction::CreateChannel) => {
                self.panels.channel_create_open = true;
                self.panels.channel_find_open = false;
            }
            Some(EmptyAction::ExploreChannels) => {
                self.panels.channel_find_open = true;
                self.panels.channel_create_open = false;
            }
            None => {}
        }
    }
}
