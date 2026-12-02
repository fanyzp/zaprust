use crate::state::App;
use eframe::egui::{self};

impl App {
    /// The content area next to the rail and chat list: the open
    /// community's home while one is open, otherwise the
    /// conversation. On a filtered list destination (Channels,
    /// Groups, Archived) whose filter does not contain the
    /// selected chat, the empty conversation placeholder takes
    /// the conversation's place, so the two panes never disagree
    /// about what is selected.
    pub(super) fn draw_content(&mut self, root: &mut egui::Ui) {
        if self.panels.open_community.is_some() {
            self.draw_community_home(root);
        } else if !self.selection_in_current_filter() || !self.shell.conversation_open {
            // No conversation is open in the pane: the
            // destination's own empty state takes the pane
            // (NUI-9), never a foreign chat and never the old
            // generic placeholder.
            self.draw_conversation_placeholder(root);
        } else {
            self.draw_conversation(root);
        }
    }
}

impl App {
    /// The "My profile" editor (account menu entry): drawn while
    /// open, its intents applied here. What Save and the photo
    /// picker do depends on the editor's mode (demo, live,
    /// not-linked); see `App::save_my_profile` and
    /// `App::pick_my_profile_photo` in live.rs. `remove_photo`
    /// needs nothing here: the state already reflects the
    /// removal, and it takes effect with the next save.
    pub(super) fn draw_my_profile(&mut self, ctx: &egui::Context) {
        let mode = self.my_profile_mode();
        let intents = crate::profile::draw_my_profile_panel(
            ctx,
            self.tokens(),
            &mut self.panels.my_profile,
            self.panels.my_profile_open,
            self.settings.motion,
            mode,
        );
        if intents.pick_photo {
            self.pick_my_profile_photo();
        }
        if intents.save {
            self.save_my_profile();
        }
        if intents.close {
            self.panels.my_profile_open = false;
        }
    }
}
