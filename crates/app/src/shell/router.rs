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
