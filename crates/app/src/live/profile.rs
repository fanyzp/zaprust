//! Own profile and privacy: the profile save path, privacy
//! state and cycling, member and request row resolution, and
//! read engagement.

use super::*;

impl crate::state::App {
    /// Adopts a privacy state fetched from the account. The map
    /// itself drives the account rows on the Privacy page, and
    /// one value in it is also a local setting: read receipts.
    /// That flag mirrors the account setting for the toggle on
    /// the Privacy page (receipt dispatch itself is not gated
    /// by it; the library downgrades what it sends when the
    /// account has receipts off), and it is loaded from the
    /// settings file at startup,
    /// before any fetch lands, so the server's value (the user
    /// may have changed it on their phone) is adopted into the
    /// flag and written through to the persisted settings. Left
    /// unreconciled the two silently disagree in the exposing
    /// direction: receipts the account has off keep going out
    /// until the toggle here happens to be flipped. Only the
    /// spellings the toggle itself writes are adopted; an
    /// unrecognized value leaves the flag alone. Demo mode never
    /// adopts: the fake backend's scripted state is not an
    /// account and must not rewrite real settings.
    pub(super) fn apply_privacy_state(&mut self, map: std::collections::BTreeMap<String, String>) {
        if self.session.live_mode {
            if let Some(on) = server_read_receipts(map.get("readreceipts")) {
                if on != self.settings.read_receipts {
                    self.settings.read_receipts = on;
                    let _ = self.persist_settings();
                }
            }
            // The status audience rides this map in its own two
            // keys (it is an app-state record, not a privacy-IQ
            // category): adopt it when present, and when a state
            // lands without it, ask for it once per session. The
            // ask is guarded by the synced flag, because a
            // backend with no audience observed yet answers
            // without the keys, and re-asking on every state
            // would loop commands forever.
            if let Some(mode) = map.get("statusprivacy") {
                self.panels.updates.status_privacy_mode = mode.clone();
                let adopted: Vec<String> = map
                    .get("statusprivacy_list")
                    .map(|list| {
                        list.split(',').filter(|j| !j.is_empty()).map(str::to_owned).collect()
                    })
                    .unwrap_or_default();
                // An entry can arrive naming a form this
                // session's reports have already retired: the
                // contact changed number before this fetch
                // landed, so the backend's canonical rewrite
                // through the book returned the retired form
                // unchanged, the book holding no mapping for
                // it any more. Each adopted entry is carried
                // through the same heal the report migration
                // applies (see heal_stored_entry): an entry
                // naming a retired form follows the person, so
                // the mirror names who the record means from
                // the moment it lands; an entry whose person
                // left the saved set while their form passed
                // to a different identified person drops out
                // instead of retargeting to the form's new
                // holder; entries the current report knows
                // were canonicalized by the backend, and
                // entries no map knows pass through as the
                // record carries them. When the heal moves
                // the list, the healed list goes back so the
                // record heals too: a fetched record landing
                // is a data change, not a viewing, so the
                // dispatch keeps the editors' discipline
                // (nothing is sent for merely opening an
                // editor).
                let followed: Vec<String> = match &self.session.live {
                    Some(session) => {
                        adopted.iter().filter_map(|jid| session.heal_stored_entry(jid)).collect()
                    }
                    None => adopted.clone(),
                };
                let heal = if followed != adopted { Some(followed.clone()) } else { None };
                self.panels.updates.status_privacy_list = followed;
                self.panels.updates.status_privacy_synced = true;
                // No heal write in contacts mode: the
                // command keeps the record's stored list
                // there by design, so the write would be
                // discarded and its read-back would land
                // with the same unhealed entry and trigger
                // this heal again on every state, forever.
                // The mirror above still follows locally;
                // the healed list reaches the record with
                // the next list-mode write.
                if let Some(jids) = heal.filter(|_| mode != "contacts") {
                    self.send_backend(BackendCommand::SetStatusPrivacy {
                        mode: mode.clone(),
                        jids,
                    });
                }
            } else if !self.panels.updates.status_privacy_synced {
                // The fetch-once mark stands only when the ask
                // actually left.
                if self.send_backend_outcome(BackendCommand::FetchStatusPrivacy) {
                    self.panels.updates.status_privacy_synced = true;
                }
            }
        }
        // The confirmed exception lists ride this map in
        // `{category}_exceptions` keys (the status audience's
        // extra keys are the standing pattern for state that
        // is not a category value): adopt each one into the
        // exception mirror, so a rejected edit's read-back
        // restores the list the server kept instead of
        // leaving the mirror showing the rejected selection.
        // A category with no key keeps its mirror: the
        // backend names only lists it has confirmed.
        for (key, list) in &map {
            if let Some(category) = key.strip_suffix("_exceptions") {
                let adopted: Vec<String> =
                    list.split(',').filter(|j| !j.is_empty()).map(str::to_owned).collect();
                self.session.privacy_exception_lists.insert(category.to_owned(), adopted);
            }
        }
        self.session.privacy_state = map;
    }

