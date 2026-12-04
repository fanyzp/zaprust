use crate::state::App;
use crate::theme::rgb;
use core::filter::{filter_chats, ChatFilter};
use core::model::{Chat, ChatKind};
use core::theme::Tokens;
use eframe::egui;

/// The chat row's preview line: in a group the sender's name
/// prefixes the preview ("Sender: text"); everywhere else the
/// preview stands alone. Shared by the chat row and the
/// community home's other-group rows.
/// The filter chip's label key in the locale system. Chip
/// labels are interface vocabulary, so they live with the other
/// interface strings rather than in the data model. The
/// one-to-one filter's arm stays for exhaustiveness even
/// though its Personal chip is retired: the native chip row
/// carries no Personal chip.
pub(super) fn filter_label_key(f: ChatFilter) -> &'static str {
    match f {
        ChatFilter::All => "chats.filter_all",
        ChatFilter::Unread => "chats.filter_unread",
        ChatFilter::Private => "chats.filter_personal",
        ChatFilter::Favorites => "chats.filter_favorites",
        ChatFilter::Groups => "chats.filter_groups",
        ChatFilter::Channels => "chats.filter_channels",
        ChatFilter::Archived => "chats.filter_archived",
        ChatFilter::Locked => "nav.locked",
    }
}

/// Every roster count the list header paints, from ONE pass
/// over the chats: the filter chips (unread, favorites,
/// groups), the archived entry row (archived), and the locked
/// folder's entry row (locked). These were five separate
/// full-roster passes per frame, each re-walking the roster
/// with its own filter closure. The counted chip filters
/// exclude archived and locked chats, like the lists they
/// label do; the archived and locked counts cover every chat
/// in their state, matching the entry rows that carry them.
#[derive(Clone, Copy, Default)]
pub(crate) struct RosterCounts {
    pub(super) unread: usize,
    pub(super) favorites: usize,
    pub(super) groups: usize,
    pub(super) archived: usize,
    pub(super) locked: usize,
}

/// The chat list's verified-badge memo: the DM
/// roster's JIDs and the set of chats already badged, built
/// under one key of the live session. The work it caches ran
/// on every frame before: a cloned JID list for every DM, a
/// rebuilt hash set, and a full roster scan, all producing the
/// same answer until the roster actually changes. The memo is
/// kept in egui's temp data, the way the filter chip row keeps
/// its drag state, and is rebuilt only when its key moves.
#[derive(Clone, Default)]
pub(super) struct VerifiedBadgeMemo {
    /// The session's roster generation, verified-name count,
    /// and asserted-tier fold when the memo was built. The
    /// name count rides along because a verified name can land
    /// for a roster that did not change, and its badge must
    /// not wait for the next roster change to appear. The
    /// tier fold rides along because an assertion can change
    /// for an identity the roster and the name book already
    /// hold, and a downgrade must retract its badge without
    /// waiting either. `None` while there is no
    /// live session.
    pub(super) key: Option<(u64, usize, u64)>,
    pub(super) dm_jids: Vec<String>,
    pub(super) applied: std::collections::HashSet<u64>,
}

pub(crate) fn roster_counts(chats: &[Chat]) -> RosterCounts {
    let mut counts = RosterCounts::default();
    for c in chats {
        if c.archived {
            counts.archived += 1;
        }
        if c.locked {
            counts.locked += 1;
        }
        if !c.archived && !c.locked {
            if c.unread > 0 {
                counts.unread += 1;
            }
            if c.favorite {
                counts.favorites += 1;
            }
            if c.kind == ChatKind::Group {
                counts.groups += 1;
            }
        }
    }
    counts
}

/// What the filter row's labels button produced this
/// frame: nothing, a label to filter the list by, or the
/// door into the label editor to create a new one. The
/// pick is returned, not applied, so the caller owns the
/// state writes (the chat list's draw, like the Labels
/// panel's row clicks below its own draw).
pub(super) enum FilterLabelPick {
    None,
    Filter(String),
    Create,
}

/// The per-label tagged-chat counts the labels dropdown
/// paints beside each name: one pass over the
/// chat-to-label map, the same source the Labels panel
/// counts from, so the two surfaces can never disagree.
fn label_chat_counts(
    chat_labels: &std::collections::HashMap<String, std::collections::HashSet<String>>,
) -> std::collections::HashMap<String, usize> {
    let mut map: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for set in chat_labels.values() {
        for id in set {
            *map.entry(id.clone()).or_default() += 1;
        }
    }
    map
}

