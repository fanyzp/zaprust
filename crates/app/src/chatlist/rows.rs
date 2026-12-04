use super::*;
use crate::state::App;
use crate::theme::rgb;
use core::model::{Chat, ChatKind};
use core::theme::Tokens;
use eframe::egui::{self, FontId, Pos2, Sense};

/// Whether the window is currently visible for rendering:
/// not minimized and not fully occluded, per the viewport
/// signals egui reports. An unknown answer (platforms that do
/// not report occlusion) counts as visible: the sync row's
/// periodic repaint wakes exist to keep timed state honest,
/// and only a positive not-visible report may stop them. When
/// the window comes back, the next frame (raised by the OS
/// focus/expose path or any backend event) resumes the ticks
/// where they left off; nothing about the row's state depends
/// on the ticks having run while hidden.
pub(crate) fn window_visible(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().visible()) != Some(false)
}

/// What a chat-row context-menu pick asks for. The menu
/// closure only records the pick; the list applies it after
/// rendering, once the borrow of the chat list the rows were
/// drawn from has been released.
#[derive(Clone, Copy)]
pub(super) enum RowPick {
    /// Set the chat's archived state.
    SetArchived(bool),
    /// Set the chat's locked state.
    SetLocked(bool),
    /// Set the chat's favorite state.
    SetFavorite(bool),
    /// Set the chat's pinned state.
    SetPinned(bool),
    /// Set the chat's muted state (an indefinite mute, the
    /// row menu's one-step form of the header menu's choice).
    SetMuted(bool),
    /// Mark the chat as unread (section 24).
    MarkUnread,
    /// Mark the chat as read (section 24): the state inverse
    /// of [`RowPick::MarkUnread`], offered while the chat
    /// stands unread.
    MarkRead,
    /// Open the clear-chat confirmation for the chat.
    ClearChat,
    /// Open the delete-chat confirmation for the chat.
    DeleteChat,
    /// Open the label checklist for the chat.
    LabelPicker,
}

pub(crate) fn chat_preview_line(chat: &Chat) -> String {
    match (&chat.preview_sender, chat.kind) {
        (Some(s), ChatKind::Group) => format!("{s}: {}", chat.preview),
        _ => chat.preview.clone(),
    }
}

/// Whether a chat's preview text says anything beyond the
/// media label that stands beside it: a captioned photo's
/// preview is its caption (it adds), an uncaptioned photo's
/// preview is the bare word "Photo" (it adds nothing, and
/// painting both produced the duplicated "Photo Photo").
pub(super) fn preview_adds_beyond_label(preview: &str, label: &str) -> bool {
    !(preview.is_empty() || preview == label || label.starts_with(preview))
}

/// The full preview segment a chat row paints, media label
/// included: the media word appears exactly once. When the
/// preview adds a caption, the label leads it as before; when
/// it does not, the composed line is the sender prefix (for
/// groups) plus the label, whose form also carries what the
/// bare preview lacks (a voice note's duration).
pub(crate) fn chat_preview_display(chat: &Chat) -> String {
    let line = chat_preview_line(chat);
    let Some(media) = chat.preview_media else { return line };
    let label = media.label();
    if preview_adds_beyond_label(&chat.preview, &label) {
        format!("{label} {line}")
    } else {
        match (&chat.preview_sender, chat.kind) {
            (Some(s), ChatKind::Group) => format!("{s}: {label}"),
            _ => label.to_owned(),
        }
    }
}

/// The preview sender a group row keeps when its preview is
/// recomputed from the surviving message's sender label (the
/// app-side refresh after a removal or an edit): the backend
/// composes the row's sender with the "~" push-name prefix
/// for a non-contact sender, and the survivor's bare label
/// does not carry that provenance, so a recompute that took
/// the label as-is would silently drop the marker. The
/// marker is identity-bound, not label-bound: it stands
/// only when the survivor's sender JID is the very JID the
/// row's composed sender was built from (the preview source
/// memo's JID leg), and then it is recomposed over the
/// survivor's current label, so a push-name change moves
/// the name and keeps the marker. Any other survivor (a
/// different sender whose label happens to match, or a
/// sender whose JID is unknown on either side) takes its
/// own label as-is: the marker never transfers on a label
/// collision, and it is never kept on a guess.
pub(crate) fn preview_sender_for_label(
    current: Option<&str>,
    current_sender: Option<&str>,
    label: Option<String>,
    survivor_sender: Option<&str>,
) -> Option<String> {
    let label = label?;
    match current {
        Some(old)
            if old.starts_with('~')
                && current_sender.is_some()
                && current_sender == survivor_sender =>
        {
            Some(format!("~{label}"))
        }
        _ => Some(label),
    }
}