    /// Applies an exception-list edit from the Privacy page:
    /// the list is recorded as this session's known list for
    /// the category, and in live mode it goes to the account
    /// through the backend, which sets the category to
    /// `contact_blacklist` with exactly this list. The backend
    /// answers with a fresh PrivacyState carrying the
    /// confirmed exception lists, so a rejected edit
    /// reconciles the row's value and this mirror alike with
    /// the server's. This is
    /// called only when the user actually toggles a contact in
    /// the editor: opening the editor records nothing and
    /// sends nothing, so the category keeps its current value
    /// until the user picks someone.
    pub(crate) fn set_privacy_exceptions(&mut self, category: &str, jids: Vec<String>) {
        // Dispatch first: the mirror records the
        // list only once the command has left, so a dead
        // channel leaves the known list alone.
        if self.session.live_mode
            && !self.send_backend_outcome(BackendCommand::SetPrivacyExceptions {
                category: category.to_owned(),
                jids: jids.clone(),
            })
        {
            return;
        }
        self.session.privacy_exception_lists.insert(category.to_owned(), jids);
    }

    /// Whether the category exception editor's row for one
    /// person (a current canonical key from
    /// [`Self::privacy_contact_options`]) displays as
    /// excepted: any mirror entry that resolves to the
    /// person counts, not only a byte-identical one. The
    /// mirror names people in the forms their picks were
    /// recorded in, so after a mid-session re-point an
    /// excepted person's mirror entry names their retired
    /// number while their row carries the new one; comparing
    /// raw strings would show them unexcepted while the
    /// account still excepts them. The comparison goes
    /// through the session's stored-JID resolution, the same
    /// one the status surfaces use, so the display follows
    /// the person. Without a session the raw compare stands.
    pub(crate) fn privacy_exception_contains(&self, chosen: &[String], jid: &str) -> bool {
        match &self.session.live {
            Some(session) => chosen.iter().any(|entry| session.resolve_stored_jid(entry) == jid),
            None => chosen.iter().any(|entry| entry == jid),
        }
    }

    /// The exception list after toggling one person row in
    /// the category exception editor: turning a row off
    /// removes every mirror entry that resolves to the
    /// person (the entry may name them under a form a
    /// re-point has since retired, and leaving it in would
    /// keep the exception the row no longer shows, with no
    /// checked row left to remove it by); turning a row on
    /// appends the row's current canonical key.
    pub(crate) fn privacy_exception_toggled(
        &self,
        chosen: &[String],
        jid: &str,
        checked: bool,
    ) -> Vec<String> {
        if checked {
            match &self.session.live {
                Some(session) => chosen
                    .iter()
                    .filter(|entry| session.resolve_stored_jid(entry) != jid)
                    .cloned()
                    .collect(),
                None => chosen.iter().filter(|entry| entry.as_str() != jid).cloned().collect(),
            }
        } else {
            let mut next = chosen.to_vec();
            next.push(jid.to_owned());
            next
        }
    }

