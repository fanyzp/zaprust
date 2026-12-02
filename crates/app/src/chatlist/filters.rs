use crate::state::App;
use core::filter::{filter_chats, ChatFilter};
use core::model::{Chat, ChatKind};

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