/// Minimum width of a chat row's context menu.
pub(super) const ROW_MENU_MIN_W: f32 = 170.0;

/// A transient state that takes over a chat row's snippet
/// slot: someone typing in the chat, or a saved composer
/// draft. The state REPLACES the snippet in the same slot (the
/// WhatsApp convention); the row's geometry never changes and
/// there is never a third line.
#[derive(Clone)]
pub(crate) enum RowState {
    /// Green typing line; groups name the typist when known.
    Typing(Option<String>),
    /// Accent "Draft: " prefix plus the draft text.
    Draft(String),
}

impl App {
    /// The row state for one chat, from real app state: the
    /// live layer's typing instants (fresh for a few seconds),
    /// the demo layer's named typing, and the per-chat parked
    /// composer drafts (the open chat's draft is the live one).
    pub(crate) fn row_state_for(&self, chat: &Chat) -> Option<RowState> {
        if self.session.live_mode {
            if self.session.live_typing.get(&chat.id).is_some_and(|at| at.elapsed().as_secs() < 6) {
                return Some(RowState::Typing(None));
            }
        } else if let Some(name) = self.session.typing_names.get(&chat.id) {
            return Some(RowState::Typing(Some(name.clone())));
        } else if chat.subtitle == "typing…" {
            // Demo data records a typing contact in the subtitle
            // (the model's typing exception, where the preview is
            // the typing label instead of the last message). The
            // row takes the typing state like any other typing
            // chat, so the localized typing line replaces the
            // snippet and no delivery ticks paint beside it: a
            // receipt glyph has no meaning next to a typing state.
            return Some(RowState::Typing(None));
        }
        if chat.id == self.chatlist.selected_chat {
            if !self.conversation.composer.draft.trim().is_empty() {
                return Some(RowState::Draft(self.conversation.composer.draft.clone()));
            }
        } else if let Some(d) = self.conversation.composer.chat_drafts.get(&chat.id) {
            if !d.trim().is_empty() {
                return Some(RowState::Draft(d.clone()));
            }
        }
        None
    }
}

/// The account address inside a JID, without any device
/// part: `user:device@server` becomes `user@server`, and a
/// JID carrying no device part is returned unchanged. The
/// device part names one linked device of an account, not
/// the account itself, so two forms differing only there
/// address the same account.
pub(crate) fn strip_device_part(jid: &str) -> std::borrow::Cow<'_, str> {
    let Some((user, server)) = jid.split_once('@') else {
        return std::borrow::Cow::Borrowed(jid);
    };
    let Some((account, _device)) = user.split_once(':') else {
        return std::borrow::Cow::Borrowed(jid);
    };
    std::borrow::Cow::Owned(format!("{account}@{server}"))
}

/// Whether `chat` is the account's own self chat: the
/// direct chat addressed to the account itself.
/// Identification is by account address wherever the session
/// knows the account's own addresses: the backend reports
/// the own phone-number JID and LID on its own-profile
/// read-back, so a chat addressed under either form matches,
/// and a contact saved under the account's own name never
/// does. Matching is by account address and tolerates a
/// device part on either side, because the own profile
/// reports the LID without one while a roster self chat can
/// be keyed with one. Only when no own address is known at
/// all (a read-back has not landed yet, or it carried none)
/// does the match fall back to the one signal the roster
/// itself carries: the self chat is the direct chat whose
/// resolved title is the account's own name (the name the
/// backend resolved for that chat is the account's push
/// name, exactly as it is for the account surfaces). With
/// no own address and no own name known, nothing matches:
/// the rule never guesses.
pub(crate) fn is_self_chat(
    chat: &Chat,
    own_jids: &[&str],
    chat_jid: Option<&str>,
    own_name: &str,
) -> bool {
    if chat.kind != ChatKind::Dm {
        return false;
    }
    if !own_jids.is_empty() {
        return chat_jid.is_some_and(|jid| {
            own_jids.contains(&jid)
                || own_jids.iter().any(|own| strip_device_part(own) == strip_device_part(jid))
        });
    }
    let own_name = own_name.trim();
    !own_name.is_empty() && chat.title.trim() == own_name
}