    /// The contacts the Privacy page's people pickers offer,
    /// as (JID, display name), one row per person under their
    /// canonical JID: the account's DM partners first, in chat
    /// order, resolved through the live session's chat map and
    /// its stored-JID resolution (the saved-contact form map,
    /// then the retired forms a re-point left behind: a DM
    /// partner whose chat is addressed under an alternate or
    /// retired form is listed once, under the canonical JID),
    /// then the
    /// account's saved contacts that are not already listed,
    /// under their saved names, sorted by name. The pickers
    /// offer DM partners plus the account's saved contacts;
    /// everyone offered is someone the user can explicitly
    /// pick, so the editor still fails safe. Empty without a
    /// session.
    pub(crate) fn privacy_contact_options(&self) -> Vec<(String, String)> {
        let Some(session) = &self.session.live else {
            return Vec::new();
        };
        let mut options: Vec<(String, String)> = Vec::new();
        for chat in self.chatlist.chats.iter().filter(|chat| chat.kind == core::model::ChatKind::Dm)
        {
            let Some(jid) = session.jids.get(&chat.id) else {
                continue;
            };
            let canonical = session.resolve_stored_jid(jid);
            if options.iter().any(|(listed, _)| listed == &canonical) {
                continue;
            }
            options.push((canonical, chat.title.clone()));
        }
        let mut extra: Vec<(String, String)> = session
            .saved_contacts
            .iter()
            .filter(|(jid, _)| !options.iter().any(|(listed, _)| listed == *jid))
            .map(|(jid, name)| (jid.clone(), name.clone()))
            .collect();
        extra.sort_by(|a, b| a.1.cmp(&b.1));
        options.extend(extra);
        options
    }

    /// Applies a status privacy change from the Privacy page:
    /// in live mode the account record goes through the
    /// backend first, and the local mirror (which the Updates
    /// composer computes its audience from) records the change
    /// only once the command has left. The backend's answer
    /// re-asserts the audience it holds, so a rejected change
    /// reconciles the mirror with reality.
    /// The incoming JIDs are resolved through the session's
    /// stored-JID resolution (the saved-contact form map,
    /// then the retired forms a re-point left behind) before
    /// they are stored or sent, so the mirror and the editor's
    /// checkbox state are canonical immediately, and a list
    /// the editor carries forward from an earlier pick names
    /// each person under their current key, not the form the
    /// pick was recorded in; an entry no resolution knows
    /// passes through unchanged, and the backend additionally
    /// canonicalizes what it writes to the account.
    pub(crate) fn set_status_privacy(&mut self, mode: &str, jids: Vec<String>) {
        let jids: Vec<String> = match &self.session.live {
            Some(session) => jids.into_iter().map(|jid| session.resolve_stored_jid(&jid)).collect(),
            None => jids,
        };
        // Dispatch first: the mirror records the
        // mode and the list only once the command has left,
        // so a dead channel leaves the known audience alone.
        if self.session.live_mode
            && !self.send_backend_outcome(BackendCommand::SetStatusPrivacy {
                mode: mode.to_owned(),
                jids: jids.clone(),
            })
        {
            return;
        }
        if let Some(session) = &mut self.session.live {
            // A list the editor writes names the people
            // the picker showed, under their current
            // keys: a form it names is spoken for by a
            // current pick, so an orphan mark an earlier
            // report left on that form (it once changed
            // hands from an owner who left the saved set)
            // no longer describes it, and the heals stop
            // dropping it.
            session.orphaned_contact_forms.retain(|form| !jids.contains(form));
        }
        self.panels.updates.status_privacy_mode = mode.to_owned();
        self.panels.updates.status_privacy_list = jids;
    }

    /// Which world the My Profile editor runs in, from the
    /// session state: no session is demo mode; a linked session
    /// (real or test mode, both honor the profile commands) edits
    /// the account; a session that is not linked yet has no
    /// account profile to edit.
    pub(crate) fn my_profile_mode(&self) -> crate::profile::MyProfileMode {
        match &self.session.live {
            // Live mode without a session (a start that failed,
            // or a session ended by logging out) is not demo
            // mode: there is no account to edit until a device
            // links again.
            None if self.session.live_mode => crate::profile::MyProfileMode::NotLinked,
            None => crate::profile::MyProfileMode::Demo,
            Some(session) if session.status.is_linked() => crate::profile::MyProfileMode::Live,
            Some(_) => crate::profile::MyProfileMode::NotLinked,
        }
    }