/// The popup menu hairline: a painted 1 px line inset to
/// the panel inset at soft alpha, the members panel's
/// split form (design standard, hairline discipline).
fn menu_hairline(ui: &mut egui::Ui, t: Tokens) {
    ui.add_space(crate::theme::SP_1);
    let (line, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    let inset = crate::theme::LIST_PANEL_INSET_X as f32;
    let c = rgb(t.border);
    ui.painter().hline(
        (line.left() + inset)..=(line.right() - inset),
        line.center().y,
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 100)),
    );
    ui.add_space(crate::theme::SP_1);
}

/// The filter row's chevron button and the labels
/// dropdown it opens: one row per label (the name, its
/// tagged-chat count in the hint slot), a hairline, and
/// the new-label door wired to the real editor. The
/// button is the row's fixed right end, outside the chip
/// strip, so it is always on screen and pressable. The
/// construction it replaces kept the button inside the
/// scrolling strip, where it scrolled away with the
/// chips, and its click only stepped the strip sideways:
/// invisible whenever the chips already fit, which read
/// as a dead button (the owner's report). The native
/// button opens this dropdown instead.
pub(super) fn filter_labels_button(
    ui: &mut egui::Ui,
    t: Tokens,
    business: &crate::state::BusinessState,
) -> FilterLabelPick {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(28.0), egui::Sense::click());
    ui.painter().circle_filled(rect.center(), 14.0, rgb(t.bg_panel_alt));
    crate::icons::draw(
        ui.painter(),
        crate::icons::Icon::ChevronDown,
        rect.center(),
        crate::icons::SIZE_ROW,
        rgb(t.text_secondary),
        rgb(t.bg_panel_alt),
    );
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut labels: Vec<&backend::LiveLabel> = business.labels.iter().collect();
    labels.sort_by(|a, b| a.name.cmp(&b.name));
    let counts = label_chat_counts(&business.chat_labels);
    let mut pick = FilterLabelPick::None;
    egui::Popup::menu(&resp)
        .frame(crate::theme::glass_panel_frame(t, crate::theme::RADIUS_PANEL))
        .width(220.0)
        .show(|ui| {
            for label in &labels {
                let count = counts.get(&label.id).copied().unwrap_or(0);
                let hint = core::filter::format_count(count as u64);
                if crate::widgets::menu_item_icon(ui, t, None, &label.name, Some(&hint)).clicked() {
                    pick = FilterLabelPick::Filter(label.id.clone());
                    ui.close();
                }
            }
            if !labels.is_empty() {
                menu_hairline(ui, t);
            }
            if crate::widgets::menu_item_icon(
                ui,
                t,
                Some(crate::icons::Icon::Plus),
                &crate::i18n::t("labels.new"),
                None,
            )
            .clicked()
            {
                pick = FilterLabelPick::Create;
                ui.close();
            }
        });
    crate::anim::stock_popup_enter(
        ui.ctx(),
        egui::Popup::default_response_id(&resp),
        resp.rect.center(),
    );
    pick
}