/// The self chat's display title: the account's own name plus
/// the localized suffix, or, when no own name is known, the
/// chat's current title (the own number) plus the suffix.
/// A pure formatting rule over the stored title: the chat's
/// own data is never renamed by it.
pub(crate) fn self_chat_title(title: &str, own_name: &str, suffix: &str) -> String {
    let own_name = own_name.trim();
    let base = if own_name.is_empty() { title } else { own_name };
    format!("{base} {suffix}")
}

impl App {
    /// The account's own display name, from the profile the
    /// app already holds: the live account read-back first
    /// (the truth the account menu and the profile editor
    /// show), then the editor's persisted value, which is the
    /// settings cache of that same read-back in live mode and
    /// the demo account's name in demo mode. No fetch is made
    /// for display purposes. Empty when nothing is known.
    pub(crate) fn own_display_name(&self) -> String {
        if let Some(account) = &self.panels.my_profile.account {
            if !account.name.trim().is_empty() {
                return account.name.trim().to_owned();
            }
        }
        if !self.panels.my_profile.name.trim().is_empty() {
            return self.panels.my_profile.name.trim().to_owned();
        }
        // Demo mode has no read-back and no persisted name yet:
        // the demo dataset's own account is the identity, so the
        // account surfaces still have a self to show.
        if self.demo_account().is_some() {
            return core::model::demo_account().name.to_owned();
        }
        String::new()
    }
}

impl App {
    /// Whether this app is the plain demo world (no live
    /// session, not in live mode): the only world the demo
    /// dataset's own account (see [`core::model::demo_account`])
    /// may stand in for the signed-in identity in.
    fn demo_account(&self) -> Option<core::model::DemoAccount> {
        if !self.session.live_mode && self.session.live.is_none() {
            Some(core::model::demo_account())
        } else {
            None
        }
    }
}

impl App {
    /// The account's own @username, for the surfaces that show
    /// the native "@username (You)" self form. The backend
    /// model carries no username anywhere today: `OwnProfile`
    /// and the app's `AccountProfile` hold name, JID, LID,
    /// About and photo only, and a saved contact is name and
    /// JIDs only, so in live mode there is no username to wire
    /// and this stays empty (the name form stands there). Demo
    /// mode answers from the demo account's seed.
    pub(crate) fn own_username(&self) -> String {
        if let Some(demo) = self.demo_account() {
            return demo.username.to_owned();
        }
        String::new()
    }
}

impl App {
    /// Every address form the account itself can be addressed
    /// under: the phone-number JID first, then the LID, both
    /// from the adopted own-profile read-back. A self chat can
    /// sit under either form, so [`is_self_chat`] matches
    /// against the whole set. Before any read-back lands, a
    /// test-mode session uses the fake backend's published
    /// constants; a real session knows nothing yet and the set
    /// is empty.
    pub(crate) fn own_jids(&self) -> Vec<String> {
        let mut jids = Vec::new();
        if let Some(account) = &self.panels.my_profile.account {
            for candidate in [&account.jid, &account.lid] {
                let candidate = candidate.trim();
                if !candidate.is_empty() {
                    jids.push(candidate.to_owned());
                }
            }
        }
        if jids.is_empty() {
            if let Some(session) = &self.session.live {
                if session.fake {
                    jids.push(backend::fake::FAKE_OWN_JID.to_owned());
                    jids.push(backend::fake::FAKE_OWN_LID.to_owned());
                }
            }
        }
        if jids.is_empty() {
            if let Some(demo) = self.demo_account() {
                jids.push(demo.jid.to_owned());
                jids.push(demo.lid.to_owned());
            }
        }
        jids
    }
}

impl App {
    /// The title a surface should show for `chat`: the self
    /// chat's "<own name> (You)" form for the account's own
    /// chat, the stored title for every other chat. This is
    /// the one resolution point the chat list row, the
    /// conversation header, the global search results and the
    /// forward picker all share, so the self chat reads the
    /// same everywhere and no surface renames the stored data.
    pub(crate) fn display_chat_title(&self, chat: &Chat) -> String {
        let own_name = self.own_display_name();
        let own_jids = self.own_jids();
        let own_jids: Vec<&str> = own_jids.iter().map(String::as_str).collect();
        let chat_jid =
            self.session.live.as_ref().and_then(|s| s.jids.get(&chat.id)).map(String::as_str);
        if is_self_chat(chat, &own_jids, chat_jid, &own_name) {
            self_chat_title(&chat.title, &own_name, &crate::i18n::t("chat.you_suffix"))
        } else {
            chat.title.clone()
        }
    }
}