    /// Opens the My Profile editor. In live mode it also asks the
    /// backend for a fresh read-back, so the editor opens on the
    /// account's current values rather than the connect-time
    /// ones. A failure left over from a previous save is cleared:
    /// it described that attempt, not this one.
    pub(crate) fn open_my_profile(&mut self) {
        self.panels.my_profile_open = true;
        // The editor is a panel in the settings flow now
        // (it was a floating modal): opening it lands on
        // Settings, and its back arrow returns to the
        // settings landing, so any open settings page is
        // left behind.
        self.shell.screen = crate::state::Screen::Settings;
        self.shell.settings_dest_open = false;
        self.shell.settings_page_open = false;
        if self.panels.my_profile.save_phase != crate::profile::SavePhase::Saving {
            self.panels.my_profile.save_phase = crate::profile::SavePhase::Idle;
        }
        if self.my_profile_mode() == crate::profile::MyProfileMode::Live {
            self.send_backend(BackendCommand::FetchOwnProfile);
        }
    }

    /// The panel's save, the per-field rhythm the native
    /// page uses: a committed field editor (or a photo
    /// change) persists at once and the panel stays open.
    /// Demo mode persists the buffers locally, as it always
    /// has. Live mode builds the pending update (exactly
    /// the fields that differ from the account read-back),
    /// marks the save in flight, and sends it; the outcome
    /// arrives as the backend's re-read or its failure
    /// event, applied by [`App::apply_own_profile`] and
    /// [`App::apply_own_profile_save_failed`]. A commit
    /// with no changes sends nothing.
    pub(crate) fn save_my_profile_in_place(&mut self) {
        match self.my_profile_mode() {
            crate::profile::MyProfileMode::Demo => {
                let _ = self.persist_settings();
            }
            crate::profile::MyProfileMode::Live => match self.panels.my_profile.pending_update() {
                Ok(Some(update)) => {
                    let dispatched = self.send_backend_outcome(BackendCommand::UpdateOwnProfile {
                        name: update.name,
                        about: update.about,
                        photo: update.photo,
                    });
                    if dispatched {
                        self.panels.my_profile.save_phase = crate::profile::SavePhase::Saving;
                    }
                }
                Ok(None) => {}
                Err(message) => {
                    self.shell.notice = Some(Notice::error(message));
                }
            },
            crate::profile::MyProfileMode::NotLinked => {}
        }
    }

    /// Opens the photo picker for the My Profile editor and loads
    /// the chosen file. Live mode keeps the file's bytes as the
    /// pending picture, validated as a decodable image here so a
    /// bad pick is refused at pick time rather than at save time;
    /// demo mode keeps the file's path, as it always has.
    pub(crate) fn pick_my_profile_photo(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
            .set_title(crate::i18n::t("profile.my_change_photo"))
            .pick_file()
        else {
            return;
        };
        match self.my_profile_mode() {
            crate::profile::MyProfileMode::Live => match std::fs::read(&path) {
                Ok(bytes) if image::load_from_memory(&bytes).is_ok() => {
                    self.panels.my_profile.picked_photo = Some(bytes);
                    self.panels.my_profile.photo_removed = false;
                    self.panels.my_profile.photo_error = false;
                }
                _ => {
                    self.panels.my_profile.photo_error = true;
                }
            },
            _ => {
                self.panels.my_profile.photo_path = Some(path.to_string_lossy().into_owned());
            }
        }
    }

