//! Polls: voting on a poll, sending a poll draft, and the poll builder popup.

use super::*;

impl App {
    /// Casts or changes my vote on a poll message (demo + live).
    pub(crate) fn vote_poll(&mut self, msg_id: u64, idx: usize) {
        // Channel polls vote through the channel contract:
        // the ballot is the set of option names, keyed by the
        // update's server ID, with its own settle/rollback
        // pair.
        if self.session.live_mode {
            if let Some(jid) = self.live_jid(self.chatlist.selected_chat) {
                if jid.ends_with("@newsletter") {
                    self.vote_channel_poll(msg_id, idx);
                    return;
                }
            }
        }
        let chat_id = self.chatlist.selected_chat;
        // My selection before this vote, captured before any
        // apply moves it: a PollVoteFailed re-applies it as my
        // ballot and the tally recomputes back.
        let previous_votes =
            self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| {
                match &m.kind {
                    MessageKind::Poll { my_votes, .. } => Some(my_votes.clone()),
                    _ => None,
                }
            });
        // The post-vote state, computed before anything is
        // applied: in live mode the dispatch goes first, and a
        // command that never left applies nothing, locally or
        // durably.
        let computed =
            self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| {
                match &m.kind {
                    MessageKind::Poll { options, my_votes, multiple, .. } => {
                        Some(core::rich::apply_vote(options, my_votes, *multiple, idx))
                    }
                    _ => None,
                }
            });
        if self.session.live_mode {
            if let (Some(jid), Some(proto)) = (
                self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned()),
                self.session.protocol_ids.get(&msg_id).cloned(),
            ) {
                let Some((new_opts, new_mine)) = computed else {
                    return;
                };
                if !self.send_backend_outcome(BackendCommand::VotePoll {
                    chat_jid: jid.clone(),
                    message_id: proto.clone(),
                    options: new_mine.clone(),
                }) {
                    return;
                }
                if let Some(msg) =
                    self.conversation.conversation.iter_mut().find(|m| m.id == msg_id)
                {
                    if let MessageKind::Poll { options, my_votes, .. } = &mut msg.kind {
                        *options = new_opts;
                        *my_votes = new_mine.clone();
                    }
                }
                if let Some(previous) = previous_votes {
                    self.conversation.pending_poll_votes.entry(msg_id).or_insert(previous);
                }
                // My vote is durable at once, in the mirror and
                // the archive, not only when the server echoes it
                // back; the echo, when it arrives, re-applies the
                // identical selection and changes nothing.
                self.apply_poll_vote(&jid, &proto, "", true, &new_mine);
                return;
            }
        }
        if let Some((new_opts, new_mine)) = computed {
            if let Some(msg) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
                if let MessageKind::Poll { options, my_votes, .. } = &mut msg.kind {
                    *options = new_opts;
                    *my_votes = new_mine;
                }
            }
        }
        // Mirror into the stored chat (demo) so the vote survives a
        // chat switch.
        if !self.session.live_mode {
            if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
                if let Some(msg) = chat.messages.iter_mut().find(|m| m.id == msg_id) {
                    if let MessageKind::Poll { options, multiple, my_votes, .. } = &mut msg.kind {
                        let (opts, mine) =
                            core::rich::apply_vote(options, my_votes, *multiple, idx);
                        *options = opts;
                        *my_votes = mine;
                    }
                }
            }
        }
    }

    /// Casts or changes my vote on a channel poll: the same
    /// optimistic apply as a chat poll, then the channel
    /// command with the selected option names. Without the
    /// update's server ID the vote cannot be keyed, so the
    /// newest page is fetched and the user asked to tap
    /// again once it lands, instead of a vote that would
    /// silently go nowhere.
    pub(crate) fn vote_channel_poll(&mut self, msg_id: u64, idx: usize) {
        let chat_id = self.chatlist.selected_chat;
        let Some(jid) = self.live_jid(chat_id) else {
            return;
        };
        let server_id = self.session.live.as_ref().and_then(|s| {
            s.server_ids
                .iter()
                .find(|((cid, _), mid)| *cid == chat_id && **mid == msg_id)
                .map(|((_, sid), _)| *sid)
        });
        let Some(server_id) = server_id else {
            self.fetch_channel_page(&jid, None);
            self.shell.notice = Some(Notice::info(
                "Loading this channel's updates. Try the vote again in a moment.".to_owned(),
            ));
            return;
        };
        let previous_votes =
            self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| {
                match &m.kind {
                    MessageKind::Poll { my_votes, .. } => Some(my_votes.clone()),
                    _ => None,
                }
            });
        let Some(previous) = previous_votes else {
            return;
        };
        // The post-vote state and the ballot names, computed
        // before anything is applied: the dispatch goes
        // first, and a command that never left applies
        // nothing, locally or in the mirror.
        let computed =
            self.conversation.conversation.iter().find(|m| m.id == msg_id).and_then(|m| {
                match &m.kind {
                    MessageKind::Poll { options, my_votes, multiple, .. } => {
                        Some(core::rich::apply_vote(options, my_votes, *multiple, idx))
                    }
                    _ => None,
                }
            });
        let Some((new_opts, new_mine)) = computed else {
            return;
        };
        let option_names: Vec<String> = new_mine
            .iter()
            .filter_map(|i| new_opts.get(*i))
            .map(|(name, _)| name.clone())
            .collect();
        if !self.send_backend_outcome(BackendCommand::VoteChannelPoll {
            jid,
            server_id,
            options: option_names,
        }) {
            return;
        }
        if let Some(msg) = self.conversation.conversation.iter_mut().find(|m| m.id == msg_id) {
            if let MessageKind::Poll { options, my_votes, .. } = &mut msg.kind {
                *options = new_opts;
                *my_votes = new_mine;
            }
        }
        // Mirror the optimistic vote into the session store,
        // the conversation's source on the next sync.
        if let Some(session) = &mut self.session.live {
            session.pending_channel_votes.entry(msg_id).or_insert(previous);
            if let Some(msgs) = session.messages.get_mut(&chat_id) {
                if let Some((_, msg)) = msgs.iter_mut().find(|(_, m)| m.id == msg_id) {
                    if let MessageKind::Poll { options, multiple, my_votes, .. } = &mut msg.kind {
                        let (opts, mine) =
                            core::rich::apply_vote(options, my_votes, *multiple, idx);
                        *options = opts;
                        *my_votes = mine;
                    }
                }
            }
        }
    }

    /// Sends a poll built in the composer builder.
    pub(crate) fn send_poll_draft(&mut self) {
        let Some(draft) = self.conversation.composer.poll_draft.take() else {
            return;
        };
        // Kept options with their draft indices: a quiz's
        // correct mark refers to a draft row, and dropping
        // blank rows must not shift it onto another answer.
        let kept: Vec<(usize, String)> = draft
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| (i, o.trim().to_owned()))
            .filter(|(_, o)| !o.is_empty())
            .collect();
        let options: Vec<(String, u32)> = kept.iter().map(|(_, o)| (o.clone(), 0)).collect();
        if draft.question.trim().is_empty() || options.len() < 2 {
            self.shell.notice =
                Some(Notice::info("A poll needs a question and at least two options.".to_owned()));
            self.conversation.composer.poll_draft = Some(draft);
            return;
        }
        let correct = if draft.quiz {
            match draft.correct.and_then(|c| kept.iter().position(|(orig, _)| *orig == c)) {
                Some(pos) => Some(pos),
                None => {
                    self.shell.notice = Some(Notice::info(
                        "Mark the correct answer before sending a quiz.".to_owned(),
                    ));
                    self.conversation.composer.poll_draft = Some(draft);
                    return;
                }
            }
        } else {
            None
        };
        // A quiz is single-select, whatever the toggle says.
        let multiple = draft.multiple && !draft.quiz;
        if self.session.live_mode {
            let chat_id = self.chatlist.selected_chat;
            if let Some(jid) =
                self.session.live.as_ref().and_then(|s| s.jids.get(&chat_id).cloned())
            {
                let sent = self.send_backend_outcome(BackendCommand::CreatePoll {
                    chat_jid: jid,
                    question: draft.question.trim().to_owned(),
                    options: options.iter().map(|(o, _)| o.clone()).collect(),
                    multiple,
                    correct,
                });
                if !sent {
                    // The dispatch itself failed: no
                    // upsert or failure event can ever arrive,
                    // so the Busy notice would stand forever and
                    // the creation would vanish with the draft.
                    // The outcome path already set the error
                    // notice; give the draft back instead.
                    self.conversation.composer.poll_draft = Some(draft);
                    return;
                }
                // Busy while the create is in flight;
                // the poll's own upsert (or the failure event)
                // replaces it.
                self.shell.notice = Some(Notice::busy(crate::i18n::t("notice.creating_poll")));
            }
            return;
        }
        // Demo: local poll message, fully votable.
        self.conversation.sent_counter += 1;
        let msg = Message {
            kind: MessageKind::Poll {
                question: draft.question.trim().to_owned(),
                options,
                multiple,
                my_votes: Vec::new(),
                correct,
            },
            ..Message::mine(900 + self.conversation.sent_counter, String::new(), "19:36")
        };
        self.conversation.conversation.push(msg.clone());
        let chat_id = self.chatlist.selected_chat;
        if let Some(chat) = self.chatlist.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(msg);
        }
    }

    pub(crate) fn draw_poll_builder(&mut self, ctx: &egui::Context) {
        let t = self.shell.tokens;
        // Snapshot the draft while the builder is open: the exit
        // animation keeps drawing it for a few frames after the
        // draft itself has been sent or discarded.
        if let Some(draft) = &self.conversation.composer.poll_draft {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("poll_snap"), draft.clone()));
        }
        let Some(menu_p) = crate::anim::popup_phase(
            ctx,
            "poll_builder",
            self.conversation.composer.poll_draft.is_some(),
            self.settings.motion,
        ) else {
            return;
        };
        let exiting = self.conversation.composer.poll_draft.is_none();
        let mut exit_draft = if exiting {
            ctx.data(|d| d.get_temp::<crate::state::PollDraft>(egui::Id::unique("poll_snap")))
        } else {
            None
        };
        let mut send = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("poll_builder"))
            .pivot(Align2::CENTER_CENTER)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if menu_p < 0.999 {
                    ui.set_opacity(menu_p);
                }
                show_popup(self.popup_frame(), self.shell.tokens, ui, |ui| {
                    ui.set_width(300.0);
                    ui.label(
                        RichText::new(crate::i18n::t("poll.create_title")).size(15.0).strong(),
                    );
                    let draft = if exiting {
                        exit_draft.as_mut()
                    } else {
                        self.conversation.composer.poll_draft.as_mut()
                    };
                    if let Some(draft) = draft {
                        poll_builder_fields(ui, t, draft);
                    }
                    ui.horizontal(|ui| {
                        if crate::widgets::button(ui, t, "Cancel", crate::widgets::Btn::Secondary)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if crate::widgets::button(ui, t, "Send poll", crate::widgets::Btn::Primary)
                            .clicked()
                        {
                            send = true;
                        }
                    });
                });
            });
        crate::anim::popup_transform(
            ctx,
            egui::Id::unique("poll_builder"),
            ctx.content_rect().center(),
            menu_p,
        );
        if exiting {
            // The exit run only replays the last frame of the
            // form; its buttons and fields edit the snapshot.
        } else if send {
            self.send_poll_draft();
        } else if cancel {
            self.conversation.composer.poll_draft = None;
        }
    }
}