impl App {
    /// Whether this chat is the signed-in account's own chat,
    /// under the same matching [`display_chat_title`] uses: the
    /// surfaces that paint its avatar need it, because the own
    /// chat wears the own account's neutral gray default avatar
    /// rather than a contact tint pair.
    pub(crate) fn is_own_chat(&self, chat: &Chat) -> bool {
        let own_name = self.own_display_name();
        let own_jids = self.own_jids();
        let own_jids: Vec<&str> = own_jids.iter().map(String::as_str).collect();
        let chat_jid =
            self.session.live.as_ref().and_then(|s| s.jids.get(&chat.id)).map(String::as_str);
        is_self_chat(chat, &own_jids, chat_jid, &own_name)
    }
}

/// Whether a chat's row carries the community parent line:
/// a group chat with a non-empty community tag. The row
/// painter and the chat list's per-row height table both
/// read this one condition, so a row's painted lines and its
/// allocated height cannot disagree.
pub(crate) fn chat_has_parent_line(chat: &Chat) -> bool {
    chat.kind == ChatKind::Group
        && chat.community.as_deref().is_some_and(|name| !name.trim().is_empty())
}

/// The y offset of the line the unread and mention badges
/// sit on: the title line on a parent-line row (the native
/// three-line arrangement), the snippet line otherwise.
pub(crate) fn badge_line_dy(has_parent: bool) -> f32 {
    if has_parent {
        PARENT_TITLE_DY
    } else {
        SNIPPET_DY
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn chat_row(
    ui: &mut egui::Ui,
    chat: &Chat,
    title: &str,
    selected: bool,
    t: Tokens,
    row_state: Option<RowState>,
    avatar_icon: Option<crate::icons::Icon>,
    photo: Option<egui::TextureId>,
    own_account: bool,
    tags: &[crate::labels::ChatTag],
    parent_line: bool,
    community_avatar: Option<(u8, Option<egui::TextureId>)>,
) -> egui::Response {
    // The community parent line: a group that belongs to a
    // community carries the community's name as a line above
    // its own name and the composite community avatar (the
    // native chat list's construction; see
    // `paint_community_composite`). Callers inside the
    // community home pass `parent_line` false: the parent is
    // the page itself there. A parent-line row stands taller
    // than the shared row (PARENT_ROW_H, the measured native
    // three-line pitch) with its three lines on the
    // parent-line slots; the chat list's height table reads
    // the same condition through `chat_has_parent_line`, so
    // the two cannot disagree about a row's height.
    let parent =
        if parent_line && chat_has_parent_line(chat) { chat.community.as_deref() } else { None };
    let (parent_dy, title_dy, snippet_dy) = if parent.is_some() {
        (PARENT_LINE_DY, PARENT_TITLE_DY, PARENT_SNIPPET_DY)
    } else {
        (0.0, TITLE_DY, SNIPPET_DY)
    };
    let row_h = if parent.is_some() { PARENT_ROW_H } else { ROW_H };
    // The row itself is the shared list-row component: it
    // owns the allocation and the one opaque step wash
    // (hover the hover step, selected the pressed step), so
    // this row can no longer drift from the other panels'
    // rows. The content below paints into its slots.
    let row =
        crate::widgets::list_row(ui, t, ("chat_row", chat.id), row_h, selected, Sense::click());
    let rect = row.rect;
    let response = &row.response;
    let painter = ui.painter();
    let center = row.avatar_center();
    // A whisper of avatar growth while the row is hovered (about
    // 1 px of radius, eased as a scalar), so rows feel tactile
    // without anything else in the row moving.
    let lift = crate::anim::scalar(
        ui,
        ("chat_row_lift", chat.id),
        if response.hovered() { 1.0 } else { 0.0 },
        0.15,
    );
    if let Some(icon) = avatar_icon {
        // Avatar override (the community announcement row): a
        // seed-colored disc with the given icon instead of the
        // chat's own avatar.
        let disc = crate::widgets::avatar_color(chat.avatar_seed);
        painter.circle_filled(center, AVATAR_R + 1.0 * lift, disc);
        crate::icons::draw(
            painter,
            icon,
            center,
            (AVATAR_R + 1.0 * lift) * 1.15,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 235),
            disc,
        );
    } else if let (Some(_), Some((community_seed, community_photo))) = (parent, community_avatar) {
        // The community composite avatar: the community's own
        // avatar as a large rounded square behind at the top
        // left, the group's own avatar as a smaller circle
        // overlapping it at the bottom right (see
        // `paint_community_composite` for the measured
        // construction and the community entity inputs it
        // paints from).
        crate::widgets::paint_community_composite(
            ui,
            center,
            AVATAR_R + 1.0 * lift,
            chat,
            photo,
            community_seed,
            community_photo,
            row.surface,
        );
    } else if own_account {
        crate::widgets::paint_chat_avatar_photo_own(
            painter,
            center,
            AVATAR_R + 1.0 * lift,
            chat,
            photo,
        );
    } else {
        crate::widgets::paint_chat_avatar_photo(
            painter,
            center,
            AVATAR_R + 1.0 * lift,
            chat,
            photo,
        );
    }
    // Title line: the timestamp is measured first and the title
    // is handed exactly the width that remains (minus the badges
    // that follow it), so the two can never collide however
    // narrow the panel gets. On a parent-line row the timestamp
    // sits on the parent line instead and the unread badge
    // stack moves up to the title line (the native arrangement,
    // measured on image-5632bfe4: on three-line rows the time
    // shares the parent line and the badge sits on the title
    // line; on two-line rows the badge stays on the snippet
    // line), so the title budget gives up the badge stack's
    // width there instead of the timestamp's. The name keeps
    // one weight, read or unread (WhatsApp's rule): unread is
    // carried by the timestamp's colour and the count badge.
    let text_left = rect.left() + TEXT_X;
    let time_font = FontId::proportional(12.0);
    let time_w = ui.ctx().fonts_mut(|f| {
        f.layout_no_wrap(chat.time.clone(), time_font.clone(), rgb(t.text_faint)).size().x
    });
    let badges_w =
        (if chat.verified { 20.0 } else { 0.0 }) + (if chat.meta_ai { 28.0 } else { 0.0 });
    // The badge stack's width on the line it sits on: the
    // mention badge's reserve plus the unread count's.
    let stack_w = (if chat.mentions > 0 { 50.0 } else { 0.0 })
        + if chat.unread > 0 {
            let count_label = core::filter::format_count(u64::from(chat.unread));
            crate::widgets::badge_size(ui, &count_label, 1.0).x + 6.0
        } else {
            0.0
        };
    let title_font = crate::theme::medium(17.0);
    let title_budget = if parent.is_some() {
        (rect.right() - 6.0 - stack_w - badges_w - text_left).max(0.0)
    } else {
        (rect.right() - 6.0 - time_w - 8.0 - badges_w - text_left).max(0.0)
    };
    // The line the timestamp (and the muted bell beside it)
    // sits on: the parent line on a parent-line row, the
    // title line on every other row.
    let time_dy = if parent.is_some() { parent_dy } else { title_dy };
    // The line the unread and mention badges sit on: the
    // title line on a parent-line row, the snippet line on
    // every other row.
    let badge_dy = badge_line_dy(parent.is_some());
    debug_assert_eq!(badge_dy, if parent.is_some() { title_dy } else { snippet_dy });
    // The title text is the caller's resolved display title
    // (the self chat's "(You)" form in the chat list); the
    // avatar above still paints from the stored chat, so a
    // display rule never changes a row's avatar.
    let title = core::bidi::display(&crate::widgets::ellipsize(
        ui,
        title,
        title_font.clone(),
        title_budget,
    ));
    let title_rect = painter.text(
        Pos2::new(text_left, rect.top() + title_dy),
        egui::Align2::LEFT_CENTER,
        title,
        title_font,
        rgb(t.text_primary),
    );
    let mut badge_x = title_rect.right() + 6.0;
    if chat.verified {
        crate::widgets::verified_badge(
            painter,
            Pos2::new(badge_x + 7.0, title_rect.center().y),
            7.0,
            t,
        );
        badge_x += 20.0;
    }
    if chat.meta_ai {
        crate::widgets::ai_chip(painter, Pos2::new(badge_x, title_rect.center().y), t);
    }
    // Muted chats carry a small bell-off beside the time, the
    // reference wireframe's way of saying "notifications silenced"
    // without relying on the badge's grey variant alone.
    let time_right = if chat.muted {
        crate::icons::draw(
            painter,
            crate::icons::Icon::BellOff,
            Pos2::new(rect.right() - 11.0, rect.top() + time_dy),
            crate::icons::SIZE_ROW,
            rgb(t.text_faint),
            rgb(t.bg_panel),
        );
        rect.right() - 22.0
    } else {
        rect.right() - 6.0
    };
    painter.text(
        Pos2::new(time_right, rect.top() + time_dy),
        egui::Align2::RIGHT_CENTER,
        &chat.time,
        time_font,
        if chat.unread > 0 && !chat.muted { rgb(t.accent) } else { rgb(t.text_faint) },
    );
    if let Some(name) = parent {
        // The parent line itself: the community's name at the
        // preview text size (14, the size the native parent
        // line measures against the snippet under it),
        // secondary, ellipsized to the width left of the
        // timestamp that shares its line.
        let shown = core::bidi::display(&crate::widgets::ellipsize(
            ui,
            name,
            FontId::proportional(14.0),
            (time_right - 8.0 - text_left).max(0.0),
        ));
        painter.text(
            Pos2::new(text_left, rect.top() + parent_dy),
            egui::Align2::LEFT_CENTER,
            shown,
            FontId::proportional(14.0),
            rgb(t.text_secondary),
        );
    }
    // Snippet line, with the anatomy real chat lists carry:
    // delivery ticks (or the sending clock) when the last
    // message is ours, then a media label for a non-text last
    // message, then the text itself. The line's right edge is
    // set by whichever meta sits there (mention badge, unread
    // badge), and the text is ellipsized to whatever width is
    // left after the prefix, measured, never counted. On a
    // parent-line row the badge stack sits on the title line,
    // so the snippet keeps the full width there.
    let snippet_font = FontId::proportional(14.0);
    let line_y = rect.top() + snippet_dy;
    let badge_y = rect.top() + badge_dy;
    let mut right_limit = rect.right() - 6.0;
    if parent.is_none() && chat.mentions > 0 {
        right_limit = right_limit.min(rect.right() - 56.0);
    }
    if parent.is_none() && chat.unread > 0 {
        let count_label = core::filter::format_count(u64::from(chat.unread));
        let count_w = crate::widgets::badge_size(ui, &count_label, 1.0).x;
        right_limit = right_limit.min(rect.right() - 6.0 - count_w - 6.0);
    }
    // A transient row state replaces the snippet outright:
    // typing and draft lines carry no ticks or media labels.
    match &row_state {
        Some(RowState::Typing(name)) => {
            let label = match (name, chat.kind) {
                (Some(n), ChatKind::Group) => crate::i18n::tf("chats.typing_named", "name", n),
                _ => crate::i18n::t("chats.typing"),
            };
            let label = crate::widgets::ellipsize(
                ui,
                &label,
                snippet_font.clone(),
                right_limit - text_left,
            );
            painter.text(
                Pos2::new(text_left, line_y),
                egui::Align2::LEFT_CENTER,
                label,
                snippet_font.clone(),
                rgb(t.accent),
            );
        }
        Some(RowState::Draft(draft)) => {
            let prefix = crate::i18n::t("chats.draft");
            let prefix_w = ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap(prefix.clone(), crate::theme::semibold(14.0), rgb(t.accent))
                    .size()
                    .x
            });
            painter.text(
                Pos2::new(text_left, line_y),
                egui::Align2::LEFT_CENTER,
                prefix,
                crate::theme::semibold(14.0),
                rgb(t.accent),
            );
            let body = core::bidi::display(&crate::widgets::ellipsize(
                ui,
                draft,
                snippet_font.clone(),
                right_limit - text_left - prefix_w - 6.0,
            ));
            if !body.is_empty() {
                painter.text(
                    Pos2::new(text_left + prefix_w + 6.0, line_y),
                    egui::Align2::LEFT_CENTER,
                    body,
                    snippet_font.clone(),
                    rgb(t.text_secondary),
                );
            }
        }
        None => {}
    }
    let mut x = text_left;
    if row_state.is_none() && chat.preview_mine {
        match chat.preview_delivery {
            Some(core::model::Delivery::Sending) => {
                crate::bubble::paint_clock(painter, Pos2::new(x + 5.0, line_y), rgb(t.text_faint));
                x += 15.0;
            }
            Some(delivery) => {
                let ticks = crate::bubble::tick_count(Some(delivery));
                if ticks > 0 {
                    let color = if delivery == core::model::Delivery::Read {
                        rgb(t.tick_read)
                    } else {
                        rgb(t.text_faint)
                    };
                    crate::bubble::paint_ticks(painter, x, line_y - 3.0, ticks, color);
                    // The advance is the bubble's own tick span
                    // plus the trailing gap, so the preview text
                    // starts clear of the glyphs the ticks paint.
                    x += crate::bubble::tick_span(ticks) + 5.0;
                }
            }
            None => {}
        }
    }
    // Label tags lead the snippet line (up to two, in name
    // order): small chips in the label's own color, ahead of
    // the preview text, which ellipsizes into what is left.
    if row_state.is_none() {
        for tag in tags.iter() {
            if x + 60.0 > right_limit {
                break;
            }
            x = crate::labels::paint_label_tag(painter, ui, x, line_y, tag, t) + 6.0;
        }
    }
    // The preview segment is composed whole (label included,
    // the media word exactly once) and painted in one run.
    let preview = chat_preview_display(chat);
    let preview = core::bidi::display(&crate::widgets::ellipsize(
        ui,
        &preview,
        snippet_font.clone(),
        right_limit - x,
    ));
    if row_state.is_none() && !preview.is_empty() {
        painter.text(
            Pos2::new(x, line_y),
            egui::Align2::LEFT_CENTER,
            preview,
            snippet_font,
            rgb(t.text_secondary),
        );
    }
    // The unread badge's width, kept for the pin indicator
    // below, which steps left past it.
    let mut unread_w = 0.0;
    if chat.unread > 0 {
        // The unread badge, painted by the shared badge
        // component, with a short pop (scale to about 1.3 and
        // back over 300 ms) on the frame the count changes, so
        // a new message arriving in a closed chat visibly
        // lands. Muted chats wear the component's grey variant:
        // the count is still there, it just does not shout in
        // the accent.
        let scale = crate::anim::pop_scale(ui, ("unread_badge", chat.id), chat.unread);
        let label = core::filter::format_count(u64::from(chat.unread));
        let size = crate::widgets::badge_size(ui, &label, scale);
        unread_w = size.x;
        let center = Pos2::new(rect.right() - 6.0 - size.x / 2.0, badge_y);
        crate::widgets::paint_badge(painter, center, &label, size, t, chat.muted, scale);
    }
    if chat.mentions > 0 {
        // The mention badge beside it, the badge component's
        // circle form at the same diameter.
        let mcenter = Pos2::new(rect.right() - 40.0, badge_y);
        crate::widgets::paint_mention_badge(painter, mcenter, t);
    }
    if chat.pinned {
        // The pin indicator: a small pin in the faint token at
        // the snippet line's right end, stepped left past
        // whichever badges share its line. The pinned state
        // had no visible sign in the list before this: the row
        // moved to the top, but nothing on it said why. On a
        // parent-line row the badges sit on the title line, so
        // the pin keeps the snippet line's right end.
        let mut pin_right = rect.right() - 6.0;
        if parent.is_none() && chat.unread > 0 {
            pin_right -= unread_w + 6.0;
        }
        if parent.is_none() && chat.mentions > 0 {
            pin_right -= 50.0;
        }
        crate::icons::draw(
            painter,
            crate::icons::Icon::Pin,
            Pos2::new(pin_right - 6.0, line_y),
            crate::icons::SIZE_BADGE,
            rgb(t.text_faint),
            rgb(t.bg_panel),
        );
    }
    row.response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod badge_line_tests {
    use super::badge_line_dy;
    use crate::widgets::{PARENT_TITLE_DY, SNIPPET_DY};

    #[test]
    fn badge_line_rises_to_title_on_parent_rows() {
        assert_eq!(badge_line_dy(true), PARENT_TITLE_DY);
        assert_eq!(badge_line_dy(false), SNIPPET_DY);
    }
}