    /// Adopts the account's own profile as read back from the
    /// server: the editor's account truth, and the values the
    /// account surfaces show. A save in flight is resolved by the
    /// read-back (the backend re-reads after every save), so it
    /// completes with the saved notice. A read-back landing while
    /// the user is mid-edit updates the account truth but never
    /// the buffers: what they typed stays theirs until they save
    /// or the panel closes. The settings cache follows the
    /// adopted values only for a real session: a test-mode
    /// session's scripted profile is not the user's account and
    /// must not rewrite it (the same rule as
    /// [`App::apply_privacy_state`]).
    pub(super) fn apply_own_profile(&mut self, profile: backend::OwnProfile) {
        let account = crate::profile::AccountProfile {
            name: profile.name,
            jid: profile.jid,
            lid: profile.lid,
            about: profile.about,
            photo: profile.photo,
        };
        let was_saving = self.panels.my_profile.save_phase == crate::profile::SavePhase::Saving;
        let dirty = self.panels.my_profile.live_dirty();
        let changed = self.panels.my_profile.account.as_ref() != Some(&account);
        if was_saving {
            self.panels.my_profile.save_phase = crate::profile::SavePhase::Idle;
            self.panels.my_profile.adopt_account(account);
            self.shell.notice = Some(Notice::info(crate::i18n::t("profile.my_saved")));
        } else if !dirty {
            self.panels.my_profile.adopt_account(account);
        } else {
            self.panels.my_profile.account = Some(account);
        }
        if changed
            && !self.panels.my_profile.live_dirty()
            && self.session.live.as_ref().is_some_and(|s| !s.fake)
        {
            let _ = self.persist_settings();
        }
    }

    /// A profile save failed on the server: the panel shows the
    /// reason and the buffers revert to the account values the
    /// server kept. The reconciling read-back that follows lands
    /// on a clean editor and changes nothing.
    pub(super) fn apply_own_profile_save_failed(&mut self, message: String) {
        if self.panels.my_profile.save_phase != crate::profile::SavePhase::Saving {
            return;
        }
        self.panels.my_profile.save_phase = crate::profile::SavePhase::Failed(message);
        if let Some(account) = self.panels.my_profile.account.clone() {
            self.panels.my_profile.adopt_account(account);
        }
    }

    /// Adopts the account-wide default disappearing timer the
    /// server pushed (a change made on another device, the phone
    /// included). The control is a local value loaded from the
    /// settings file at startup; without this adoption a default
    /// changed on the phone and the value this client applies to
    /// new chats silently disagree, in the exposing direction
    /// both ways. There is no fetch for the account default (the
    /// library offers only the set), so this push is the only
    /// reconciliation channel, the same server-wins rule as
    /// [`App::apply_privacy_state`]. Demo mode never adopts.
    pub(super) fn apply_default_disappearing_timer(&mut self, duration_secs: u32) {
        if self.session.live_mode && duration_secs != self.settings.default_ephemeral_secs {
            self.settings.default_ephemeral_secs = duration_secs;
            let _ = self.persist_settings();
        }
    }

    /// Adopts a link-previews preference app-state sync
    /// reported (changed on another device, or the account
    /// state from a full sync): the reported value wins over
    /// the persisted toggle and is persisted in turn. The
    /// synced marker is set to the adopted value, so adopting
    /// never sends the value back to the backend.
    pub(super) fn apply_link_previews_changed(&mut self, enabled: bool) {
        self.settings.link_previews_synced = Some(enabled);
        if self.session.live_mode && enabled != self.settings.link_previews {
            self.settings.link_previews = enabled;
            let _ = self.persist_settings();
        }
    }

    /// Persists the blocked-chat set to its home, the encrypted
    /// archive store. (In the plaintext settings file it would
    /// sit as FNV-1a hashes of phone-number JIDs, reversible by
    /// dictionary over the phone-number space.) No live session
    /// (demo mode, or the
    /// archive failed to open) means no persisted copy: the set
    /// then lives in memory for the session, and in live mode
    /// the server's connect-time blocklist re-seeds it anyway.
    pub(crate) fn persist_blocked_chats(&self) {
        if let Some(store) = self.session.live.as_ref().and_then(|s| s.store.as_ref()) {
            let mut ids: Vec<u64> = self.session.blocked_chats.iter().copied().collect();
            ids.sort_unstable();
            let _ = store.set_blocked_chats(&ids);
        }
    }

