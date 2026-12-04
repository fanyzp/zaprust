//! Keyboard shortcuts: one static table is the single source
//! of truth for the handler here and for the Settings >
//! Keyboard shortcuts dialog, so what the dialog lists is
//! exactly what the app answers.
//!
//! The set mirrors the reference client's published set.
//! A native chord is listed and bound only where the action
//! behind it exists in this app; native chords with no backed
//! action here (the GIF panel, reply and forward on a focused
//! message, PTT pause/star, screen share, add-to-list) are
//! deliberately absent rather than bound to nothing.
//!
//! Two native rows are absent for a different reason. The
//! in-call Reaction row (Ctrl+Alt+R) does have a backing
//! action here, send_call_reaction, but the native chord's
//! exact in-call semantics are UNVERIFIED, so the chord is
//! not bound; natively Ctrl+Alt+R is also Reply privately in
//! chat context, and this table's no-duplicate-shape rule
//! would reject a second Ctrl+Alt+R row in any case. The
//! Extended search row (Alt+K) is likewise UNVERIFIED:
//! native lists it as a row distinct from Search, its
//! distinct behaviour is unverified, and this app has no
//! extended-search surface, so it is not bound to the plain
//! search action. Chords are global to the window, and the
//! handler stands down while a modal is open or the app is
//! locked.

use crate::state::App;
use eframe::egui;

/// What a shortcut does when its chord lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutAction {
    /// Open the new-chat dialog.
    NewChat,
    /// Open the new-group dialog.
    NewGroup,
    /// Select the next chat in the current list.
    NextChat,
    /// Select the previous chat in the current list.
    PrevChat,
    /// Close the open chat, back to the chat list.
    CloseChat,
    /// Archive or unarchive the open chat.
    ToggleArchive,
    /// Pin or unpin the open chat.
    TogglePin,
    /// Mute or unmute the open chat.
    ToggleMute,
    /// Mark the open chat as unread.
    MarkUnread,
    /// Block or unblock the open direct chat's contact.
    BlockChat,
    /// Lock the app now (needs a lock code).
    LockApp,
    /// Move keyboard focus to the chat-list search field.
    FocusSearch,
    /// Open the in-chat search strip on the open chat.
    SearchChat,
    /// Open the Settings screen.
    OpenSettings,
    /// Open the My Profile editor (Profile and About).
    ProfileAbout,
    /// Open the open chat's info dock.
    ChatInfo,
    /// Open the composer's attachment options menu.
    AttachOptions,
    /// Open the media picker on its Emoji tab.
    EmojiPanel,
    /// Open the media picker on its Stickers tab.
    StickerPanel,
    /// Raise the playing voice message's playback speed a step.
    VoiceSpeedUp,
    /// Lower the playing voice message's playback speed a step.
    VoiceSpeedDown,
    /// Send the voice recording in progress.
    SendPtt,
    /// Edit the last own message in the open chat.
    EditLastMessage,
    /// Toggle the active call's camera.
    CallCamera,
    /// Toggle the active call's mute.
    CallMute,
    /// Raise or lower the hand in the active call.
    CallHand,
    /// End the active call.
    CallEnd,
}

/// Which dialog section a row belongs to: the main list or
/// the Calls block under its own heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutSection {
    Main,
    Calls,
}

/// One shortcut: its settings-page row id, its label key, its
/// chord in display form, and its action. The chord's keys are
/// matched exactly: every modifier flag must agree, so a plain
/// key press never fires a chorded action by accident.
pub(crate) struct Shortcut {
    /// The settings registry row id.
    pub id: &'static str,
    /// The i18n key of the action's name.
    pub label_key: &'static str,
    /// The chord as the dialog prints it, one key cap per
    /// `+`-separated part.
    pub chord: &'static str,
    /// What the chord does.
    pub action: ShortcutAction,
    /// The dialog section the row renders in.
    pub section: ShortcutSection,
    /// The egui key the chord ends in.
    pub key: egui::Key,
    /// Whether the chord needs the command modifier (Ctrl,
    /// or Cmd on macOS).
    pub command: bool,
    /// Whether the chord needs Alt.
    pub alt: bool,
    /// Whether the chord needs Shift.
    pub shift: bool,
}