#[cfg(test)]
mod preview_sender_tests {
    use super::preview_sender_for_label;

    #[test]
    fn refresh_keeps_the_tilde_form_of_the_same_label() {
        // The survivor's sender JID is the JID the composed
        // preview sender was built from: its bare label must
        // not strip the "~" the backend asserted for it. If
        // the reconciliation dropped the marker, this fails.
        assert_eq!(
            preview_sender_for_label(
                Some("~Dani Joest"),
                Some("628111@s.whatsapp.net"),
                Some("Dani Joest".to_owned()),
                Some("628111@s.whatsapp.net"),
            ),
            Some("~Dani Joest".to_owned())
        );
    }

    #[test]
    fn refresh_does_not_transfer_the_tilde_to_a_saved_contact_with_the_same_label() {
        // The removed preview sender is a non-contact whose
        // push name is "En" ("~En"); the survivor is a
        // DIFFERENT sender, a saved contact whose saved name
        // is also "En". Names are not unique, so the label
        // match proves nothing: the marker must not transfer,
        // or a saved contact would render with "~", the exact
        // opposite of the rule. The string-equality helper
        // this replaces returned "~En" here.
        assert_eq!(
            preview_sender_for_label(
                Some("~En"),
                Some("628222@s.whatsapp.net"),
                Some("En".to_owned()),
                Some("628333@s.whatsapp.net"),
            ),
            Some("En".to_owned())
        );
    }