    /// Names this session already knows for people, keyed by
    /// JID: the titles of 1:1 chats (the push name the chat list
    /// resolved for that partner) and the sender names carried
    /// on mirrored messages. Built once per member/request
    /// fetch so resolving a whole list stays a single pass over
    /// the mirror. A chat title that is just the partner's own
    /// number (the fallback when no push name was ever seen) is
    /// not a name and is skipped.
    pub(super) fn known_person_names(&self) -> HashMap<String, String> {
        let mut names: HashMap<String, String> = HashMap::new();
        let Some(session) = &self.session.live else {
            return names;
        };
        for (chat_id, jid) in &session.jids {
            let Some(chat) = self.chatlist.chats.iter().find(|c| c.id == *chat_id) else {
                continue;
            };
            if chat.kind != ChatKind::Dm {
                continue;
            }
            let title = chat.title.trim();
            if !title.is_empty() && title != jid_user_part(jid) {
                names.insert(jid.clone(), chat.title.clone());
            }
        }
        for messages in session.messages.values() {
            for (_, msg) in messages {
                let Some(name) = &msg.sender else { continue };
                if name.trim().is_empty() {
                    continue;
                }
                if let Some(jid) = self.session.sender_jids.get(&msg.id) {
                    names.entry(jid.clone()).or_insert_with(|| name.clone());
                }
            }
        }
        names
    }

    /// Resolves backend member rows into renderable rows (see
    /// [`crate::state::MemberRow`]): the label is the best name
    /// available for the participant and the detail the number
    /// line. Backend addresses pass through untouched; they are
    /// command targets, never labels.
    pub(super) fn resolve_member_rows(
        &self,
        members: Vec<backend::GroupMemberRow>,
    ) -> Vec<crate::state::MemberRow> {
        let known = self.known_person_names();
        members
            .into_iter()
            .map(|(address, name, admin, member_label)| {
                let (label, named) = resolve_person_label(&name, &address, &known);
                crate::state::MemberRow {
                    detail: member_detail(&address, named),
                    address,
                    label,
                    admin,
                    member_label,
                }
            })
            .collect()
    }

    /// Resolves backend join-request rows into (jid, label)
    /// rows, with the same label rule as member rows.
    pub(super) fn resolve_request_rows(
        &self,
        requests: Vec<(String, String)>,
    ) -> Vec<(String, String)> {
        let known = self.known_person_names();
        requests
            .into_iter()
            .map(|(jid, name)| {
                let (label, _) = resolve_person_label(&name, &jid, &known);
                (jid, label)
            })
            .collect()
    }

    /// Applies a read-receipts toggle change from the Privacy
    /// page. The local flag flips at once so the toggle shows
    /// the choice, the choice is persisted, and in live mode
    /// the account setting follows via SetPrivacy: the library
    /// reads that account setting when it builds receipts, so
    /// turning receipts off takes effect there, in the
    /// downgrade to read-self receipts for direct chats. The
    /// backend answers a successful change with a fresh PrivacyState, which
    /// [`App::apply_privacy_state`] adopts as confirmation; a
    /// failure surfaces as a notice and the same fetch re-adopts
    /// the value the server kept, so the toggle never keeps
    /// claiming a state the server rejected.
    pub(crate) fn set_read_receipts(&mut self, on: bool) {
        if self.session.live_mode {
            // Dispatch first: the local flip and
            // its persist happen only on success. Demo mode
            // has no dispatch and keeps the local flip below.
            if !self.send_backend_outcome(BackendCommand::SetPrivacy {
                category: "readreceipts".to_owned(),
                value: if on { "all" } else { "none" }.to_owned(),
            }) {
                return;
            }
        }
        self.settings.read_receipts = on;
        let _ = self.persist_settings();
    }