/// The FNV-1a fold of the set of chat JIDs carrying
/// `label_id`: the member JIDs sorted, their bytes folded
/// with a 0xff separator byte between JIDs so a different
/// split of the same concatenated bytes cannot alias to
/// the same set. A membership fold, not a count, because a
/// tag/untag swap preserves the count while changing which
/// chats the label filter must show.
fn label_members_fold(
    chat_labels: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    label_id: &str,
) -> u64 {
    let mut members: Vec<&str> = chat_labels
        .iter()
        .filter(|(_, set)| set.contains(label_id))
        .map(|(jid, _)| jid.as_str())
        .collect();
    members.sort_unstable();
    let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
    for (index, jid) in members.iter().enumerate() {
        if index > 0 {
            fp ^= u64::from(0xff_u8);
            fp = fp.wrapping_mul(0x0100_0000_01b3);
        }
        for b in jid.as_bytes() {
            fp ^= u64::from(*b);
            fp = fp.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fp
}

/// The memo key of [`App::visible_chats`]: the
/// live session's roster generation, the active filter, the
/// search query and the label selection. While a live
/// session stands, its roster generation is the roster's
/// version: every mutation path bumps it when a field
/// `filter_chats` reads changes on any row (title, preview,
/// preview sender, unread, archived, locked, pinned,
/// favorite, kind) or when a chat's activity timestamp
/// moves the list order, so a matching key proves the
/// filtered ordering is still the answer and neither the
/// text fold the old memo keyed on nor the filter itself
/// runs again. The label selection rides in the key as the
/// label ID plus a fold of its member set, so any
/// membership change re-runs the filter even when no
/// roster generation bump accompanies it. In demo mode
/// there is no session and no generation, so the key falls
/// back to the roster fingerprint fold (`demo_fingerprint`),
/// which is sound there because demo rosters are small and
/// mutate outside any session bookkeeping.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct VisibleChatsKey {
    roster_generation: Option<u64>,
    demo_fingerprint: u64,
    filter: u8,
    search: String,
    label: Option<String>,
    label_members: u64,
    chats_len: usize,
}

/// The chat list's filter memo: the key the visible ordering
/// was computed under, and the ordering itself as indices
/// into `App::chats`. Indices, not references, so the memo
/// can live inside the app it indexes.
#[derive(Clone)]
pub(crate) struct FilterMemo {
    key: VisibleChatsKey,
    pub(crate) indices: Vec<usize>,
}

impl App {
    /// The visible chats for the current filter and query, as
    /// indices into `chats`, memoized on [`VisibleChatsKey`]:
    /// on a
    /// key hit the cached ordering is returned by reference,
    /// with no fold over the roster's text and no fresh Vec;
    /// the full filter (with its per-chat lowercase
    /// allocations) runs only when the key moves. The label
    /// selection rides in the key as the filtered label's ID
    /// plus a fold of its member set: any membership change
    /// re-runs the filter, definition-only changes do not need
    /// to.
    pub(crate) fn visible_chats(&self) -> std::cell::Ref<'_, Vec<usize>> {
        let key = self.visible_chats_key();
        if self.chatlist.filter_memo.borrow().as_ref().is_some_and(|memo| memo.key == key) {
            return std::cell::Ref::map(self.chatlist.filter_memo.borrow(), |memo| {
                &memo.as_ref().expect("the memo was just checked").indices
            });
        }
        let mut filtered =
            filter_chats(&self.chatlist.chats, self.chatlist.filter, &self.chatlist.search);
        if let Some(label_id) = &self.panels.business.label_filter {
            // The label filter narrows the list to the chats
            // carrying the label, resolved through the live
            // session's JID book.
            let tagged_jids: std::collections::HashSet<&str> = self
                .panels
                .business
                .chat_labels
                .iter()
                .filter(|(_, set)| set.contains(label_id))
                .map(|(jid, _)| jid.as_str())
                .collect();
            let jids: std::collections::HashMap<u64, &str> = self
                .session
                .live
                .as_ref()
                .map(|session| session.jids.iter().map(|(id, jid)| (*id, jid.as_str())).collect())
                .unwrap_or_default();
            filtered.retain(|c| jids.get(&c.id).is_some_and(|jid| tagged_jids.contains(jid)));
        }
        let base = self.chatlist.chats.as_ptr() as usize;
        let indices: Vec<usize> = filtered
            .iter()
            .map(|c| ((*c as *const Chat) as usize - base) / std::mem::size_of::<Chat>())
            .collect();
        *self.chatlist.filter_memo.borrow_mut() = Some(FilterMemo { key, indices });
        std::cell::Ref::map(self.chatlist.filter_memo.borrow(), |memo| {
            &memo.as_ref().expect("the memo was just stored").indices
        })
    }
}

impl App {
    /// The current [`VisibleChatsKey`]: the roster generation
    /// in live mode, the fingerprint fold in demo mode (see
    /// the key's doc comment for why the two modes differ).
    fn visible_chats_key(&self) -> VisibleChatsKey {
        let label_members =
            self.panels.business.label_filter.as_ref().map_or(0, |label_id| {
                label_members_fold(&self.panels.business.chat_labels, label_id)
            });
        let (roster_generation, demo_fingerprint) = match &self.session.live {
            Some(session) => (Some(session.roster_generation), 0),
            None => (None, self.roster_fingerprint()),
        };
        VisibleChatsKey {
            roster_generation,
            demo_fingerprint,
            filter: self.chatlist.filter as u8,
            search: self.chatlist.search.clone(),
            label: self.panels.business.label_filter.clone(),
            label_members,
            chats_len: self.chatlist.chats.len(),
        }
    }
}