    #[test]
    fn refresh_does_not_transfer_the_tilde_to_another_non_contact_with_the_same_label() {
        // The survivor is another non-contact whose push name
        // is also "En", under a different JID. Its own
        // composed form is for the backend to assert from its
        // own provenance; the refresh has only its bare label
        // and must take that as-is, never inherit the removed
        // sender's composed "~En" string on a label collision.
        // The string-equality helper returned "~En" here.
        assert_eq!(
            preview_sender_for_label(
                Some("~En"),
                Some("628222@s.whatsapp.net"),
                Some("En".to_owned()),
                Some("628444@s.whatsapp.net"),
            ),
            Some("En".to_owned())
        );
    }

    #[test]
    fn refresh_keeps_the_tilde_for_the_same_sender_after_a_push_name_change() {
        // Same sender JID, changed push name: the removed
        // message carried the newer name ("~Dani J"), the
        // survivor carries the older label ("Dani Joest").
        // The marker follows the sender, the name follows the
        // survivor's current label: the composed form is
        // recomposed, not preserved as the old string and not
        // dropped. The string-equality helper dropped the
        // marker here (exact match failed).
        assert_eq!(
            preview_sender_for_label(
                Some("~Dani J"),
                Some("628111@s.whatsapp.net"),
                Some("Dani Joest".to_owned()),
                Some("628111@s.whatsapp.net"),
            ),
            Some("~Dani Joest".to_owned())
        );
    }

