//! Contact-only pieces of the info dock: the Search action
//! under the identity block and the "groups in common"
//! section. Both are native contact-info furniture the shared
//! dock builders in `super::dock` do not carry, because no
//! other profile kind has them.

use super::dock::{dock_separator, DOCK_LABEL_X};
use super::ProfileIntents;
use crate::icons::Icon;
use crate::theme::{rgb, SP_2, SP_SECTION, TEXT_BODY};
use crate::widgets::paint_chat_avatar_photo;
use core::model::{Chat, ChatKind};
use core::theme::Tokens;
use eframe::egui::{self, RichText};

/// One group the shown contact belongs to, resolved by the
/// panel from real membership data (see
/// [`demo_common_groups`] for the demo rule and the panel for
/// the live one). The chat rides along so the row paints the
/// group's own avatar through the shared widget.
pub(crate) struct CommonGroup {
    /// The group chat itself.
    pub chat: Chat,
    /// The community the group belongs to, when it has one:
    /// the small caption line above the group name.
    pub caption: Option<String>,
    /// The member-names line under the group name.
    pub members_line: String,
    /// The group's resolved avatar photo, when one is loaded.
    pub photo: Option<egui::TextureId>,
}

/// The circular Search action under a contact's identity
/// block: a magnifier in a light disc with its label under
/// it, the native action that opens in-chat search for this
/// conversation. The click lands in `intents.focus_search`.
pub(super) fn search_action_row(ui: &mut egui::Ui, t: Tokens, intents: &mut ProfileIntents) {
    ui.add_space(SP_2);
    ui.vertical_centered(|ui| {
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(64.0, 76.0), egui::Sense::click());
        let disc = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 26.0),
            egui::vec2(52.0, 52.0),
        );
        ui.painter().circle_filled(disc.center(), 26.0, rgb(t.bg_panel_alt));
        crate::icons::draw(
            ui.painter(),
            Icon::Search,
            disc.center(),
            22.0,
            rgb(t.text_primary),
            rgb(t.bg_panel_alt),
        );
        ui.painter().text(
            egui::pos2(rect.center().x, rect.bottom() - 6.0),
            egui::Align2::CENTER_CENTER,
            crate::i18n::t("profile.search"),
            egui::FontId::proportional(12.0),
            rgb(t.text_primary),
        );
        if resp.clicked() {
            intents.focus_search = true;
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    });
}

/// The "groups in common" section of the contact dock: the
/// section caption with the count, then one row per shared
/// group (avatar, optional community caption, group name,
/// member-names line). A click lands in `intents.open_chat`.
pub(super) fn common_groups_section(
    ui: &mut egui::Ui,
    t: Tokens,
    groups: &[CommonGroup],
    intents: &mut ProfileIntents,
) {
    if groups.is_empty() {
        return;
    }
    ui.add_space(SP_SECTION);
    ui.horizontal(|ui| {
        ui.add_space(DOCK_LABEL_X);
        ui.label(
            RichText::new(crate::i18n::tf(
                "profile.groups_in_common",
                "count",
                &groups.len().to_string(),
            ))
            .size(13.0)
            .color(rgb(t.text_secondary)),
        );
    });
    ui.add_space(SP_2);
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            dock_separator(ui, t);
        }
        if common_group_row(ui, t, group) {
            intents.open_chat = Some(group.chat.id);
        }
    }
}