/// The shortcut table, in the reference dialog's
/// row-major order: each native row's left entry, then
/// its right entry, bound rows only.
pub(crate) const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        id: "shortcut_mark_unread",
        label_key: "shortcuts.mark_unread",
        chord: "Ctrl+Alt+Shift+U",
        action: ShortcutAction::MarkUnread,
        section: ShortcutSection::Main,
        key: egui::Key::U,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_mute",
        label_key: "shortcuts.mute",
        chord: "Ctrl+Alt+Shift+M",
        action: ShortcutAction::ToggleMute,
        section: ShortcutSection::Main,
        key: egui::Key::M,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_archive",
        label_key: "shortcuts.archive",
        chord: "Ctrl+Alt+Shift+E",
        action: ShortcutAction::ToggleArchive,
        section: ShortcutSection::Main,
        key: egui::Key::E,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_pin",
        label_key: "shortcuts.pin",
        chord: "Ctrl+Alt+Shift+P",
        action: ShortcutAction::TogglePin,
        section: ShortcutSection::Main,
        key: egui::Key::P,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_search",
        label_key: "shortcuts.search",
        chord: "Ctrl+Alt+/",
        action: ShortcutAction::FocusSearch,
        section: ShortcutSection::Main,
        key: egui::Key::Slash,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_search_chat",
        label_key: "shortcuts.search_chat",
        chord: "Ctrl+Shift+F",
        action: ShortcutAction::SearchChat,
        section: ShortcutSection::Main,
        key: egui::Key::F,
        command: true,
        alt: false,
        shift: true,
    },
    Shortcut {
        id: "shortcut_new_chat",
        label_key: "shortcuts.new_chat",
        chord: "Ctrl+Alt+N",
        action: ShortcutAction::NewChat,
        section: ShortcutSection::Main,
        key: egui::Key::N,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_next_chat",
        label_key: "shortcuts.next_chat",
        chord: "Ctrl+Alt+Shift+]",
        action: ShortcutAction::NextChat,
        section: ShortcutSection::Main,
        key: egui::Key::CloseBracket,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_prev_chat",
        label_key: "shortcuts.prev_chat",
        chord: "Ctrl+Alt+Shift+[",
        action: ShortcutAction::PrevChat,
        section: ShortcutSection::Main,
        key: egui::Key::OpenBracket,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_close_chat",
        label_key: "shortcuts.close_chat",
        chord: "Escape",
        action: ShortcutAction::CloseChat,
        section: ShortcutSection::Main,
        key: egui::Key::Escape,
        command: false,
        alt: false,
        shift: false,
    },
    Shortcut {
        id: "shortcut_new_group",
        label_key: "shortcuts.new_group",
        chord: "Ctrl+Alt+Shift+N",
        action: ShortcutAction::NewGroup,
        section: ShortcutSection::Main,
        key: egui::Key::N,
        command: true,
        alt: true,
        shift: true,
    },
    Shortcut {
        id: "shortcut_profile_about",
        label_key: "shortcuts.profile_about",
        chord: "Ctrl+Alt+P",
        action: ShortcutAction::ProfileAbout,
        section: ShortcutSection::Main,
        key: egui::Key::P,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_voice_speed_up",
        label_key: "shortcuts.voice_speed_up",
        chord: "Shift+.",
        action: ShortcutAction::VoiceSpeedUp,
        section: ShortcutSection::Main,
        key: egui::Key::Period,
        command: false,
        alt: false,
        shift: true,
    },
    Shortcut {
        id: "shortcut_voice_speed_down",
        label_key: "shortcuts.voice_speed_down",
        chord: "Shift+,",
        action: ShortcutAction::VoiceSpeedDown,
        section: ShortcutSection::Main,
        key: egui::Key::Comma,
        command: false,
        alt: false,
        shift: true,
    },
    Shortcut {
        id: "shortcut_open_settings",
        label_key: "shortcuts.open_settings",
        chord: "Ctrl+Alt+,",
        action: ShortcutAction::OpenSettings,
        section: ShortcutSection::Main,
        key: egui::Key::Comma,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_emoji_panel",
        label_key: "shortcuts.emoji_panel",
        chord: "Ctrl+Alt+E",
        action: ShortcutAction::EmojiPanel,
        section: ShortcutSection::Main,
        key: egui::Key::E,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_sticker_panel",
        label_key: "shortcuts.sticker_panel",
        chord: "Ctrl+Alt+S",
        action: ShortcutAction::StickerPanel,
        section: ShortcutSection::Main,
        key: egui::Key::S,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_lock_app",
        label_key: "shortcuts.lock_app",
        chord: "Ctrl+Alt+L",
        action: ShortcutAction::LockApp,
        section: ShortcutSection::Main,
        key: egui::Key::L,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_chat_info",
        label_key: "shortcuts.chat_info",
        chord: "Alt+I",
        action: ShortcutAction::ChatInfo,
        section: ShortcutSection::Main,
        key: egui::Key::I,
        command: false,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_block",
        label_key: "shortcuts.block",
        chord: "Ctrl+Shift+B",
        action: ShortcutAction::BlockChat,
        section: ShortcutSection::Main,
        key: egui::Key::B,
        command: true,
        alt: false,
        shift: true,
    },
    Shortcut {
        id: "shortcut_attach_options",
        label_key: "shortcuts.attach_options",
        chord: "Alt+A",
        action: ShortcutAction::AttachOptions,
        section: ShortcutSection::Main,
        key: egui::Key::A,
        command: false,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_send_ptt",
        label_key: "shortcuts.send_ptt",
        chord: "Ctrl+Enter",
        action: ShortcutAction::SendPtt,
        section: ShortcutSection::Main,
        key: egui::Key::Enter,
        command: true,
        alt: false,
        shift: false,
    },
    Shortcut {
        id: "shortcut_edit_last",
        label_key: "shortcuts.edit_last",
        chord: "Ctrl+ArrowUp",
        action: ShortcutAction::EditLastMessage,
        section: ShortcutSection::Main,
        key: egui::Key::ArrowUp,
        command: true,
        alt: false,
        shift: false,
    },
    Shortcut {
        id: "shortcut_call_camera",
        label_key: "shortcuts.call_camera",
        chord: "Ctrl+Alt+V",
        action: ShortcutAction::CallCamera,
        section: ShortcutSection::Calls,
        key: egui::Key::V,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_call_mute",
        label_key: "shortcuts.call_mute",
        chord: "Ctrl+Alt+M",
        action: ShortcutAction::CallMute,
        section: ShortcutSection::Calls,
        key: egui::Key::M,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_call_hand",
        label_key: "shortcuts.call_hand",
        chord: "Ctrl+Alt+H",
        action: ShortcutAction::CallHand,
        section: ShortcutSection::Calls,
        key: egui::Key::H,
        command: true,
        alt: true,
        shift: false,
    },
    Shortcut {
        id: "shortcut_call_end",
        label_key: "shortcuts.call_end",
        chord: "Ctrl+Alt+W",
        action: ShortcutAction::CallEnd,
        section: ShortcutSection::Calls,
        key: egui::Key::W,
        command: true,
        alt: true,
        shift: false,
    },
];