    #[test]
    fn refresh_takes_a_new_survivors_label_as_is() {
        // A different survivor (a saved contact, or another
        // sender entirely) replaces the sender wholesale:
        // the old row's marker never transfers to a label it
        // was not composed from.
        assert_eq!(
            preview_sender_for_label(
                Some("~Dani Joest"),
                Some("628111@s.whatsapp.net"),
                Some("Saved Sarah".to_owned()),
                Some("628555@s.whatsapp.net"),
            ),
            Some("Saved Sarah".to_owned())
        );
        assert_eq!(
            preview_sender_for_label(
                Some("~Dani Joest"),
                Some("628111@s.whatsapp.net"),
                Some("En".to_owned()),
                Some("628666@s.whatsapp.net"),
            ),
            Some("En".to_owned())
        );
        assert_eq!(
            preview_sender_for_label(
                None,
                None,
                Some("Dani Joest".to_owned()),
                Some("628111@s.whatsapp.net"),
            ),
            Some("Dani Joest".to_owned())
        );
    }

    #[test]
    fn preview_line_prefixes_only_group_rows() {
        // The composed sender (tilde form included) is a
        // group-row prefix: the row paints it verbatim for a
        // group and never prefixes a 1:1 row, even if a sender
        // value somehow sits on the chat. If the kind gate
        // moved, the 1:1 line would grow a prefix and fail.
        let mut chat = core::model::demo_announcement_chat();
        chat.preview = "see you at 7".to_owned();
        chat.preview_sender = Some("~Dani Joest".to_owned());
        assert_eq!(super::chat_preview_line(&chat), "~Dani Joest: see you at 7");
        chat.kind = core::model::ChatKind::Dm;
        assert_eq!(super::chat_preview_line(&chat), "see you at 7");
    }

    #[test]
    fn refresh_clears_the_sender_with_the_label() {
        // An own survivor (or no survivor label at all)
        // clears the prefix slot, marker included.
        assert_eq!(
            preview_sender_for_label(
                Some("~Dani Joest"),
                Some("628111@s.whatsapp.net"),
                None,
                Some("628111@s.whatsapp.net"),
            ),
            None
        );
    }
}