    /// Cycles one account-privacy row on the Privacy page to its
    /// next audience and sends it to the account. The displayed
    /// value is not touched here: it comes from `privacy_state`,
    /// which only a fresh fetch updates, on success and on failure
    /// alike (the backend re-asserts the fetched state after a
    /// rejected change), so the page never claims a value the
    /// server did not take.
    pub(crate) fn cycle_privacy(&mut self, category: &str) {
        let current = self.session.privacy_state.get(category).cloned().unwrap_or_default();
        let Some(next) = next_privacy_audience(category, &current) else {
            return;
        };
        if self.session.live_mode {
            self.send_backend(BackendCommand::SetPrivacy {
                category: category.to_owned(),
                value: next.to_owned(),
            });
        }
    }

    /// Sets one account-privacy category to a picked audience
    /// (the Privacy page's radio pickers). Like the cycle, the
    /// displayed value is not touched here: it comes from
    /// `privacy_state`, which only a fresh fetch updates, so
    /// the page never claims a value the server did not take.
    pub(crate) fn set_privacy(&mut self, category: &str, value: &str) {
        if self.session.live_mode {
            self.send_backend(BackendCommand::SetPrivacy {
                category: category.to_owned(),
                value: value.to_owned(),
            });
        }
    }

    /// The radio pickers' entry point for setting a category:
    /// leaving `contact_blacklist` for a plain audience is the
    /// one step that destroys data this client cannot restore:
    /// the value names an exception list configured on the
    /// phone, and replacing it with a plain audience discards
    /// the association with that list (the backend refuses to
    /// set the list back without its contacts). That step asks
    /// first, through the same confirmation the other
    /// destructive actions use, naming the picked audience as
    /// the confirmation's target; every other pick is a
    /// reversible value-to-value change and sets at once.
    pub(crate) fn request_set_privacy(&mut self, category: &str, value: &str, label: &str) {
        let current = self.session.privacy_state.get(category).cloned().unwrap_or_default();
        if current == "contact_blacklist" && value != "contact_blacklist" {
            self.shell.ui_confirm = Some(crate::state::UiConfirm::ReplaceExceptionList {
                category: category.to_owned(),
                label: label.to_owned(),
                target: Some(value.to_owned()),
            });
            return;
        }
        self.set_privacy(category, value);
    }

    /// Records a real read action in the selected chat (the
    /// conversation screen calls this when the newest messages
    /// are presented at the bottom of the focused window, the
    /// user scrolls to them, focuses or types in the composer,
    /// or sends a reply) and immediately flushes any pending read receipts
    /// for it. Returns how many messages were marked read with
    /// per-message receipts; the read-state sync itself (the
    /// MarkChatRead patch and the local badge zero) is reported
    /// separately by [`App::mark_selected_chat_read`], which
    /// performs both whenever the chat stands unread, whether
    /// or not any receipt is queued.
    pub(crate) fn note_read_engagement(&mut self) -> usize {
        let chat_id = self.chatlist.selected_chat;
        if let Some(session) = &mut self.session.live {
            session.engaged_chats.insert(chat_id);
        }
        self.mark_selected_chat_read()
    }