impl App {
    /// The roster fingerprint: an FNV fold over
    /// everything the filter reads (ids, titles, previews,
    /// senders, unread, kind, the pin/archive/favorite/lock
    /// state `ChatFilter::matches` decides on, timestamps).
    /// Byte folding is O(text) with no allocation. Demo mode
    /// only: live mode keys on the roster generation instead.
    pub(super) fn roster_fingerprint(&self) -> u64 {
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for b in bytes {
                fp ^= u64::from(*b);
                fp = fp.wrapping_mul(0x0100_0000_01b3);
            }
        };
        mix(self.chatlist.search.as_bytes());
        mix(&[self.chatlist.filter as u8]);
        if let Some(label_id) = &self.panels.business.label_filter {
            mix(label_id.as_bytes());
            mix(&label_members_fold(&self.panels.business.chat_labels, label_id).to_le_bytes());
        }
        mix(&self.chatlist.chats.len().to_le_bytes());
        for c in &self.chatlist.chats {
            mix(&c.id.to_le_bytes());
            mix(c.title.as_bytes());
            mix(c.preview.as_bytes());
            if let Some(s) = &c.preview_sender {
                mix(s.as_bytes());
            }
            mix(c.time.as_bytes());
            mix(&c.unread.to_le_bytes());
            mix(&[
                c.kind as u8,
                u8::from(c.pinned),
                u8::from(c.archived),
                u8::from(c.favorite),
                u8::from(c.locked),
            ]);
        }
        fp
    }
}

#[cfg(test)]
mod filter_row_tests {
    use super::{label_chat_counts, ChatFilter};
    use crate::state::{App, Screen};
    use eframe::egui;

