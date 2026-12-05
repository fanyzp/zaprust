//! The blocked-contacts page (parity row 101), reached from
//! Privacy & Security and drawn inside the settings panel:
//! the secondary-surface rule applies here too, so the page
//! is a list in the panel, never a full screen.
//!
//! One row per blocked contact this client can name (the
//! chat roster, then the live session's address book: the
//! same sources the profile panel reasons from). Every
//! toggle, in both directions, rides the profile panel's
//! block path: the set flips at once, the confirming
//! Blocklist report speaks the success, and a BlockFailed
//! restores the set exactly. A "Block a contact" picker over
//! the roster's direct chats not yet blocked feeds the same
//! path.

use super::*;

impl App {
    /// The profile photos for the blocked page's rows, keyed
    /// by chat id and resolved through the same funnels the
    /// chat list and the conversation header paint from
    /// ([`App::chat_avatar_photo`] for a roster chat,
    /// [`App::member_avatar_photo`] for an address-book
    /// identity the roster has no chat for): a contact that
    /// wears its photo on those surfaces wears it here too,
    /// and a contact with no photo resolves to no entry, so
    /// its row keeps the painted fallback. The resolution
    /// runs up front, before the page paints, because the
    /// resolver needs the app mutably (its ensure pass
    /// starts fetches and decodes into the shared texture
    /// caches).
    pub(crate) fn blocked_photos(
        &mut self,
        ctx: &egui::Context,
    ) -> std::collections::HashMap<u64, egui::TextureId> {
        let mut photos = std::collections::HashMap::new();
        for id in self.session.blocked_chats.iter().copied().collect::<Vec<u64>>() {
            if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == id).cloned() {
                if let Some(tex) = self.chat_avatar_photo(ctx, &chat) {
                    photos.insert(id, tex);
                }
            } else {
                let address = self.session.live.as_ref().and_then(|session| {
                    session.jids.get(&id).map(|jid| {
                        let name = session
                            .names
                            .get(jid)
                            .filter(|n| !n.is_empty())
                            .cloned()
                            .unwrap_or_else(|| jid.clone());
                        (jid.clone(), name)
                    })
                });
                if let Some((jid, name)) = address {
                    if let Some(tex) = self.member_avatar_photo(ctx, &jid, &name) {
                        photos.insert(id, tex);
                    }
                }
            }
        }
        photos
    }

    pub(crate) fn page_blocked(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        // Header: a back chevron to Privacy & Security and
        // the page's own title, the filtered-list pattern.
        let mut back = false;
        ui.horizontal(|ui| {
            if crate::widgets::icon_button(
                ui,
                t,
                crate::icons::Icon::ChevronLeft,
                28.0,
                &crate::i18n::t("common.back"),
                None,
            )
            .clicked()
            {
                back = true;
            }
            ui.label(
                RichText::new(crate::i18n::t("privacy.blocked"))
                    .font(crate::theme::semibold(crate::theme::TEXT_TITLE)),
            );
        });
        if back {
            self.panels.settings_blocked_open = false;
            self.settings.settings_tab = "Privacy & Security";
            return;
        }
        ui.add_space(SP_4);
        // The named blocked contacts, in title order. An id
        // the roster and the address book cannot name does
        // not render: a row without a name would be a dead
        // surface, and the count on the Privacy page still
        // reports the set's full size.
        let mut entries: Vec<(u64, String, String)> = Vec::new();
        for id in self.session.blocked_chats.iter().copied().collect::<Vec<u64>>() {
            if let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == id) {
                entries.push((id, chat.title.clone(), chat.subtitle.clone()));
            } else if let Some(session) = &self.session.live {
                if let Some(jid) = session.jids.get(&id) {
                    let name = session
                        .names
                        .get(jid)
                        .filter(|n| !n.is_empty())
                        .cloned()
                        .unwrap_or_else(|| jid.clone());
                    entries.push((id, name, jid.clone()));
                }
            }
        }
        entries.sort_by_key(|e| e.1.to_lowercase());
        let photos = self.blocked_photos(ui.ctx());
        let mut toggle: Option<u64> = None;
        if entries.is_empty() {
            settings_card(ui, t, |ui| {
                ui.label(
                    RichText::new(crate::i18n::t("privacy.blocked_none"))
                        .size(12.0)
                        .color(rgb(t.text_secondary)),
                );
            });
        } else {
            settings_card(ui, t, |ui| {
                for (idx, (id, title, subtitle)) in entries.iter().enumerate() {
                    if idx > 0 {
                        divider(ui, t);
                    }
                    let chat = self.chatlist.chats.iter().find(|c| c.id == *id);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        match chat {
                            Some(chat) => {
                                crate::widgets::paint_chat_avatar_photo(
                                    ui.painter(),
                                    rect.center(),
                                    20.0,
                                    chat,
                                    photos.get(id).copied(),
                                );
                            }
                            None => match photos.get(id) {
                                Some(tex) => {
                                    crate::widgets::paint_photo_avatar(
                                        ui.painter(),
                                        rect.center(),
                                        20.0,
                                        *tex,
                                    );
                                }
                                None => {
                                    crate::widgets::paint_person_avatar(
                                        ui.painter(),
                                        rect.center(),
                                        20.0,
                                        title,
                                        (*id % 251) as u8,
                                    );
                                }
                            },
                        }
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(title.clone())
                                    .font(crate::theme::medium(15.0))
                                    .color(rgb(t.text_primary)),
                            );
                            if !subtitle.is_empty() {
                                ui.label(
                                    RichText::new(subtitle.clone())
                                        .size(12.0)
                                        .color(rgb(t.text_secondary)),
                                );
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let kebab = crate::widgets::icon_button(
                                ui,
                                t,
                                crate::icons::Icon::MoreVert,
                                28.0,
                                &crate::i18n::t("conversation.more_options"),
                                None,
                            );
                            egui::Popup::menu(&kebab).frame(crate::theme::popup_frame(t)).show(
                                |ui| {
                                    if crate::widgets::menu_item_icon(
                                        ui,
                                        t,
                                        Some(crate::icons::Icon::Person),
                                        &crate::i18n::t("profile.unblock"),
                                        None,
                                    )
                                    .clicked()
                                    {
                                        toggle = Some(*id);
                                        ui.close();
                                    }
                                },
                            );
                            crate::anim::stock_popup_enter(
                                ui.ctx(),
                                egui::Popup::default_response_id(&kebab),
                                kebab.rect.center(),
                            );
                        });
                    });
                }
            });
        }
        ui.add_space(SP_4);
        // Block a contact: the picker lists the roster's
        // direct chats not yet blocked; picking one blocks
        // through the same path and closes the picker.
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("privacy.block_contact"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            self.panels.block_picker_open = !self.panels.block_picker_open;
        }
        if self.panels.block_picker_open {
            ui.add_space(SP_2);
            let candidates: Vec<(u64, String)> = self
                .chatlist
                .chats
                .iter()
                .filter(|c| {
                    c.kind == core::model::ChatKind::Dm
                        && !self.session.blocked_chats.contains(&c.id)
                })
                .map(|c| (c.id, c.title.clone()))
                .collect();
            settings_card(ui, t, |ui| {
                if candidates.is_empty() {
                    ui.label(
                        RichText::new(crate::i18n::t("privacy.block_picker_none"))
                            .size(12.0)
                            .color(rgb(t.text_secondary)),
                    );
                }
                for (idx, (id, title)) in candidates.iter().enumerate() {
                    if idx > 0 {
                        divider(ui, t);
                    }
                    ui.horizontal(|ui| {
                        // The name is a truncating galley bounded
                        // by the Block button's reserve: an
                        // unbounded label
                        // paints past the row and over the button.
                        let block_label = crate::i18n::t("profile.block");
                        let spacing = ui.spacing().item_spacing.x;
                        let name_max = (ui.available_width()
                            - crate::widgets::button_width(ui, &block_label)
                            - spacing)
                            .max(0.0);
                        let mut job = egui::text::LayoutJob::single_section(
                            title.clone(),
                            egui::TextFormat {
                                font_id: crate::theme::medium(15.0),
                                color: rgb(t.text_primary),
                                ..Default::default()
                            },
                        );
                        job.wrap = egui::text::TextWrapping::from_wrap_mode_and_width(
                            egui::TextWrapMode::Truncate,
                            name_max,
                        );
                        let galley = ui.painter().layout_job(job);
                        let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                        ui.painter().galley(rect.min, galley, rgb(t.text_primary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::widgets::button(
                                ui,
                                t,
                                &block_label,
                                crate::widgets::Btn::Danger,
                            )
                            .clicked()
                            {
                                toggle = Some(*id);
                                self.panels.block_picker_open = false;
                            }
                        });
                    });
                }
            });
        }
        if let Some(id) = toggle {
            self.toggle_block_contact(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::live::{LinkStatus, LiveSession};
    use std::collections::HashMap;

    /// The demo dataset in the state a `--demo` launch
    /// builds: `App::new` under a plain launch starts live
    /// and discards the dataset, so the test installs it the
    /// same way the demo branch of `App::new` does.
    fn demo_app(ctx: &egui::Context) -> crate::state::App {
        let mut app = crate::state::App::new(crate::state::Args::parse(), ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.notice = None;
        app.chatlist.chats = core::model::demo_chats();
        app
    }

    /// A minimal live session for the address-book path:
    /// channels over a local pair, nothing staged.
    fn test_session() -> LiveSession {
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel::<backend::BackendCommand>();
        let (_evt_tx, evt_rx) = std::sync::mpsc::channel::<backend::BackendEvent>();
        LiveSession {
            saved_contacts: HashMap::new(),
            saved_contact_forms: HashMap::new(),
            retired_contact_forms: HashMap::new(),
            saved_contacts_report_step: 0,
            orphaned_contact_forms: std::collections::HashSet::new(),
            chat_positions: HashMap::new(),
            pending_archive: None,
            channels: backend::BackendChannels { commands: cmd_tx, events: evt_rx },
            status: LinkStatus::Linked,
            qr: None,
            qr_expires_at: None,
            pair_code: None,
            pair_code_at: None,
            passkey: None,
            passkey_ceremony: Default::default(),
            account: String::new(),
            meta_ai_jid: None,
            connected_at: None,
            syncing: false,
            sync_last_activity: None,
            synced_once: false,
            sync_percent: None,
            sync_completed_at: None,
            sync_finishing: false,
            roster_generation: 0,
            archive_starred_generation: 0,
            seeded_unread: std::collections::HashSet::new(),
            msg_index: HashMap::new(),
            msg_index_complete: std::collections::HashSet::new(),
            ephemeral_index: std::collections::BTreeMap::new(),
            store: None,
            jids: HashMap::new(),
            messages: HashMap::new(),
            times: HashMap::new(),
            fake: false,
            logout_requested: false,
            app_state_resyncing: false,
            flags: HashMap::new(),
            engaged_chats: std::collections::HashSet::new(),
            photo_refs: HashMap::new(),
            voice_refs: HashMap::new(),
            video_refs: HashMap::new(),
            video_thumbs: HashMap::new(),
            poster_refs: HashMap::new(),
            video_dims: HashMap::new(),
            document_refs: HashMap::new(),
            gif_videos: std::collections::HashSet::new(),
            sticker_anim: HashMap::new(),
            sticker_thumbs: HashMap::new(),
            document_thumbs: HashMap::new(),
            location_thumbs: HashMap::new(),
            preview_thumbs: HashMap::new(),
            view_once_ids: std::collections::HashSet::new(),
            verified_names: HashMap::new(),
            verified_levels: HashMap::new(),
            verified_checked: std::collections::HashSet::new(),
            sticker_refs: HashMap::new(),
            photo_thumbs: HashMap::new(),
            message_mentions: HashMap::new(),
            names: HashMap::new(),
            avatar_bytes: HashMap::new(),
            media_thumb_budget: crate::live::ByteBudget::default(),
            avatar_byte_budget: crate::live::ByteBudget::default(),
            avatar_missing: HashMap::new(),
            avatar_requested: std::collections::HashSet::new(),
            history: HashMap::new(),
            channel_meta: HashMap::new(),
            channel_infos: HashMap::new(),
            server_ids: HashMap::new(),
            channel_history: HashMap::new(),
            pending_channel_votes: HashMap::new(),
            channels_list_requested: false,
            channel_info_requested: std::collections::HashSet::new(),
            history_armed: std::collections::HashSet::new(),
            paged_chats: std::collections::HashSet::new(),
            paged_to_start: std::collections::HashSet::new(),
            history_boundary: std::collections::HashSet::new(),
            poll_ballots: HashMap::new(),
            event_ballots: HashMap::new(),
        }
    }

    #[test]
    fn blocked_rows_resolve_the_chat_list_photo() {
        // Sarah Miller's bundled portrait is the photo the
        // chat list paints for her one-to-one chat. With her
        // chat blocked, the blocked page must resolve the
        // same texture for her row instead of painting the
        // fallback disc.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let sarah = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Sarah Miller")
            .expect("the demo set has Sarah Miller")
            .clone();
        app.session.blocked_chats.insert(sarah.id);
        let list_photo = app.chat_avatar_photo(&ctx, &sarah);
        assert!(list_photo.is_some(), "the chat list paints Sarah's portrait");
        let photos = app.blocked_photos(&ctx);
        assert_eq!(
            photos.get(&sarah.id),
            list_photo.as_ref(),
            "the blocked row resolves the same photo as the chat list"
        );
    }

    #[test]
    fn blocked_photos_invent_nothing_the_list_lacks() {
        // The showcase group carries no photo in demo mode:
        // the chat list paints its glyph, and the blocked
        // page must resolve no photo for it either.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let group = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.title == "Lake House Christmas")
            .expect("the demo set has the showcase group")
            .clone();
        app.session.blocked_chats.insert(group.id);
        assert!(app.chat_avatar_photo(&ctx, &group).is_none());
        let photos = app.blocked_photos(&ctx);
        assert!(!photos.contains_key(&group.id));
    }

    #[test]
    fn blocked_address_book_rows_resolve_a_staged_picture() {
        // A blocked identity the roster has no chat for is
        // named from the session's address book. Bytes
        // staged for its JID decode through the member
        // funnel (the conversation header's path), and the
        // blocked page must resolve the same texture for
        // its row instead of painting the initials disc.
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let jid = "5551234@s.whatsapp.net";
        let id: u64 = 987_654;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([200, 30, 30, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        let mut session = test_session();
        session.jids.insert(id, jid.to_owned());
        session.names.insert(jid.to_owned(), "Blocked Promo".to_owned());
        session.put_avatar_bytes(jid.to_owned(), png);
        app.session.live = Some(session);
        app.session.blocked_chats.insert(id);
        assert!(app.chatlist.chats.iter().all(|c| c.id != id), "no roster chat carries this id");
        let direct = app.member_avatar_photo(&ctx, jid, "Blocked Promo");
        assert!(direct.is_some(), "the member funnel resolves the staged picture");
        let photos = app.blocked_photos(&ctx);
        assert_eq!(
            photos.get(&id),
            direct.as_ref(),
            "the blocked row resolves the same photo as the member funnel"
        );
    }
}