/// One common-group row: the group's avatar disc at the
/// chat-row radius, then the caption / name / members text
/// stack. Returns whether the row was clicked.
fn common_group_row(ui: &mut egui::Ui, t: Tokens, group: &CommonGroup) -> bool {
    let width = ui.available_width();
    let height = if group.caption.is_some() { 62.0 } else { 54.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let base = super::dock::dock_card_fill(t);
    let hov = crate::anim::hover_factor(ui, ("common_group", group.chat.id), resp.hovered());
    let press = crate::anim::press_factor(
        ui,
        ("common_group", group.chat.id),
        resp.is_pointer_button_down_on(),
    );
    if press > 0.001 {
        let fill = core::theme::mix(base, core::theme::pressed_step(base), press);
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            rgb(fill),
        );
    } else if hov > 0.001 {
        let fill = core::theme::mix(base, core::theme::hover_step(base), hov);
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(crate::theme::RADIUS_SMALL),
            rgb(fill),
        );
    }
    let center = egui::pos2(rect.left() + 26.0, rect.center().y);
    paint_chat_avatar_photo(ui.painter(), center, 22.0, &group.chat, group.photo);
    let text_x = rect.left() + 58.0;
    let text_max = (rect.right() - text_x).max(0.0);
    let mut y = rect.top() + if group.caption.is_some() { 6.0 } else { 10.0 };
    if let Some(caption) = &group.caption {
        paint_truncated(
            ui,
            egui::pos2(text_x, y),
            caption,
            egui::FontId::proportional(11.0),
            t.text_faint,
            text_max,
        );
        y += 15.0;
    }
    paint_truncated(
        ui,
        egui::pos2(text_x, y),
        &group.chat.title,
        crate::theme::medium(TEXT_BODY),
        t.text_primary,
        text_max,
    );
    y += 21.0;
    paint_truncated(
        ui,
        egui::pos2(text_x, y),
        &group.members_line,
        egui::FontId::proportional(12.0),
        t.text_secondary,
        text_max,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Paints one line of text truncated to `max_w`, the way the
/// dock's own rows bound their labels.
fn paint_truncated(
    ui: &mut egui::Ui,
    pos: egui::Pos2,
    text: &str,
    font: egui::FontId,
    color: core::theme::Rgb,
    max_w: f32,
) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat { font_id: font, color: rgb(color), ..Default::default() },
    );
    job.wrap =
        egui::text::TextWrapping::from_wrap_mode_and_width(egui::TextWrapMode::Truncate, max_w);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos, galley, rgb(color));
}

/// The member names a demo group lists, parsed from its
/// subtitle the same way the group dock parses them for its
/// own member list: comma-split, trimmed, the "+N" remainder
/// marker excluded.
pub(super) fn demo_member_names(subtitle: &str) -> Vec<String> {
    if !subtitle.contains(',') || subtitle.contains("live") {
        return Vec::new();
    }
    subtitle
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('+'))
        .map(str::to_owned)
        .collect()
}

/// The demo rule for groups in common: a demo group's
/// subtitle lists its members by first name, so the contact
/// (matched on the first name of their display title) is a
/// member of every group whose list carries that name.
/// Returns (group id, group title, community, members line)
/// per shared group, in roster order. Live mode resolves
/// membership from fetched member rows instead (the panel
/// does), never from this name rule.
pub(super) fn demo_common_groups(
    chats: &[Chat],
    contact_first_name: &str,
) -> Vec<(u64, String, Option<String>, String)> {
    if contact_first_name.is_empty() {
        return Vec::new();
    }
    chats
        .iter()
        .filter(|c| c.kind == ChatKind::Group)
        .filter(|c| demo_member_names(&c.subtitle).iter().any(|n| n == contact_first_name))
        .map(|c| (c.id, c.title.clone(), c.community.clone(), c.subtitle.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{demo_common_groups, demo_member_names};
    use core::model::demo_chats;

    #[test]
    fn demo_member_names_parse_the_group_subtitle() {
        assert_eq!(
            demo_member_names("Sarah, Mike, Emma, David, +128"),
            vec!["Sarah", "Mike", "Emma", "David"]
        );
        assert!(demo_member_names("online").is_empty(), "a presence line is not a member list");
        assert!(demo_member_names("24.1K subscribers").is_empty());
    }

    #[test]
    fn demo_common_groups_match_on_the_first_name() {
        let chats = demo_chats();
        let sarah = demo_common_groups(&chats, "Sarah");
        let ids: Vec<u64> = sarah.iter().map(|g| g.0).collect();
        assert_eq!(ids, vec![1, 8, 12], "Sarah is in Lake House, Book Club and Family Trip");
        let mike = demo_common_groups(&chats, "Mike");
        assert_eq!(mike.iter().map(|g| g.0).collect::<Vec<_>>(), vec![1, 6, 12]);
        assert!(demo_common_groups(&chats, "Dexter").is_empty(), "Dexter is in no demo group");
        assert!(demo_common_groups(&chats, "").is_empty(), "an empty name matches nothing");
    }
}