    /// The demo dataset in the state a `--demo` launch
    /// builds (the starred panel tests' construction), with
    /// two labels synced in and tagged chats counted for
    /// both: "ITK" on one chat, "developer suko" on three.
    fn demo_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        let mut app = App::new(crate::state::Args::parse(), ctx);
        app.session.live = None;
        app.session.live_mode = false;
        app.shell.notice = None;
        let mut chats = core::model::demo_chats();
        for chat in &mut chats {
            chat.messages = core::model::demo_messages_for(chat.id);
            chat.sync_preview_from_last();
        }
        app.chatlist.chats = chats;
        app.panels.business.labels = vec![
            backend::LiveLabel {
                id: "l1".into(),
                name: "ITK".into(),
                color: 3,
                predefined_id: None,
            },
            backend::LiveLabel {
                id: "l2".into(),
                name: "developer suko".into(),
                color: 5,
                predefined_id: None,
            },
        ];
        let tag = |app: &mut App, jid: &str, label: &str| {
            app.panels
                .business
                .chat_labels
                .entry(jid.to_owned())
                .or_default()
                .insert(label.to_owned());
        };
        tag(&mut app, "62001@s.whatsapp.net", "l1");
        tag(&mut app, "62002@s.whatsapp.net", "l2");
        tag(&mut app, "62003@s.whatsapp.net", "l2");
        tag(&mut app, "62004@s.whatsapp.net", "l2");
        app
    }

    fn run(
        app: &mut App,
        ctx: &egui::Context,
        frame: &mut u32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        *frame += 1;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1180.0, 760.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(*frame) * 0.05),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique("filter_row_test_root"),
                egui::UiBuilder::new().max_rect(screen),
            );
            app.draw_chat_list(&mut root);
        });
        out.textures_delta.clear();
        out
    }

    /// Runs `n` frames and returns the last output: the
    /// settle pass for surfaces that need a layout frame
    /// or two before their real content paints.
    fn settle(app: &mut App, ctx: &egui::Context, frame: &mut u32, n: usize) -> egui::FullOutput {
        let mut out = run(app, ctx, frame, Vec::new());
        for _ in 1..n {
            out = run(app, ctx, frame, Vec::new());
        }
        out
    }

    fn texts(out: &egui::FullOutput) -> Vec<String> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(galley) => Some(galley.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    fn text_rect(out: &egui::FullOutput, needle: &str) -> Option<egui::Rect> {
        out.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(galley) if galley.galley.job.text.contains(needle) => {
                Some(clipped.shape.visual_bounding_rect())
            }
            _ => None,
        })
    }

    fn click(app: &mut App, ctx: &egui::Context, frame: &mut u32, pos: egui::Pos2) {
        run(app, ctx, frame, vec![egui::Event::PointerMoved(pos)]);
        let button = |pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(app, ctx, frame, vec![button(true)]);
        run(app, ctx, frame, vec![button(false)]);
    }

    #[test]
    fn label_chat_counts_fold_the_tag_map() {
        let mut map: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        map.entry("a@x".into()).or_default().insert("l1".into());
        map.entry("b@x".into()).or_default().insert("l1".into());
        map.entry("b@x".into()).or_default().insert("l2".into());
        let counts = label_chat_counts(&map);
        assert_eq!(counts.get("l1"), Some(&2));
        assert_eq!(counts.get("l2"), Some(&1));
        assert_eq!(counts.get("l3"), None);
    }

    /// Every counted chip paints its live count, Favorites
    /// included: the regression test for the row the owner
    /// flagged, where Favorites painted bare while the
    /// native row counts it.
    #[test]
    fn chips_paint_their_live_counts_including_favorites() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let counts = super::roster_counts(&app.chatlist.chats);
        assert!(counts.unread > 0 && counts.favorites > 0 && counts.groups > 0);
        let mut frame = 0;
        let out = settle(&mut app, &ctx, &mut frame, 4);
        let painted = texts(&out);
        let has = |needle: &str| painted.iter().any(|text| text.contains(needle));
        for (key, count) in [
            ("chats.filter_unread", counts.unread),
            ("chats.filter_favorites", counts.favorites),
            ("chats.filter_groups", counts.groups),
        ] {
            let expected =
                format!("{} {}", crate::i18n::t(key), core::filter::format_count(count as u64));
            assert!(has(&expected), "the chip paints {expected:?}: {painted:?}");
        }
        assert!(has("All"), "the All chip paints: {painted:?}");
    }

    /// The chevron is pressable and its dropdown is real:
    /// it opens with the synced labels and their counts, a
    /// label pick lands in the label filter, and the
    /// new-label door opens the editor on the Labels panel.
    #[test]
    fn chevron_opens_the_labels_dropdown_and_the_picks_land() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let mut frame = 0;
        let out = settle(&mut app, &ctx, &mut frame, 4);
        let chevron = text_rect(&out, "\u{e5cf}").expect("the chevron glyph paints");
        click(&mut app, &ctx, &mut frame, chevron.center());
        let out = settle(&mut app, &ctx, &mut frame, 2);
        let painted = texts(&out);
        let has = |needle: &str| painted.iter().any(|text| text.contains(needle));
        assert!(has("ITK"), "the dropdown lists ITK: {painted:?}");
        assert!(has("developer suko"), "the dropdown lists developer suko: {painted:?}");
        assert!(has("New label"), "the dropdown carries the new-label door: {painted:?}");

        let itk = text_rect(&out, "ITK").expect("the ITK row paints");
        click(&mut app, &ctx, &mut frame, itk.center());
        run(&mut app, &ctx, &mut frame, Vec::new());
        assert_eq!(app.panels.business.label_filter.as_deref(), Some("l1"));
        assert_eq!(app.chatlist.filter, ChatFilter::All);

        let out = settle(&mut app, &ctx, &mut frame, 2);
        let chevron = text_rect(&out, "\u{e5cf}").expect("the chevron still paints");
        click(&mut app, &ctx, &mut frame, chevron.center());
        let out = settle(&mut app, &ctx, &mut frame, 2);
        let new_label = text_rect(&out, "New label").expect("the new-label row paints");
        click(&mut app, &ctx, &mut frame, new_label.center());
        run(&mut app, &ctx, &mut frame, Vec::new());
        assert!(app.panels.business.label_editor.is_some(), "the editor opens");
        assert!(app.shell.screen == Screen::Labels, "the Labels panel opens");
    }
}