    /// Marks the selected live chat's unread incoming messages as
    /// read. The gate is the read-by-action rule: the user must
    /// have performed a real read action in this chat since the
    /// pending messages arrived. Without engagement the pending
    /// protocol ids stay queued and nothing is sent: selection
    /// changes, screen switches and passive arrivals all call
    /// this and all stop at the gate. Returns how many messages
    /// were marked.
    ///
    /// Two things go out on a mark. The app-state patch
    /// (MarkChatRead) always goes: it syncs the read state to
    /// the account's own other devices, so the phone stops
    /// showing the chat as unread; the read-receipts privacy
    /// toggle does not gate it, because the toggle governs ticks
    /// shown to other people, not state shared between the
    /// user's own devices. The per-message receipts (MarkAsRead)
    /// always go too: suppressing them here when the toggle is
    /// off would also suppress the read-self sync the library
    /// sends in their place for direct chats, and group
    /// receipts are never downgraded at all. The library holds
    /// the account's receipts setting and performs the
    /// read-self downgrade for direct chats itself, so the
    /// toggle's only job here is keeping the account setting
    /// current (see [`App::set_read_receipts`]).
    pub(crate) fn mark_selected_chat_read(&mut self) -> usize {
        let chat_id = self.chatlist.selected_chat;
        let engaged =
            self.session.live.as_ref().is_some_and(|s| s.engaged_chats.contains(&chat_id));
        if !self.session.live_mode || !engaged {
            return 0;
        }
        let Some(session) = &self.session.live else {
            return 0;
        };
        let Some(jid) = session.jids.get(&chat_id).cloned() else {
            return 0;
        };
        // The queue is only peeked here: the
        // drain, the engagement spend and the badge zero
        // below are local changes that land only once every
        // dispatch has left, because on a dead channel the
        // receipts could never be re-earned while the mirror
        // and the archive permanently said read.
        let protocol_ids: Vec<String> =
            self.session.unread_live.get(&chat_id).cloned().unwrap_or_default();
        // The read-state sync is decoupled from the receipt
        // queue: the badge is a stored,
        // protocol-seeded counter that survives restarts,
        // while the queue holds only this session's new-push
        // protocol ids, so after a restart the badge can stand
        // (seeded at link, restored from the archive) with an
        // empty queue. Gating the patch and the local zero on
        // the queue made such a count impossible to clear from
        // this client. The patch and the zero therefore run
        // whenever the chat stands unread or receipts are
        // queued; the per-message receipts below send only
        // for the queued ids, which may legitimately be none.
        // A chat that stands read with an empty queue sends
        // nothing at all.
        let badge = self.chatlist.chats.iter().find(|c| c.id == chat_id).map_or(0, |c| c.unread);
        if protocol_ids.is_empty() && badge == 0 {
            // Nothing dispatches, so nothing can fail: the
            // engagement is spent by this mark, as before, so
            // messages that arrive later need a fresh action
            // before their receipts go out.
            if let Some(session) = &mut self.session.live {
                session.engaged_chats.remove(&chat_id);
            }
            return 0;
        }
        let count = protocol_ids.len();
        if !self.send_backend_outcome(BackendCommand::MarkChatRead { chat_jid: jid.clone() }) {
            return 0;
        }
        if !protocol_ids.is_empty() && jid.ends_with("@g.us") {
            // A group receipt names the message sender as its
            // participant, and one receipt stanza carries one
            // participant, so the queue goes out grouped by
            // sender: one MarkAsRead per author, in first-seen
            // order. A message whose sender was never recorded
            // groups under no sender, the shape the receipt had
            // before senders were tracked.
            let mut by_sender: Vec<(Option<String>, Vec<String>)> = Vec::new();
            for pid in protocol_ids {
                let sender = self.session.sender_jids.get(&message_id(&jid, &pid)).cloned();
                match by_sender.iter_mut().find(|(s, _)| *s == sender) {
                    Some((_, ids)) => ids.push(pid),
                    None => by_sender.push((sender, vec![pid])),
                }
            }
            for (sender_jid, message_ids) in by_sender {
                if !self.send_backend_outcome(BackendCommand::MarkAsRead {
                    chat_jid: jid.clone(),
                    sender_jid,
                    message_ids,
                }) {
                    return 0;
                }
            }
        } else if !protocol_ids.is_empty()
            && !self.send_backend_outcome(BackendCommand::MarkAsRead {
                chat_jid: jid,
                sender_jid: None,
                message_ids: protocol_ids,
            })
        {
            return 0;
        }
        // Every dispatch left, so the local changes land:
        // the queue drains and the engagement is spent by
        // this mark, so messages that arrive later need a
        // fresh action before their receipts go out.
        self.session.unread_live.remove(&chat_id);
        if let Some(session) = &mut self.session.live {
            session.engaged_chats.remove(&chat_id);
        }
        // The local zero lands here, inside the engagement
        // path, rather than depending on the caller's receipt
        // count: the badge is cleared and persisted through
        // the same apply the server read path uses, so an
        // engagement that sent only the patch (empty queue)
        // still clears the standing count in the mirror and
        // the archive. A caller that also applies the zero on
        // a positive receipt count applies the same value
        // twice, which is a no-op.
        self.apply_chat_read_changed(chat_id, true, 0);
        count
    }
}