/// The poll builder's form fields: the question, the option
/// rows (in quiz mode each row's number doubles as the
/// correct-answer marker), the add-option button and the
/// quiz / multiple toggles. Split out of the builder popup
/// so the popup itself stays a thin shell.
fn poll_builder_fields(
    ui: &mut egui::Ui,
    t: core::theme::Tokens,
    draft: &mut crate::state::PollDraft,
) {
    let field_w = ui.available_width().max(120.0);
    crate::widgets::text_field(ui, t, &mut draft.question, "Question", field_w)
        .on_hover_text(crate::i18n::t("poll.question"));
    let quiz = draft.quiz;
    let correct_now = draft.correct;
    let mut mark_correct: Option<usize> = None;
    for (i, opt) in draft.options.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            if quiz {
                // The number doubles as the
                // correct-answer marker: tapping
                // it marks this option, and the
                // marked one shows a check.
                let marked = correct_now == Some(i);
                if ui
                    .small_button(if marked { "\u{2713}".to_owned() } else { format!("{}", i + 1) })
                    .on_hover_text("Mark as the correct answer")
                    .clicked()
                {
                    mark_correct = Some(i);
                }
            } else {
                ui.label(format!("{}.", i + 1));
            }
            crate::widgets::text_field(ui, t, opt, "Option", (field_w - 24.0).max(80.0));
        });
    }
    if let Some(i) = mark_correct {
        draft.correct = Some(i);
    }
    if draft.options.len() < 12
        && crate::widgets::button(ui, t, "+ Add option", crate::widgets::Btn::Secondary).clicked()
    {
        draft.options.push(String::new());
    }
    ui.checkbox(&mut draft.quiz, "Quiz");
    if draft.quiz {
        ui.label(RichText::new("One correct answer. People see it once they vote.").size(12.0));
    } else {
        ui.checkbox(&mut draft.multiple, "Allow multiple answers");
    }
}

/// A fresh poll draft for the composer builder: an empty
/// question, two blank options, no toggles set.
pub(crate) fn new_poll_draft() -> crate::state::PollDraft {
    crate::state::PollDraft {
        question: String::new(),
        options: vec![String::new(), String::new()],
        multiple: false,
        quiz: false,
        correct: None,
    }
}