/// The shortcut action one frame of input fires, if any.
/// Chords match against the modifiers carried by the key event
/// itself, not the frame's aggregate modifier snapshot: a
/// modifier released inside the same frame batch changes the
/// snapshot before this runs, which both misfires chords that
/// were never pressed and misses chords that were.
fn fired_shortcut(i: &egui::InputState) -> Option<ShortcutAction> {
    i.events.iter().find_map(|event| {
        let egui::Event::Key { key, pressed: true, modifiers, .. } = event else {
            return None;
        };
        SHORTCUTS.iter().find_map(|s| {
            (modifiers.command == s.command
                && modifiers.alt == s.alt
                && modifiers.shift == s.shift
                && *key == s.key)
                .then_some(s.action)
        })
    })
}

impl App {
    /// Answers this frame's shortcut chords. Called by the
    /// shell once per frame, after the backend polls and
    /// before the screens draw, and never while the app is
    /// locked (the shell draws the lock screen instead).
    /// The SendPtt chord's work: the chord is consumed whether
    /// or not a recording is active (left in the input, the
    /// same Enter press reaches the composer's Enter-send and
    /// sends whatever is staged, a photo or a file, when no
    /// recorder is up), and an active recording finishes.
    fn send_ptt(&mut self, ctx: &egui::Context) {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter);
        });
        if self.media.recorder.is_some() {
            let mut engaged = false;
            self.finish_recording(&mut engaged);
        }
    }

    /// Whether the connect gate currently holds: the link
    /// flow is on screen and no session is linked, so no
    /// chord may leave it. Native has no way into the chats
    /// before connecting, and the connect screen paints no
    /// exit either (see `draw_connect`); the chords that
    /// switch screens (FocusSearch, OpenSettings, NewGroup)
    /// must not become the back door. A linked session viewing its
    /// connection state is already in, and its chords behave
    /// as usual.
    fn connect_gate_holds(&self) -> bool {
        self.shell.screen == crate::state::Screen::Connect
            && !self.session.live.as_ref().is_some_and(|s| s.status.is_linked())
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.session.code_prompt.is_some() || self.shell.ui_confirm.is_some() {
            return;
        }
        // The shortcuts dialog is modal: while it stands, the
        // only key it answers is Escape.
        if self.shell.shortcuts_open {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.shell.shortcuts_open = false;
            }
            return;
        }
        let fired = ctx.input(fired_shortcut);
        let Some(action) = fired else { return };
        // While the connect gate holds, only the chords that
        // switch screens are suppressed (see connect_gate_holds);
        // the rest keep their own gates (BlockChat answers only
        // with a conversation open, which the gate state never
        // has), so no chord becomes a back door and none is
        // swallowed wider than the bypass it could open.
        if self.connect_gate_holds()
            && matches!(
                action,
                ShortcutAction::FocusSearch
                    | ShortcutAction::OpenSettings
                    | ShortcutAction::NewGroup
            )
        {
            return;
        }
        match action {
            ShortcutAction::NewChat => {
                self.panels.new_chat.open = true;
            }
            ShortcutAction::NewGroup => {
                // The flow lives in the new-chat panel on the
                // Chats screen: land there first, the same way
                // FocusSearch lands on Chats for its list-zone
                // target, or the flow opens hidden behind
                // another screen (Calls, Settings).
                self.shell.screen = crate::state::Screen::Chats;
                crate::rich_ui::group_create::start_new_group(self);
                // The flow lives in the list zone: in
                // single-pane an open conversation covers that
                // zone, so close it or the flow opens out of
                // sight (the FocusSearch landing below does the
                // same for its list-zone target).
                if self.shell.single_pane {
                    self.shell.conversation_open = false;
                }
            }
            ShortcutAction::NextChat => self.step_chat(1),
            ShortcutAction::PrevChat => self.step_chat(-1),
            ShortcutAction::CloseChat => {
                // Escape closes the open chat only when no
                // surface above it is standing (they answer it).
                if self.shell.conversation_open
                    && self.calls.active.is_none()
                    && !self.conversation.picker.open
                    && !self.conversation.composer.rich_menu_open
                    && !self.conversation.chat_search.open
                    && !self.panels.profile_open
                    && !self.panels.my_profile_open
                    && !self.panels.new_chat.open
                    && self.media.viewing_photo.is_none()
                    && self.panels.business.label_picker.is_none()
                {
                    self.shell.conversation_open = false;
                }
            }
            ShortcutAction::ToggleArchive => {
                let id = self.chatlist.selected_chat;
                if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                    let (archived, pinned, muted) = (!c.archived, c.pinned, c.muted);
                    self.apply_chat_action(id, archived, pinned, muted);
                }
            }
            ShortcutAction::TogglePin => {
                let id = self.chatlist.selected_chat;
                if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                    let (archived, pinned, muted) = (c.archived, !c.pinned, c.muted);
                    self.apply_chat_action(id, archived, pinned, muted);
                }
            }
            ShortcutAction::ToggleMute => {
                let id = self.chatlist.selected_chat;
                if let Some(c) = self.chatlist.chats.iter().find(|c| c.id == id) {
                    let (archived, pinned, muted) = (c.archived, c.pinned, !c.muted);
                    self.apply_chat_action(id, archived, pinned, muted);
                }
            }
            ShortcutAction::MarkUnread => {
                let id = self.chatlist.selected_chat;
                self.mark_chat_unread(id);
            }
            ShortcutAction::BlockChat => {
                // Gated on the open conversation, like SearchChat
                // below: a closed chat must not be blocked invisibly.
                let id = self.chatlist.selected_chat;
                if self.shell.conversation_open
                    && self
                        .chatlist
                        .chats
                        .iter()
                        .any(|c| c.id == id && c.kind == core::model::ChatKind::Dm)
                {
                    self.toggle_block_contact(id);
                }
            }
            ShortcutAction::LockApp => {
                if self.session.lock_code.is_some() {
                    self.session.app_locked_now = true;
                    self.session.code_entry.clear();
                    self.session.code_error = None;
                }
            }
            ShortcutAction::FocusSearch => {
                // The search field lives on the chat list: land
                // on the Chats screen with the list in front (in
                // single-pane an open conversation would cover
                // it), then ask egui to focus the field by the id
                // the chat list draws it under, in this same pass.
                self.shell.screen = crate::state::Screen::Chats;
                self.shell.conversation_open = false;
                ctx.memory_mut(|m| m.request_focus(egui::Id::unique("chat_search")));
            }
            ShortcutAction::SearchChat => {
                if self.shell.conversation_open {
                    self.open_chat_search();
                }
            }
            ShortcutAction::OpenSettings => {
                self.shell.screen = crate::state::Screen::Settings;
            }
            ShortcutAction::ProfileAbout => {
                self.open_my_profile();
            }
            ShortcutAction::ChatInfo => {
                if self.shell.conversation_open {
                    self.panels.profile_open = true;
                }
            }
            ShortcutAction::AttachOptions => {
                if self.shell.conversation_open {
                    if self.conversation.composer.rich_menu_open {
                        self.conversation.composer.rich_menu_open = false;
                    } else {
                        self.close_composer_surfaces();
                        self.conversation.composer.rich_menu_open = true;
                    }
                }
            }
            ShortcutAction::EmojiPanel => {
                if self.shell.conversation_open {
                    self.open_picker_tab("emoji");
                }
            }
            ShortcutAction::StickerPanel => {
                if self.shell.conversation_open {
                    self.open_picker_tab(stickers::TAB_ID);
                }
            }
            ShortcutAction::VoiceSpeedUp => {
                if let Some(id) = self.media.voice_wanted {
                    self.step_voice_speed(id, true);
                }
            }
            ShortcutAction::VoiceSpeedDown => {
                if let Some(id) = self.media.voice_wanted {
                    self.step_voice_speed(id, false);
                }
            }
            ShortcutAction::SendPtt => {
                self.send_ptt(ctx);
            }
            ShortcutAction::EditLastMessage => {
                if self.shell.conversation_open {
                    let last_own = self
                        .conversation
                        .conversation
                        .iter()
                        .rev()
                        .find(|m| {
                            m.sender.is_none() && matches!(m.kind, core::model::MessageKind::Text)
                        })
                        .map(|m| m.id);
                    if let Some(id) = last_own {
                        self.start_edit(id);
                    }
                }
            }
            ShortcutAction::CallCamera => self.toggle_call_video(),
            ShortcutAction::CallMute => self.toggle_call_mute(),
            ShortcutAction::CallHand => self.toggle_call_hand(),
            ShortcutAction::CallEnd => {
                if self.calls.active.is_some() {
                    self.end_active_call();
                }
            }
        }
    }

    /// Opens the media picker on one tab, closing the other
    /// composer surfaces first, the composer's own discipline.
    fn open_picker_tab(&mut self, tab: &str) {
        if self.conversation.picker.open && self.conversation.picker.tab == tab {
            self.conversation.picker.open = false;
            return;
        }
        self.close_composer_surfaces();
        self.conversation.picker.tab = tab.to_owned();
        self.conversation.picker.open = true;
    }

    /// Moves the selection one step through the current
    /// list (the visible chats, so the current screen and
    /// filter bound the walk), wrapping at the ends. A
    /// selection outside the list starts from the nearest
    /// end.
    fn step_chat(&mut self, delta: i32) {
        let ids: Vec<u64> = {
            let visible = self.visible_chats();
            visible.iter().map(|&i| self.chatlist.chats[i].id).collect()
        };
        if ids.is_empty() {
            return;
        }
        let next = match ids.iter().position(|id| *id == self.chatlist.selected_chat) {
            Some(idx) => {
                let len = i32::try_from(ids.len()).unwrap_or(0);
                let idx = i32::try_from(idx).unwrap_or(0);
                ids[usize::try_from((idx + delta).rem_euclid(len.max(1))).unwrap_or(0)]
            }
            None => {
                if delta >= 0 {
                    ids[0]
                } else {
                    ids[ids.len() - 1]
                }
            }
        };
        self.select_chat_now(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_matches_the_native_set() {
        // The bound native chords, in dialog order. A chord
        // the reference client lists but this app cannot back
        // with a real action stays out on purpose (see the
        // module doc); a chord in this list must never drift.
        let chords: Vec<&str> = SHORTCUTS.iter().map(|s| s.chord).collect();
        assert_eq!(
            chords,
            [
                "Ctrl+Alt+Shift+U",
                "Ctrl+Alt+Shift+M",
                "Ctrl+Alt+Shift+E",
                "Ctrl+Alt+Shift+P",
                "Ctrl+Alt+/",
                "Ctrl+Shift+F",
                "Ctrl+Alt+N",
                "Ctrl+Alt+Shift+]",
                "Ctrl+Alt+Shift+[",
                "Escape",
                "Ctrl+Alt+Shift+N",
                "Ctrl+Alt+P",
                "Shift+.",
                "Shift+,",
                "Ctrl+Alt+,",
                "Ctrl+Alt+E",
                "Ctrl+Alt+S",
                "Ctrl+Alt+L",
                "Alt+I",
                "Ctrl+Shift+B",
                "Alt+A",
                "Ctrl+Enter",
                "Ctrl+ArrowUp",
                "Ctrl+Alt+V",
                "Ctrl+Alt+M",
                "Ctrl+Alt+H",
                "Ctrl+Alt+W",
            ]
        );
    }

    #[test]
    fn the_table_is_in_native_row_major_order() {
        // The native dialog fills row by row: the left entry
        // of a row, then its right entry. Only bound rows are
        // listed, so unbound native neighbours (Add chat to
        // list, GIF panel, Reply, Forward, Star message, the
        // PTT star and pause rows, Reaction, Share screen)
        // leave no gap; the pairs below are what is left of
        // the native rows in order.
        let ids: Vec<&str> = SHORTCUTS.iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            [
                "shortcut_mark_unread",
                "shortcut_mute",
                "shortcut_archive",
                "shortcut_pin",
                "shortcut_search",
                "shortcut_search_chat",
                "shortcut_new_chat",
                "shortcut_next_chat",
                "shortcut_prev_chat",
                "shortcut_close_chat",
                "shortcut_new_group",
                "shortcut_profile_about",
                "shortcut_voice_speed_up",
                "shortcut_voice_speed_down",
                "shortcut_open_settings",
                "shortcut_emoji_panel",
                "shortcut_sticker_panel",
                "shortcut_lock_app",
                "shortcut_chat_info",
                "shortcut_block",
                "shortcut_attach_options",
                "shortcut_send_ptt",
                "shortcut_edit_last",
                "shortcut_call_camera",
                "shortcut_call_mute",
                "shortcut_call_hand",
                "shortcut_call_end",
            ]
        );
    }

    #[test]
    fn no_two_rows_share_a_chord_shape() {
        // One key press must resolve to at most one action:
        // the handler takes the first match, so a duplicated
        // shape would silently shadow the second row.
        for (i, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[i + 1..] {
                assert!(
                    (a.key, a.command, a.alt, a.shift) != (b.key, b.command, b.alt, b.shift),
                    "rows {} and {} share a chord shape",
                    a.id,
                    b.id
                );
            }
        }
    }

    #[test]
    fn retired_homegrown_chords_stay_out() {
        // Chords this app used to answer that the native set
        // does not carry: plain Ctrl+N for new chat, Ctrl+K
        // for search, Ctrl+, for settings, Ctrl+F in chat,
        // Ctrl+E archive, and the Ctrl+B sidebar toggle.
        for retired in ["Ctrl+N", "Ctrl+K", "Ctrl+,", "Ctrl+F", "Ctrl+E", "Ctrl+B"] {
            assert!(
                !SHORTCUTS.iter().any(|s| s.chord == retired),
                "retired chord {retired} is back in the table"
            );
        }
    }

    #[test]
    fn calls_rows_live_in_the_calls_section() {
        let calls: Vec<&str> = SHORTCUTS
            .iter()
            .filter(|s| s.section == ShortcutSection::Calls)
            .map(|s| s.id)
            .collect();
        assert_eq!(
            calls,
            [
                "shortcut_call_camera",
                "shortcut_call_mute",
                "shortcut_call_hand",
                "shortcut_call_end"
            ]
        );
    }

    /// Builds a plain demo-mode app for the handler tests:
    /// the demo roster loaded, no live session behind it.
    fn handler_app(ctx: &egui::Context) -> App {
        crate::theme::install_fonts(ctx);
        let mut app = App::new(crate::state::Args::parse(), ctx);
        // App::new may have attempted a real live start against
        // this machine's data dir; the test owns the state from
        // here and wants the plain demo shell.
        app.session.live = None;
        app.session.live_mode = false;
        app.chatlist.chats = core::model::demo_chats();
        app
    }

    /// Runs one frame whose only input is the Ctrl+Shift+B
    /// block chord.
    fn press_block_chord(app: &mut App, ctx: &egui::Context) {
        let chord =
            egui::Modifiers { command: true, ctrl: true, shift: true, ..Default::default() };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![
                egui::Event::ModifiersChanged(chord),
                egui::Event::Key {
                    key: egui::Key::B,
                    physical_key: Some(egui::Key::B),
                    pressed: true,
                    repeat: false,
                    modifiers: chord,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.handle_shortcuts(ctx));
        out.textures_delta.clear();
    }

    #[test]
    fn block_chord_needs_an_open_conversation() {
        let ctx = egui::Context::default();
        let mut app = handler_app(&ctx);
        let dm = app
            .chatlist
            .chats
            .iter()
            .find(|c| c.kind == core::model::ChatKind::Dm)
            .expect("the demo roster has a DM chat")
            .id;
        app.chatlist.selected_chat = dm;
        // The conversation is closed (the state Escape leaves
        // behind): the chord must not block the contact.
        app.shell.conversation_open = false;
        press_block_chord(&mut app, &ctx);
        assert!(
            !app.session.blocked_chats.contains(&dm),
            "no block while the conversation is closed"
        );
        // With the conversation open the same chord blocks.
        app.shell.conversation_open = true;
        press_block_chord(&mut app, &ctx);
        assert!(
            app.session.blocked_chats.contains(&dm),
            "the chord blocks the open conversation's contact"
        );
    }

    /// The New Group chord fired while another screen is
    /// active lands on Chats, where the new-chat panel
    /// lives, instead of opening the flow hidden behind
    /// that screen.
    #[test]
    fn new_group_chord_from_calls_lands_on_chats_with_the_flow_open() {
        let ctx = egui::Context::default();
        let mut app = handler_app(&ctx);
        app.shell.screen = crate::state::Screen::Calls;
        let chord = egui::Modifiers {
            command: true,
            ctrl: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events: vec![
                egui::Event::ModifiersChanged(chord),
                egui::Event::Key {
                    key: egui::Key::N,
                    physical_key: Some(egui::Key::N),
                    pressed: true,
                    repeat: false,
                    modifiers: chord,
                },
            ],
            ..Default::default()
        };
        let mut out = ctx.run_pass(input, |ctx| app.handle_shortcuts(ctx));
        out.textures_delta.clear();
        assert_eq!(app.shell.screen, crate::state::Screen::Chats);
        assert!(app.panels.new_chat.open);
        assert_eq!(app.panels.new_chat.step, crate::state::NewChatStep::GroupParticipants);
    }
}
