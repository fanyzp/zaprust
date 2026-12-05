//! The contract's data types: everything a [`BackendCommand`]
// ! carries in and a [`BackendEvent`] carries out, in the app's ! own terms.

/// One person's answer to an event invitation. Responses are encrypted per responder under the event's creation secret; the app aggregates the decrypted answers into the tallies on [`LiveMessageKind::Event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EventRsvp {
    /// Attending.
    Going,
    /// Undecided.
    Maybe,
    /// Not attending.
    NotGoing,
}

/// The signed-in account's own profile, as read back from the server: the
/// values other people see, not a local copy. Emitted in
/// [`BackendEvent::OwnProfile`] when the account connects, when the UI asks
/// with [`BackendCommand::FetchOwnProfile`], and again after every
/// [`BackendCommand::UpdateOwnProfile`] (the post-change re-read is what
/// reconciles the UI with the state the server actually kept).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnProfile {
    /// The account's push name (display name).
    pub name: String,
    /// The account's own phone-number JID, in the non-AD form the chat list
    /// addresses DM chats by. The app needs the exact address to tell the
    /// self chat apart from a contact saved under the account's own name; a
    /// name comparison cannot make that distinction. Empty when the backend
    /// does not know the address yet (or a value was built without one).
    pub jid: String,
    /// The account's own LID, in the same non-AD form, or
    /// empty when the account has none known. A self chat can
    /// be addressed under the LID instead of the phone-number
    /// JID, so the app matches against both forms.
    pub lid: String,
    /// The account's About / text status (empty when unset).
    pub about: String,
    /// The account's current profile picture as encoded image
    /// bytes, or `None` when the account has no picture (or its bytes could not be downloaded).
    pub photo: Option<Vec<u8>>,
}

/// One business category on a business profile, as the
/// protocol reports it: a stable id and its display name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveBusinessCategory {
    /// Category id (the value profile updates carry).
    pub id: String,
    /// Display name.
    pub name: String,
}

/// One day's opening hours on a business profile. `mode` is the wire
/// spelling: `open_24h`, `specific_hours`, `appointment_only`, or a closed
/// day carries the mode the server sent; an unrecognized mode rides
/// through verbatim so nothing the server said is silently rewritten.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveBusinessDayHours {
    /// Day name as the wire spells it (`monday` to `sunday`).
    pub day: String,
    /// Hour mode, wire spelling (see the type docs).
    pub mode: String,
    /// Opening time, minutes past local midnight (`specific_hours` only).
    pub open_minutes: Option<u32>,
    /// Closing time, minutes past local midnight
    /// (`specific_hours` days only).
    pub close_minutes: Option<u32>,
}

/// A business profile as the protocol reports it, for a business account
/// (another contact's, or the account's own). An account with no business
/// profile answers `None` at the command that asked, never an empty one of
/// these: the distinction is the answer, not a gap in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveBusinessProfile {
    /// Free-text description (empty when the business set
    /// none).
    pub description: String,
    /// Contact email, when stated.
    pub email: Option<String>,
    /// Websites, in the profile's own order.
    pub websites: Vec<String>,
    /// Categories the business filed itself under.
    pub categories: Vec<LiveBusinessCategory>,
    /// Street address, when stated.
    pub address: Option<String>,
    /// IANA timezone of the opening hours, when stated.
    pub hours_timezone: Option<String>,
    /// Opening hours by day (only the days the profile
    /// states; a day absent here has no stated hours).
    pub hours: Vec<LiveBusinessDayHours>,
}

/// The opening-hours half of a business profile update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBusinessHoursUpdate {
    /// IANA timezone name; `None` omits it from the delta.
    pub timezone: Option<String>,
    /// Free-text note shown under the hours; `None` omits
    /// it from the delta.
    pub note: Option<String>,
    /// One entry per opening range; a day with two ranges
    /// appears twice.
    pub days: Vec<LiveBusinessDayHours>,
}

/// A delta to the account's own business profile, in the
/// protocol's own shape: an outer `None` leaves the field
/// untouched, `Some(None)` (text fields) or an empty list
/// (list fields) clears it, and `Some(Some(text))` sets it.
/// Only the fields the user actually changed are set by
/// the caller, so a save can never clear a field the form did not show.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveBusinessProfileUpdate {
    /// Description delta.
    pub description: Option<Option<String>>,
    /// Email delta.
    pub email: Option<Option<String>>,
    /// Address delta.
    pub address: Option<Option<String>>,
    /// Websites replacement (`Some` replaces the whole
    /// list; an empty list clears it).
    pub websites: Option<Vec<String>>,
    /// Category id replacement (`Some` replaces the whole
    /// set with these ids; an empty list clears it). The
    /// ids come from the profile's own current categories:
    /// the protocol offers no category directory to a
    /// linked device, so new categories cannot be offered.
    pub categories: Option<Vec<String>>,
    /// Opening-hours replacement.
    pub hours: Option<LiveBusinessHoursUpdate>,
}

/// One product in a business catalog. Only `id` is
/// guaranteed by the server; every other field is optional
/// because the server omits rather than blanks.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveProduct {
    /// Product id.
    pub id: String,
    /// Display name.
    pub name: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Price in thousandths of the currency unit
    /// (`1990` is 1.99), exact as the server sent it.
    pub price_amount_1000: Option<i64>,
    /// Sale price, same scale, while a sale runs.
    pub sale_amount_1000: Option<i64>,
    /// ISO 4217 currency code of the prices.
    pub price_currency: Option<String>,
    /// Availability, wire spelling (`IN_STOCK`,
    /// `OUT_OF_STOCK`, `AVAILABLE_FOR_ANOTHER_POSTCODE`, or a later spelling carried verbatim).
    pub availability: Option<String>,
    /// Whether the merchant hides this product from
    /// customers. Hidden products are in the catalog data
    /// but are not customer-facing; surfaces that present the catalog to browse it skip them.
    pub hidden: bool,
    /// Image URL at display dimensions, when the product
    /// has an image. The bytes are fetched separately ([`BackendCommand::FetchProductImage`]).
    pub image_url: Option<String>,
}

/// A named group of products within a catalog. The
/// products are a prefix of the collection (the protocol
/// returns the first page inline and offers no cursor
/// into a collection), so a collection whose product
/// count reaches the fetch limit may hold more than it
/// shows; the surface says so rather than dressing a prefix as the whole.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveCollection {
    /// Collection id.
    pub id: Option<String>,
    /// Display name.
    pub name: Option<String>,
    /// The inline products (a prefix; see the type docs).
    pub products: Vec<LiveProduct>,
}

/// One line item of an order, as a snapshot: the price is
/// what was quoted when the order was placed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveOrderItem {
    /// Product name.
    pub name: Option<String>,
    /// Unit price in thousandths of the currency unit.
    pub price_amount_1000: Option<i64>,
    /// ISO 4217 currency code of the price.
    pub price_currency: Option<String>,
    /// Quantity ordered.
    pub quantity: Option<i64>,
    /// The chosen variant as (dimension, value) pairs
    /// (size, colour, and the like); empty for a product with no variants.
    pub variant: Vec<(String, String)>,
}

/// An order's line items and totals, fetched on demand
/// for one order message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveOrder {
    /// Line items, in the order's own order.
    pub items: Vec<LiveOrderItem>,
    /// Subtotal in thousandths of the currency unit.
    pub subtotal_amount_1000: Option<i64>,
    /// Total in thousandths of the currency unit.
    pub total_amount_1000: Option<i64>,
    /// ISO 4217 currency code of the totals.
    pub currency: Option<String>,
}

/// One label definition, as app-state sync carries it.
/// Labels are account state: they sync between the phone
/// and every linked device, and a label's identity is its
/// id; the name and color are its current statement.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveLabel {
    /// Label id (an opaque index key, not a JID).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Color index into the label palette the official
    /// clients draw from. The index is the synced truth;
    /// rendering maps it through the app's palette table.
    pub color: i32,
    /// The predefined (built-in) label id this label instantiates, when it is one of the protocol's
    /// predefined labels.
    pub predefined_id: Option<i32>,
}

/// A label mutation that failed, carried on [`BackendEvent::LabelActionFailed`] so the app can roll
/// back exactly the apply it made. Mirrors the command payloads one to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelAction {
    /// A label create or rename/recolor (one upsert on the
    /// wire).
    Save {
        /// Label id.
        label_id: String,
        /// Attempted name.
        name: String,
        /// Attempted color index.
        color: i32,
    },
    /// A chat association change.
    SetChat {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// The association state attempted.
        labeled: bool,
    },
    /// A message association change.
    SetMessage {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// The association state attempted.
        labeled: bool,
    },
}

/// One synced business quick reply: a `/shortcut` and the
/// text it expands to. Account state, synced between the
/// phone and linked devices like labels; not related to any local text-expansion the app may offer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveQuickReply {
    /// Quick reply id (an opaque index key).
    pub id: String,
    /// The `/`-typed trigger, without the slash.
    pub shortcut: String,
    /// The expanded message text.
    pub message: String,
    /// Extra search terms the reply is indexed under.
    pub keywords: Vec<String>,
    /// Usage counter the official clients maintain.
    pub count: i32,
}

/// The quoted message a reply points at, carried on outgoing
/// `SendText` commands so the reply context reaches the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotedRef {
    /// Protocol ID of the quoted message.
    pub message_id: String,
    /// JID of the quoted message's author (in groups the original
    /// participant; in direct chats the other party).
    pub sender_jid: Option<String>,
    /// Short text excerpt of the quoted body for the preview.
    pub excerpt: String,
    /// The chat the quoted message lives in, when that is not
    /// the chat the reply is sent to: a reply to a status quotes
    /// a message whose home is `status@broadcast` while the
    /// reply itself is sent to the author's direct chat. The
    /// outgoing builder stamps it on the quote context (the
    /// protocol's cross-chat quote marker); `None` for an
    /// ordinary same-chat quote, which carries no marker.
    pub remote_jid: Option<String>,
}

/// Mints a protocol message ID in the exact shape the protocol
/// library itself generates ("3EB0" followed by 18 upper-case
/// hex characters, 22 in total): the app mints the ID at compose
/// time, files its local echo under it, and hands it to the
/// backend on the send command, so the echo, the wire stanza and
/// every later receipt name one ID from birth. A retry of a
/// failed send reuses the same ID, which is what makes a retry
/// after a post-write timeout idempotent: the recipient dedupes
/// on the ID. The library accepts a caller-chosen ID through its
/// send options and validates only that it is non-empty, so the
/// shape here is about being indistinguishable from a
/// library-minted ID on the wire, not about passing a check.
/// The entropy mixes the OS-seeded standard hasher state with a
/// process-wide counter, the wall clock and the process ID: the
/// counter alone guarantees two IDs minted in the same nanosecond
/// differ, and the seeded hash keeps the bytes unpredictable
/// without a new randomness dependency for this crate.
#[must_use]
pub fn mint_message_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let state = std::collections::hash_map::RandomState::new();
    let mut first = state.build_hasher();
    first.write_u64(counter);
    first.write_u128(nanos);
    first.write_u32(std::process::id());
    let a = first.finish();
    let mut second = state.build_hasher();
    second.write_u64(a ^ counter.rotate_left(17));
    second.write_u128(nanos ^ u128::from(a));
    let b = second.finish();
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    let mut bytes = [0u8; 9];
    bytes[..8].copy_from_slice(&a.to_be_bytes());
    bytes[8] = b.to_be_bytes()[0];
    let mut id = String::with_capacity(22);
    id.push_str("3EB0");
    for byte in bytes {
        id.push(HEX_UPPER[(byte >> 4) as usize] as char);
        id.push(HEX_UPPER[(byte & 0x0F) as usize] as char);
    }
    id
}

/// The kind of rich content a live message carries.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LiveMessageKind {
    /// Plain text (body in [`LiveMessage::body`]).
    Text,
    /// A poll.
    Poll {
        /// Poll question.
        question: String,
        /// (label, votes) pairs.
        options: Vec<(String, u32)>,
        /// Whether several options may be selected.
        multiple: bool,
        /// Indices I voted for.
        my_votes: Vec<usize>,
        /// Quiz: the correct option index, when known.
        correct: Option<usize>,
    },
    /// An event: a named gathering with a start, an optional
    /// end, and responses from the invited. The tallies are
    /// the app's aggregation of the per-responder ballots on
    /// [`LiveMessage::event_ballots`] (last response wins,
    /// like poll ballots); the backend reports responses, it does not keep tally state.
    Event {
        /// Event name.
        name: String,
        /// Free-text details (may be empty).
        description: String,
        /// Start, unix seconds (0 when the payload stated none).
        start_time: i64,
        /// End, unix seconds (0 when the event has no end).
        end_time: i64,
        /// Place label the payload states (may be empty). A
        /// label, not a map point: the payload's place name or
        /// address, or its formatted coordinates when that is all it states.
        location: String,
        /// Join/call link (may be empty).
        join_link: String,
        /// The event is a scheduled call.
        scheduled_call: bool,
        /// Extra guests are allowed.
        extra_guests: bool,
        /// The organizer cancelled the event.
        canceled: bool,
        /// My current response, when I have answered.
        my_rsvp: Option<EventRsvp>,
        /// Responses counted Going.
        going: u32,
        /// Responses counted Maybe.
        maybe: u32,
        /// Responses counted Not going.
        not_going: u32,
    },
    /// A shared location.
    Location {
        /// Place name / address label.
        name: String,
        /// Latitude.
        latitude: f64,
        /// Longitude.
        longitude: f64,
    },
    /// An order placed with a business. The id and token
    /// are the capability the order-details fetch needs:
    /// an order cannot be read without the message that
    /// announced it. The message body carries the order's
    /// own words (its message or title) as usual.
    Order {
        /// Order id from the payload.
        order_id: String,
        /// Per-order token from the payload (may be empty
        /// when the payload carried none; the details fetch
        /// then has nothing to authorize with and the card offers no fetch).
        token: String,
        /// Number of items the payload states.
        item_count: u32,
        /// Total in thousandths of the currency unit, as
        /// the payload states it (0 when it states none).
        total_amount_1000: i64,
        /// ISO 4217 currency code of the total.
        currency: String,
        /// Order status, wire spelling (`INQUIRY`,
        /// `ACCEPTED`, `DECLINED`; empty when unstated).
        status: String,
    },
    /// A shared contact card.
    Contact {
        /// Contact display name.
        name: String,
        /// Phone/JID label.
        phone: String,
    },
    /// A received carousel template (render-only).
    Carousel {
        /// Body text above the cards.
        body: String,
        /// The cards.
        cards: Vec<LiveCard>,
    },
    /// A message with quick-reply buttons. The body text is in
    /// [`LiveMessage::body`]; the buttons carry the wire's own
    /// ids, because an answer must name the button it picks.
    Buttons {
        /// Footer line under the body (may be empty).
        footer: String,
        /// The buttons, in wire order.
        buttons: Vec<LiveButton>,
        /// Which wire family the message arrived as; the
        /// answer proto differs per family. Defaulted so
        /// rows archived before the field existed still
        /// read back.
        #[serde(default)]
        flavor: LiveButtonsFlavor,
    },
    /// A list message: a title, a body (in [`LiveMessage::body`]), and sections of pickable rows.
    /// An answer names the row it picks by id.
    ListMsg {
        /// Description under the title (may be empty).
        description: String,
        /// Label of the button that opens the list on a phone.
        button_label: String,
        /// Footer line (may be empty).
        footer: String,
        /// The sections, in wire order.
        sections: Vec<LiveListSection>,
    },
    /// A media message (photo, video, voice, document, sticker).
    /// The bytes are not carried; they can be fetched on demand
    /// through the download command while the session lasts.
    Media {
        /// Which media kind.
        media: MediaKind,
        /// Caption or file name (may be empty).
        caption: String,
        /// Duration in seconds for video/voice (0 otherwise).
        seconds: u32,
        /// Announced size in bytes (0 when unknown).
        size_bytes: u64,
    },
    /// Another media type, summarized by its label (e.g. `"[photo]"`).
    Other(String),
    /// A message this client cannot render: the payload was
    /// received and understood well enough to name, but no
    /// renderer exists for its content. The string is the
    /// truthful label of the payload kind (the same wording
    /// [`LiveMessageKind::Other`] carries); the app files it as
    /// a real message bubble with an explicit not-supported
    /// line, never as a system notice, because it is a message
    /// someone sent, with a sender and a timestamp.
    Unsupported(String),
    /// A message whose content could not be decrypted on the
    /// wire (the failure mode said to show a placeholder). It
    /// carries no content at all: no body, nothing to quote,
    /// copy, or search. The app renders the standard
    /// undecryptable placeholder in its place, and a later
    /// successful decryption upserts the real message over it under the same protocol id.
    Unavailable,
    /// An official notice the service placed in the
    /// conversation: a history-sync stub entry whose stub type
    /// is one of the notice types (the encryption notice, the
    /// business-platform disclosures, the Meta AI
    /// disclosure). The body carries the notice's own text,
    /// composed from the stub type at translation time. It is
    /// not a participant message: no sender, no quoting, no
    /// reactions, and it never counts as unread.
    Notice(LiveNoticeKind),
}

/// Which official notice a [`LiveMessageKind::Notice`]
/// carries: the card's tone and icon follow the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LiveNoticeKind {
    /// The end-to-end encryption notice (stub types
    /// `E2E_ENCRYPTED` and `E2E_ENCRYPTED_NOW`).
    Encryption,
    /// The business-platform disclosure (the `BIZ_*` privacy
    /// mode and intro stubs and the verified `BLUE_MSG_*`
    /// family): the business uses a service from Meta or
    /// other companies to manage the chat.
    Business,
    /// The Meta AI disclosure (the `BIZ_BOT_*` messaging
    /// stubs): AI receives and generates messages for the
    /// business.
    MetaAi,
    /// The one-time passcode notice: the business content
    /// placeholder whose type is `MASK_LINKED_DEVICES` (the
    /// service withheld the message's content from linked
    /// devices). Unlike the stub notices this one is a real
    /// message in the stream, with a sender and a timestamp,
    /// and renders in the incoming-bubble silhouette.
    OneTimeCode,
}

/// Media kinds carried by [`LiveMessageKind::Media`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MediaKind {
    /// Still image.
    Photo,
    /// Video clip.
    Video,
    /// Voice note / audio.
    Voice,
    /// An audio file (a song, a recording sent as a file): the
    /// wire audio payload whose `ptt` flag is not set. It is a
    /// file with a duration, not a voice note: no waveform bubble, no voice-note styling.
    Audio,
    /// File/document.
    Document,
    /// Sticker.
    Sticker,
}

/// Which wire family a [`LiveMessageKind::Buttons`] message
/// arrived as. A quick-reply answer is a different proto per
/// family (a buttons response, a template button reply, an
/// interactive response), so the send path must know which
/// family it is answering; the rendering is the same for all
/// three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LiveButtonsFlavor {
    /// A `buttonsMessage`: answered with a buttons response.
    #[default]
    Buttons,
    /// A hydrated template message: answered with a template
    /// button reply (which also names the button's index).
    Template,
    /// An `interactiveMessage` carrying a native-flow button
    /// set: answered with an interactive response.
    Interactive,
}

/// What activating a [`LiveButton`] does when it is more than
/// a quick reply: business template buttons carry their action
/// with them (a link to open, a number to call, a code to
/// copy), where a plain quick reply carries only the id an answer names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LiveButtonAction {
    /// Open this URL with the system handler.
    Url(String),
    /// Hand this phone number to the system handler.
    Call(String),
    /// Copy this code to the clipboard.
    CopyCode(String),
}

/// One quick-reply button of a [`LiveMessageKind::Buttons`]
/// message: the wire id an answer names, and the label shown.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveButton {
    /// The button's wire id (an answer names it).
    pub id: String,
    /// The label shown on the button.
    pub text: String,
    /// The button's position in the wire button list it
    /// arrived in, counted before any button was dropped
    /// (an unknown kind, an empty label): a template answer
    /// names the picked button by this index, so it must be
    /// the wire position, not the position among the
    /// buttons that survived translation. Defaulted so rows
    /// archived before the field existed still read back
    /// (they answer with index 0, as they did before).
    #[serde(default)]
    pub index: u32,
    /// The button's action payload, when it carries one;
    /// `None` is the plain quick reply an answer names by id.
    /// Defaulted so rows archived before the field existed still read back.
    #[serde(default)]
    pub action: Option<LiveButtonAction>,
}

/// One pickable row of a [`LiveMessageKind::ListMsg`] section.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveListRow {
    /// The row's wire id (an answer names it).
    pub id: String,
    /// The row's title.
    pub title: String,
    /// The row's description (may be empty).
    pub description: String,
}

/// One section of a [`LiveMessageKind::ListMsg`] message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveListSection {
    /// The section title (may be empty for a single section).
    pub title: String,
    /// The rows, in wire order.
    pub rows: Vec<LiveListRow>,
}

/// One archived plain-text message the app offers as group
/// history when adding members. The app builds these
/// from its own archive; the live backend rebuilds the wire
/// records from them and the library applies its own
/// eligibility policy (acknowledged plain text, inside the
/// sharing window, count-capped). Non-text messages are never
/// offered: the library would drop them anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryMessageRecord {
    /// Protocol message ID.
    pub id: String,
    /// Author JID (the group participant address); `None` for
    /// messages this account sent.
    pub author_jid: Option<String>,
    /// True when this account sent the message.
    pub from_me: bool,
    /// Unix timestamp (seconds).
    pub timestamp: i64,
    /// The message's plain text.
    pub body: String,
    /// JIDs the message mentions, in wire order.
    pub mentions: Vec<String>,
    /// Persisted delivery state for an outgoing message;
    /// `None` for incoming messages (held by this device, which the wire record states as read).
    pub delivery: Option<DeliveryState>,
}

/// The truthful outcome of a group history share, mapped from
/// the library's own outcome type. A share can fail after the
/// members were added; the two halves are always reported
/// separately, and nothing here claims a recipient read or received anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryShareReport {
    /// The bundle was accepted by the server with complete
    /// fanout; `messages` records were shared.
    Shared {
        /// How many history records the bundle carried.
        messages: usize,
    },
    /// No share was requested (nobody opted in).
    NotRequested,
    /// The library skipped the share; `reason` says why, in
    /// words (sharing disabled, no eligible messages, the sender may not share, and so on).
    Skipped {
        /// Why the share was skipped.
        reason: String,
    },
    /// The share failed. `retryable` is true when the backend kept the prepared share and a
    /// [`BackendCommand::RetryGroupHistoryShare`] can resume it without adding the members again.
    Failed {
        /// What failed, in words.
        error: String,
        /// Whether a retry can resume the prepared share.
        retryable: bool,
    },
}

/// One message reported to a group's admins, as the admin
/// fetch reports it. The reporting device may not
/// hold the named message; the entry names it by id either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedMessageEntry {
    /// The reported message's protocol id.
    pub message_id: String,
    /// JIDs of the members who reported it.
    pub reporters: Vec<String>,
}

/// One participant in a group or call-link call, as the call
/// engine's authoritative roster snapshot reports them. The
/// backend re-sends the whole roster on every change
/// ([`BackendEvent::CallParticipants`]); the app replaces its copy, never merges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallParticipant {
    /// The participant's JID.
    pub jid: String,
    /// The roster's state word for them ("connected",
    /// "ringing", "left", ...), in the protocol's own terms; empty when the roster carries none.
    pub state: String,
    /// Their hand is raised.
    pub hand_raised: bool,
    /// They are sharing their screen.
    pub sharing: bool,
}

/// One person waiting in a call's waiting room for the host to
/// let them in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallWaitingUser {
    /// The waiting person's JID.
    pub jid: String,
    /// Their phone number, when the waiting-room snapshot
    /// carries one alongside the JID.
    pub phone: Option<String>,
}

/// One in-call control a [`BackendEvent::CallControlFailed`]
/// can name: the command whose failure the event answers, so
/// the app rolls back exactly that control and no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallControl {
    /// [`BackendCommand::SendCallReaction`].
    Reaction,
    /// [`BackendCommand::SetCallApproval`].
    Approval,
    /// [`BackendCommand::AdmitWaitingUser`] or
    /// [`BackendCommand::DenyWaitingUser`].
    WaitingAdmit,
    /// [`BackendCommand::SetCallVideo`].
    Video,
    /// [`BackendCommand::SetCallHandRaised`].
    Hand,
    /// [`BackendCommand::InviteCallParticipant`].
    Invite,
}

/// One audio toggle a [`BackendEvent::CallAudioFailed`] can
/// name: the command whose failure the event answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallAudioControl {
    /// [`BackendCommand::SetCallMuted`].
    Mute,
    /// [`BackendCommand::SetCallSpeaker`].
    Speaker,
}

/// Lifecycle of a voice/video call, in the terms the app renders.
/// The real backend maps the protocol library's richer phase and event set onto these four.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallPhase {
    /// Outgoing: ringing at the peer.
    Ringing,
    /// Accepted, media path still being set up.
    Connecting,
    /// Media flowing; the duration counter runs.
    Active,
    /// Over. The event's reason says how it ended.
    Ended,
}

/// One card of a live carousel message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveCard {
    /// Card title.
    pub title: String,
    /// Card body.
    pub body: String,
    /// Image description, when present.
    pub image: Option<String>,
    /// Button labels (static).
    pub buttons: Vec<String>,
}

/// An OpenGraph preview attached to a live message. For real backends
/// it is read from the preview data embedded in the wire message
/// itself; the app never fetches preview data from the network. The fake backend scripts it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LivePreview {
    /// Page title.
    pub title: String,
    /// Page description.
    pub description: String,
    /// The URL.
    pub url: String,
    /// The preview image's own bytes (the sender's client
    /// embedded them in the message), when it carried any.
    /// The receiver never fetches the image itself.
    #[serde(default)]
    pub thumbnail: Option<Vec<u8>>,
}

/// Receipt kinds surfaced to the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptKind {
    /// Server accepted the message (single tick).
    Sent,
    /// Delivered to the recipient's device (double grey tick).
    Delivered,
    /// Read by the recipient (double blue tick).
    Read,
    /// Voice/video message played.
    Played,
    /// Read by the account holder on another of their own
    /// devices. The wire type does not always carry the
    /// self-ness (a plain `read` authored by the account
    /// itself means the same), so the library classifies by
    /// author and the backend surfaces its verdict as this
    /// kind: it is the live signal that a chat was read
    /// elsewhere, and the app adopts the named incoming messages as read from it.
    ReadSelf,
    /// Played by the account holder on another of their own
    /// devices; the played counterpart of [`ReceiptKind::ReadSelf`].
    PlayedSelf,
}

/// Persisted delivery state of an outgoing message, as synced
/// state (never a display constant). Ordered by rank: a stored state never moves backward.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]

pub enum DeliveryState {
    /// Filed locally as a send echo and not yet confirmed by the server.
    /// Only the app's own outbox writes this rung: it exists so a pending
    /// echo survives a restart as pending (to be reconciled by a later
    /// upsert or receipt carrying its protocol ID), never as if sent.
    Sending,
    /// The send was reported failed, which means unconfirmed,
    /// not never sent (see [`BackendEvent::MessageSendFailed`]).
    /// Like [`DeliveryState::Sending`] this rung sits below
    /// every confirmed state, so the first real evidence (an
    /// upsert, a receipt) advances the row out of it.
    Failed,
    /// Reached the server (one tick).
    Sent,
    /// Reached the recipient device (two grey ticks).
    Delivered,
    /// Read by the recipient (two blue ticks).
    Read,
}

impl DeliveryState {
    /// Rank for monotonic merges (higher wins). The two local
    /// outbox rungs share rank 0: neither is evidence about the
    /// server, so neither may outrank or block a confirmed
    /// state, and a merge between them keeps the caller's
    /// current value (the exact local transitions between them
    /// go through the store's dedicated setter, not a merge).
    #[must_use]
    pub fn rank(self) -> u8 {
        match self {
            Self::Sending | Self::Failed => 0,
            Self::Sent => 1,
            Self::Delivered => 2,
            Self::Read => 3,
        }
    }
    /// The stronger of two states.
    #[must_use]
    pub fn max_opt(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(x), Some(y)) => Some(if x.rank() >= y.rank() { x } else { y }),
            (Some(x), None) => Some(x),
            (None, y) => y,
        }
    }
}

impl From<ReceiptKind> for DeliveryState {
    fn from(k: ReceiptKind) -> Self {
        match k {
            ReceiptKind::Sent => Self::Sent,
            ReceiptKind::Delivered | ReceiptKind::Played | ReceiptKind::PlayedSelf => {
                Self::Delivered
            }
            ReceiptKind::Read | ReceiptKind::ReadSelf => Self::Read,
        }
    }
}

/// Which kind of conversation a live chat is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveChatKind {
    /// One-to-one conversation.
    Dm,
    /// A group.
    Group,
    /// A channel / newsletter.
    Channel,
    /// A broadcast list (`<id>@broadcast`): a one-to-many
    /// list the account sends to. Not a DM: its title is never
    /// the raw list id, no contact/LID healing applies to it,
    /// and its preview names the message's author.
    Broadcast,
}

/// One completed call, as recorded in the call history. The app
/// builds a record when a call ends (or when a
/// [`BackendEvent::CallMissed`] arrives) and the archive store
/// persists it, so the Calls panel renders the same history after a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    /// Archive row ID, assigned by the store when the record is
    /// read back; 0 on a record that has not been persisted yet.
    pub id: u64,
    /// Protocol call identifier. Unique per call: the archive
    /// keeps the first record stored under an ID and ignores
    /// later duplicates, so a call reported through two paths
    /// (its end event and a missed-call event) is recorded once.
    pub call_id: String,
    /// Chat JID of the other party (the 1:1 chat with them).
    pub chat_jid: String,
    /// Whether the call asked for video.
    pub video: bool,
    /// True when this device placed the call.
    pub outgoing: bool,
    /// The call rang this account and was never answered here:
    /// it rang out, or the caller gave up. A call the user
    /// declined is recorded with this false: declining is an
    /// answer, and the entry renders as a normal incoming call with no duration.
    pub missed: bool,
    /// Talk time in seconds; 0 for calls that never connected.
    pub duration_secs: u32,
    /// When the call started (rang or was placed), unix seconds.
    pub started_at: i64,
}

/// A chat as the backend reports it (protocol-neutral).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChat {
    /// Chat JID (stable identity).
    pub jid: String,
    /// Display title.
    pub title: String,
    /// Conversation kind.
    pub kind: LiveChatKind,
    /// Preview of the latest message.
    pub preview: String,
    /// Who sent the preview message (groups), if known.
    pub preview_sender: Option<String>,
    /// Unix timestamp (seconds) of the latest message.
    pub timestamp: i64,
    /// Unread count as reported by the protocol. Like the
    /// timer, a message-arrival upsert does not learn it from
    /// the wire and reports 0, so the app keeps a known count
    /// across upserts that report 0; the app's message upserts
    /// own the increments, and read state changes made on the
    /// server arrive as [`BackendEvent::ChatReadChanged`]
    /// instead.
    pub unread: u32,
    /// Whether the payload that produced this upsert actually
    /// carried an unread count. A history conversation that
    /// omits its count reports 0 without knowing it, exactly
    /// like an arrival upsert; only a carried count is
    /// authoritative in the downward direction.
    pub unread_reported: bool,
    /// Archived (chat-actions state; the app mirrors it
    /// locally). Like mute, a message-arrival upsert does not
    /// learn it from the wire, so the app keeps a known archive
    /// state across upserts that report `false`; archive changes
    /// made on the server arrive as
    /// [`BackendEvent::ArchiveChanged`] instead.
    pub archived: bool,
    /// Locked (chat lock; the app hides the chat everywhere
    /// except the locked folder). Like archive, a
    /// message-arrival upsert does not learn it from the
    /// wire, so the app keeps a known lock state across
    /// upserts that report `false`; lock changes made on the
    /// server arrive as [`BackendEvent::LockChanged`]
    /// instead.
    pub locked: bool,
    /// Pinned to the top of the chat list. Like archive, a
    /// message-arrival upsert does not learn it from the wire,
    /// so the app keeps a known pin across upserts that report
    /// `false`; pin changes made on the server arrive as
    /// [`BackendEvent::PinChanged`] instead.
    pub pinned: bool,
    /// Disappearing-messages timer in seconds (`0` is off), as
    /// persisted in the archive. Message-arrival upserts do not
    /// learn the timer from the wire, so the app treats this
    /// field as authoritative only from the archive and from
    /// [`BackendEvent::DisappearingChanged`].
    pub ephemeral_secs: u32,
    /// Muted (notifications silenced), as persisted in the
    /// archive. Like the timer, a message-arrival upsert does
    /// not learn it from the wire, so the app keeps a known
    /// mute across upserts that report `false`; mute changes
    /// made on the server arrive as
    /// [`BackendEvent::MuteChanged`] instead.
    pub muted: bool,
    /// Unix second at which a timed mute ends; `0` when the
    /// chat is unmuted or muted indefinitely. Like `muted`, a
    /// message-arrival upsert does not learn it from the wire;
    /// mute changes made on the server arrive as
    /// [`BackendEvent::MuteChanged`] instead.
    pub mute_until: i64,
    /// For a group: the JID of its parent community group, when
    /// the group metadata names one. `None` for DMs, channels and
    /// groups outside a community.
    pub parent_jid: Option<String>,
    /// True when this group is itself a community parent group.
    pub is_parent: bool,
    /// True when this upsert arrived inside a history payload
    /// (the initial sync or an on-demand page). Its `unread`
    /// count is then the payload's own seed: the app records
    /// the chat as seeded so the payload's messages, which carry the same
    /// marker, do not increment the badge a second time. Live arrival
    /// upserts leave this false.
    pub from_history: bool,
}

/// A chat-level action from the chat-actions set (app-state sync).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAction {
    /// Move the chat to the archive.
    Archive,
    /// Move the chat back to the main list.
    Unarchive,
    /// Pin the chat to the top of the list.
    Pin,
    /// Unpin the chat.
    Unpin,
    /// Mute notifications indefinitely.
    Mute,
    /// Mute notifications until the given moment (unix milliseconds).
    MuteUntil(i64),
    /// Unmute notifications.
    Unmute,
    /// Move the chat into the account's locked chats folder (chat lock). Only
    /// the lock state syncs; the code that gates the folder is a local secret
    /// of the phone (and, in this client, of this app) and never travels.
    Lock,
    /// Move the chat back out of the locked chats folder.
    Unlock,
    /// Mark the chat as a favorite. Favorites are an account property
    /// carried by one app-state record holding the complete list, so the
    /// backend rewrites that whole list with this chat added; it refuses
    /// when this session has not received the account's favorites sync
    /// yet, because rewriting from an incomplete list would drop
    /// favorites set on other devices.
    Favorite,
    /// Remove the chat from the favorites, with the same whole-list
    /// rewrite and the same refusal as [`ChatAction::Favorite`].
    Unfavorite,
}

/// How long a message pin lasts, in the protocol's three
/// choices. Backend-neutral on purpose: the library's own pin
/// duration type never crosses the backend boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDuration {
    /// 24 hours.
    Hours24,
    /// 7 days.
    Days7,
    /// 30 days.
    Days30,
}

/// A group participant operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantOp {
    /// Add participants.
    Add,
    /// Remove participants.
    Remove,
    /// Promote participants to admin.
    Promote,
    /// Demote participants from admin.
    Demote,
}

/// The persistable CDN reference of one photo: everything needed
/// to re-download its bytes later, without the original protocol
/// message. The backend extracts it from the wire payload when a
/// photo arrives; the app archives it with the message, so a photo
/// stays fetchable after a restart (the session's protocol cache
/// alone would forget it). It carries the media key, so it belongs
/// in the encrypted archive only, and for a view-once photo it is
/// dropped once the single view has been spent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhotoRef {
    /// CDN path of the encrypted media.
    pub direct_path: String,
    /// Media decryption key (32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
    /// Announced plaintext size in bytes.
    pub file_length: u64,
}

/// The persistable CDN reference of one voice message: the same
/// re-download material as [`PhotoRef`], extracted from the wire
/// audio payload and archived with the message so a voice note
/// stays fetchable for playback after a restart. It carries the
/// media key, so it belongs in the encrypted archive only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoiceRef {
    /// CDN path of the encrypted media.
    pub direct_path: String,
    /// Media decryption key (32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
    /// Announced plaintext size in bytes.
    pub file_length: u64,
}

/// The persistable CDN reference of one video message: the same
/// re-download material as [`PhotoRef`], extracted from the wire
/// video payload and archived with the message so a video stays
/// fetchable for playback after a restart. It carries the media
/// key, so it belongs in the encrypted archive only, and for a
/// view-once video it is dropped once the single view has been
/// spent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VideoRef {
    /// CDN path of the encrypted media.
    pub direct_path: String,
    /// Media decryption key (32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
    /// Announced plaintext size in bytes.
    pub file_length: u64,
}

/// The persistable CDN reference of one video's hosted poster:
/// the full-size frame image the sender's client uploaded
/// alongside the video (VideoMessage fields 21-23), downloadable
/// on its own so a video whose payload carried no embedded
/// thumbnail (or only a tiny one) can still present its own
/// frame. The poster is encrypted under the video's own media
/// key, so the reference carries that key alongside the
/// thumbnail's path and digests; it belongs in the encrypted
/// archive only. The wire carries no plaintext length for the
/// poster, so none is stored: the download's integrity rests on
/// the digest pair, exactly as the library validates it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PosterRef {
    /// CDN path of the encrypted poster.
    pub direct_path: String,
    /// Media decryption key (the video's own, 32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted poster bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted poster bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
}

/// The persistable CDN reference of one sticker message: the same
/// re-download material as [`PhotoRef`], extracted from the wire
/// sticker payload and archived with the message so a sticker stays
/// fetchable for display after a restart. It carries the media
/// key, so it belongs in the encrypted archive only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StickerRef {
    /// CDN path of the encrypted media.
    pub direct_path: String,
    /// Media decryption key (32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
    /// Announced plaintext size in bytes.
    pub file_length: u64,
}

/// The persistable CDN reference of one document message: the
/// same re-download material as [`PhotoRef`], extracted from
/// the wire document payload and archived with the message so a
/// document received in an earlier session stays downloadable
/// after a restart (the session's protocol cache no longer
/// holds it then). It carries the media key, so it belongs in
/// the encrypted archive only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocumentRef {
    /// CDN path of the encrypted media.
    pub direct_path: String,
    /// Media decryption key (32 bytes).
    pub media_key: Vec<u8>,
    /// SHA-256 of the decrypted bytes (32 bytes).
    pub file_sha256: Vec<u8>,
    /// SHA-256 of the encrypted bytes (32 bytes).
    pub file_enc_sha256: Vec<u8>,
    /// Announced plaintext size in bytes.
    pub file_length: u64,
}

/// The forwarding counter at which WhatsApp labels a message
/// "Forwarded many times": its forwarding-limits help page
/// states a message forwarded through a chain of five or more
/// chats carries the label, and the protocol library's forward
/// preparation saturates the counter at the same threshold.
pub const FORWARDED_MANY_TIMES_THRESHOLD: u32 = 5;

/// A message as the backend reports it (protocol-neutral).
#[derive(Debug, Clone, PartialEq)]
pub struct LiveMessage {
    /// Protocol message ID (stable within its chat).
    pub id: String,
    /// Server-assigned content ID, set only for channel
    /// (newsletter) messages: channel reactions, channel poll
    /// votes and channel counter updates all key on it, never
    /// on the protocol ID. It is learned from channel history
    /// fetches and channel live updates; a channel message
    /// that arrived through the plain receive flow may not
    /// carry one until the next history fetch lands. `None`
    /// everywhere else.
    pub server_id: Option<u64>,
    /// Chat JID the message belongs to.
    pub chat_jid: String,
    /// Sender display name; `None` means "me".
    pub sender: Option<String>,
    /// Plain-text body. Non-text messages carry a typed summary
    /// from the backend (their caption, or a kind label such as
    /// "Photo"), never a bracketed placeholder.
    pub body: String,
    /// Unix timestamp (seconds).
    pub timestamp: i64,
    /// True when this device/account sent the message.
    pub from_me: bool,
    /// Rich content kind (text by default).
    pub kind: LiveMessageKind,
    /// (emoji, count) reaction summary.
    pub reactions: Vec<(String, u32)>,
    /// My own reaction, if any.
    pub my_reaction: Option<String>,
    /// Quoted message sender name, when this message quotes another.
    pub quoted_sender: Option<String>,
    /// Quoted message excerpt.
    pub quoted_body: Option<String>,
    /// Link preview the sender's client attached to the message,
    /// when the wire carried one. Never fetched by this client.
    pub link_preview: Option<LivePreview>,
    /// Whether the message was edited.
    pub edited: bool,
    /// The message arrived as a forward.
    pub forwarded: bool,
    /// The wire's forwarding counter for this message (the
    /// context info's `forwarding_score`): how many times the
    /// message had already been forwarded when it arrived. At
    /// [`FORWARDED_MANY_TIMES_THRESHOLD`] and above, WhatsApp
    /// labels the message "Forwarded many times". `0` for
    /// messages that are not forwards and for payloads that
    /// state no counter.
    pub forwarding_score: u32,
    /// Starred by me.
    pub starred: bool,
    /// Pinned in the chat by someone.
    pub pinned: bool,
    /// View-once media: render once, then it is gone.
    pub view_once: bool,
    /// JID of the message author (for reply context and group
    /// reactions; a display name is in `sender`).
    pub sender_jid: Option<String>,
    /// Unix second at which this message disappears, computed by
    /// the backend from the message timestamp plus the ephemeral
    /// expiration the wire carried. `0` means it never expires.
    pub expires_at: i64,
    /// For a photo message: the reference its bytes can be
    /// re-downloaded from (see [`PhotoRef`]). `None` for every
    /// other kind, and for photos whose wire payload did not
    /// carry a complete reference.
    pub photo_ref: Option<PhotoRef>,
    /// For a voice message: the reference its bytes can be
    /// re-downloaded from (see [`VoiceRef`]). `None` for every
    /// other kind, and for voice messages whose wire payload did
    /// not carry a complete reference.
    pub voice_ref: Option<VoiceRef>,
    /// For a video message: the reference its bytes can be
    /// re-downloaded from (see [`VideoRef`]). `None` for every
    /// other kind, and for video messages whose wire payload did
    /// not carry a complete reference.
    pub video_ref: Option<VideoRef>,
    /// For a video message: the JPEG thumbnail the sender's
    /// client embedded in the wire payload, a real frame of the
    /// video itself. This is the video's visual identity until
    /// its bytes are fetched and played; it is never generated
    /// locally. `None` for every other kind, and for videos
    /// whose payload carried no thumbnail.
    pub video_thumbnail: Option<Vec<u8>>,
    /// For a video message: the reference its hosted poster (the
    /// full-size frame image the sender's client uploaded
    /// alongside the video) can be downloaded from, when the
    /// wire payload carried one. The app fetches it when the
    /// payload carried no embedded thumbnail, so the tile can
    /// present the video's own frame instead of a neutral tile.
    /// `None` for every other kind, and for videos whose payload
    /// carried no complete poster reference.
    pub poster_ref: Option<PosterRef>,
    /// For a video message: the frame width the wire payload
    /// states (VideoMessage field 10). The video's own
    /// proportions, known before any thumbnail or byte fetch,
    /// so the tile can reserve the right shape from the start.
    /// `None` for every other kind, and for videos whose payload
    /// stated no dimensions.
    pub video_width: Option<u32>,
    /// For a video message: the frame height the wire payload
    /// states (VideoMessage field 9). See [`Self::video_width`].
    pub video_height: Option<u32>,
    /// For a voice message: the waveform preview bytes the
    /// sender's client computed from the actual audio and
    /// carried in the wire payload (AudioMessage field 19).
    /// This is the only waveform a received voice note may
    /// render; a payload without one renders a neutral flat
    /// form, never a locally invented shape. `None` for every
    /// other kind, and for voice notes whose payload carried
    /// no waveform.
    pub voice_waveform: Option<Vec<u8>>,
    /// For a poll message: the poll's creation secret, carried in
    /// the creation message's context info. Votes on the poll are
    /// encrypted under a key derived from this secret, so the
    /// backend needs it both to vote and to decrypt other people's
    /// votes. It travels on the message so the app can archive it
    /// with the poll (in its encrypted archive) and hand it back
    /// with [`BackendCommand::RegisterPollSecret`] in later
    /// sessions; without that, a poll from before the current
    /// session could neither be voted on nor tallied. `None` for
    /// every other kind, and for polls whose creation payload
    /// carried no secret.
    pub poll_secret: Option<Vec<u8>>,
    /// JIDs this message mentions (the wire's
    /// `context_info.mentioned_jid`, in wire order, deduplicated).
    /// The body carries the mentions as `@<number>` text; the app
    /// resolves each JID to a display name at render time from its
    /// name directory. Empty for messages that mention nobody.
    pub mentions: Vec<String>,
    /// For a photo message: the JPEG thumbnail the sender's client
    /// embedded in the wire payload, the photo itself at preview
    /// fidelity. The tile paints it immediately, before (and
    /// while) the full bytes are fetched. `None` for every other
    /// kind, and for photos whose payload carried no thumbnail.
    pub photo_thumbnail: Option<Vec<u8>>,
    /// For a sticker message: the reference its bytes can be
    /// re-downloaded from (see [`StickerRef`]). `None` for every
    /// other kind, and for stickers whose wire payload did not
    /// carry a complete reference.
    pub sticker_ref: Option<StickerRef>,
    /// For a video message: the sender's client marked the clip
    /// as a GIF (VideoMessage `gifPlayback`): it loops and wears
    /// no playback controls. `false` for every other kind.
    pub gif_playback: bool,
    /// For a sticker message: the sender's client marked the
    /// sticker animated (StickerMessage `isAnimated`). Its WebP
    /// carries frames; the tile wears an honest badge when it
    /// can only present the first frame. `false` for every
    /// other kind.
    pub sticker_animated: bool,
    /// For a sticker message: the sticker is a Lottie animation
    /// (StickerMessage `isLottie`). Its bytes are animation
    /// JSON, not an image; the tile presents the payload's own
    /// static frame ([`Self::sticker_thumbnail`]) with a badge
    /// instead of failing to decode the JSON as a picture.
    /// `false` for every other kind.
    pub sticker_lottie: bool,
    /// For a sticker message: the static PNG frame the sender's
    /// client embedded in the payload (StickerMessage
    /// `pngThumbnail`), the sticker's own still image. The tile
    /// paints it for a Lottie sticker, whose bytes are not an
    /// image at all. `None` for every other kind, and for
    /// stickers whose payload carried none.
    pub sticker_thumbnail: Option<Vec<u8>>,
    /// For a document message: the reference its bytes can be
    /// re-downloaded from (see [`DocumentRef`]). `None` for
    /// every other kind, and for documents whose wire payload
    /// did not carry a complete reference.
    pub document_ref: Option<DocumentRef>,
    /// For a document message: the file's own name as the
    /// sender's client stated it (DocumentMessage `fileName`,
    /// falling back to its `title`). The document model carries
    /// it in its own field; the kind's caption slot holds only
    /// the sender's caption. `None` for every other kind.
    pub document_name: Option<String>,
    /// For a document message: the page count the sender's
    /// client stated (DocumentMessage `pageCount`), when it
    /// stated one. `None` for every other kind.
    pub document_page_count: Option<u32>,
    /// For a document message: the JPEG thumbnail the sender's
    /// client embedded in the payload (DocumentMessage
    /// `jpegThumbnail`), the document's own preview image.
    /// `None` for every other kind, and for documents whose
    /// payload carried none.
    pub document_thumbnail: Option<Vec<u8>>,
    /// For a location message: the map snapshot the sender's
    /// client embedded in the payload (LocationMessage
    /// `jpegThumbnail`), a real picture of the place. `None`
    /// for every other kind, and for locations whose payload
    /// carried none.
    pub location_thumbnail: Option<Vec<u8>>,
    /// For a poll message: the JID of the poll's creator (the
    /// creation message's author). The vote encryption key is
    /// derived over the creator and voter JIDs, so the creator is
    /// part of the poll's crypto identity and is archived and
    /// re-registered together with [`LiveMessage::poll_secret`].
    /// `None` for every other kind.
    pub poll_creator: Option<String>,
    /// For a poll message: the latest known ballot per voter,
    /// `(voter JID, selected option indices)`, as aggregated by
    /// the app from [`BackendEvent::PollVote`] events. The
    /// backend never fills this in (it reports votes, it does not
    /// keep tally state); the archive carries it on the message
    /// so the app can reload it after a restart and keep applying
    /// last-vote-wins replacements instead of double-counting a
    /// voter whose earlier ballot it has forgotten.
    pub poll_ballots: Vec<(String, Vec<usize>)>,
    /// For an event message: the event's creation secret,
    /// carried in the creation message's context info.
    /// Responses to the event are encrypted under a key derived
    /// from this secret, so the backend needs it both to answer
    /// and to decrypt other people's answers. It travels on the
    /// message so the app can archive it with the event (in its
    /// encrypted archive) and hand it back with
    /// [`BackendCommand::RegisterEventSecret`] in later
    /// sessions; without that, an event from before the current
    /// session could neither be answered nor tallied. `None`
    /// for every other kind, and for events whose creation
    /// payload carried no secret.
    pub event_secret: Option<Vec<u8>>,
    /// For an event message: the JID of the event's creator
    /// (the creation message's author). The response encryption
    /// key is derived over the creator and responder JIDs, so
    /// the creator is part of the event's crypto identity and
    /// is archived and re-registered together with
    /// [`LiveMessage::event_secret`]. `None` for every other
    /// kind.
    pub event_creator: Option<String>,
    /// For an event message: the latest known response per
    /// responder, `(responder JID, response)`, as aggregated by
    /// the app from [`BackendEvent::EventResponse`] events. The
    /// backend never fills this in (it reports responses, it
    /// does not keep tally state); the archive carries it on the
    /// message so the app can reload it after a restart and keep
    /// applying last-response-wins replacements instead of
    /// double-counting a responder whose earlier answer it has
    /// forgotten.
    pub event_ballots: Vec<(String, EventRsvp)>,
    /// The sender's certified business name, when the payload
    /// states one (history sync carries it per message). A
    /// certified name is something every business account
    /// holds; it is a display name source, never by itself a
    /// verification badge.
    pub sender_verified_name: Option<String>,
    /// The envelope's server-asserted verification tier for
    /// the sender ("unknown", "low", "high"), when the
    /// envelope states one. Only the top tier is the
    /// verification badge; lower tiers and absence are not.
    pub sender_verified_level: Option<String>,
    /// Synced delivery state for an outgoing message, from the
    /// history status or a live receipt. `None` for incoming
    /// messages and for outgoing messages with no known state.
    pub delivery: Option<DeliveryState>,
    /// True when this message arrived inside a history payload
    /// (the initial sync or an on-demand page), as opposed to a
    /// live arrival. A history payload's unread messages are
    /// already counted by the unread seed its chat upsert
    /// carried, so the app must not increment the badge for them
    /// a second time (the first-link double count). Live
    /// arrivals leave this false.
    pub from_history: bool,
    /// For a channel comment: the protocol ID of the post this
    /// message comments on, in the same chat. A comment is a
    /// threaded reply under a community announcement group post
    /// (the library's encrypted comments), not an ordinary chat
    /// message: the wire carries the linkage beside the body
    /// (the decrypted comment's target key, or the plain comment
    /// wrapper's target key), never inside it. `None` for every
    /// message that is not a comment.
    pub comment_parent_id: Option<String>,
}

impl LiveMessage {
    /// A plain-text live message with no rich payload.
    #[must_use]
    pub fn text(
        id: impl Into<String>,
        chat_jid: impl Into<String>,
        sender: Option<String>,
        body: impl Into<String>,
        timestamp: i64,
        from_me: bool,
    ) -> Self {
        Self {
            id: id.into(),
            server_id: None,
            chat_jid: chat_jid.into(),
            sender,
            body: body.into(),
            timestamp,
            from_me,
            kind: LiveMessageKind::Text,
            reactions: Vec::new(),
            my_reaction: None,
            quoted_sender: None,
            quoted_body: None,
            link_preview: None,
            edited: false,
            forwarded: false,
            forwarding_score: 0,
            starred: false,
            pinned: false,
            view_once: false,
            sender_jid: None,
            expires_at: 0,
            photo_ref: None,
            voice_ref: None,
            video_ref: None,
            video_thumbnail: None,
            poster_ref: None,
            video_width: None,
            video_height: None,
            voice_waveform: None,
            mentions: Vec::new(),
            photo_thumbnail: None,
            sticker_ref: None,
            gif_playback: false,
            sticker_animated: false,
            sticker_lottie: false,
            sticker_thumbnail: None,
            document_ref: None,
            document_name: None,
            document_page_count: None,
            document_thumbnail: None,
            sender_verified_name: None,
            sender_verified_level: None,
            delivery: None,
            from_history: false,
            comment_parent_id: None,
            location_thumbnail: None,
            poll_secret: None,
            poll_creator: None,
            poll_ballots: Vec::new(),
            event_secret: None,
            event_creator: None,
            event_ballots: Vec::new(),
        }
    }
}

/// One status (story) update, received or posted. A status is
/// not a message in a conversation: it is delivered under the
/// broadcast address `status@broadcast`, it belongs to its
/// author alone, and it expires 24 hours after it was posted.
/// It therefore travels as its own type instead of entering the
/// chat machinery as a [`LiveMessage`] with a fake chat; the
/// app keeps received statuses in session state (the Updates
/// feed), never in the chat archive. The media references work
/// exactly like a message's: the bytes are fetched with the
/// ordinary fetch commands addressed to `status@broadcast`.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveStatus {
    /// Protocol message ID (stable within the broadcast).
    pub id: String,
    /// JID of the status author.
    pub author_jid: String,
    /// Author display name as the backend resolved it; `None`
    /// means the author is this account.
    pub author_name: Option<String>,
    /// Plain-text body: the status text, or a media caption, or
    /// the typed kind label when the post carries no words.
    pub body: String,
    /// Unix timestamp (seconds) the status was posted.
    pub timestamp: i64,
    /// True when this account posted the status.
    pub from_me: bool,
    /// Rich content kind (text by default), classified exactly
    /// like a message's.
    pub kind: LiveMessageKind,
    /// For a text status: the background colour the author
    /// picked, as an ARGB word (the wire's `backgroundArgb`).
    /// `None` for media statuses and for text payloads that
    /// carried no colour.
    pub background_argb: Option<u32>,
    /// (emoji, count) reaction summary, fed by reaction updates
    /// addressed to the broadcast.
    pub reactions: Vec<(String, u32)>,
    /// My own reaction, if any.
    pub my_reaction: Option<String>,
    /// For a photo status: the reference its bytes can be
    /// re-downloaded from (see [`PhotoRef`]).
    pub photo_ref: Option<PhotoRef>,
    /// For a photo status: the JPEG thumbnail the author's
    /// client embedded in the payload, the photo at preview
    /// fidelity.
    pub photo_thumbnail: Option<Vec<u8>>,
    /// For a video status: the reference its bytes can be
    /// re-downloaded from (see [`VideoRef`]).
    pub video_ref: Option<VideoRef>,
    /// For a video status: the embedded JPEG thumbnail (a real
    /// frame of the video), its visual identity until the bytes
    /// are fetched and played.
    pub video_thumbnail: Option<Vec<u8>>,
    /// For a video status: the reference its hosted poster can
    /// be downloaded from, when the payload carried one.
    pub poster_ref: Option<PosterRef>,
    /// For a video status: the frame width the payload states.
    pub video_width: Option<u32>,
    /// For a video status: the frame height the payload states.
    pub video_height: Option<u32>,
}

/// This account's role in a channel, as the server reports it.
/// `Guest` means the account does not follow the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveChannelRole {
    /// Not following the channel.
    Guest,
    /// Following the channel.
    Follower,
    /// Can post and manage updates.
    Admin,
    /// Owns the channel.
    Owner,
}

impl LiveChannelRole {
    /// True when the account can post to the channel.
    pub fn can_post(self) -> bool {
        matches!(self, Self::Admin | Self::Owner)
    }
}

/// A channel (newsletter), as the backend reports it. A
/// channel's updates also live in the chat roster as an
/// ordinary chat of kind Channel; this type carries the
/// channel-specific facts the roster does not have (role,
/// follower count, invite code) for the Channels surface and
/// the channel info panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChannel {
    /// Channel JID (`...@newsletter`).
    pub jid: String,
    /// Channel name.
    pub name: String,
    /// Channel description (empty when the channel has none).
    pub description: String,
    /// Follower count as the server reports it.
    pub followers: u64,
    /// True when the server marks the channel verified.
    pub verified: bool,
    /// This account's role in the channel.
    pub role: LiveChannelRole,
    /// True when this account muted the channel's updates.
    pub muted: bool,
    /// True when this account muted the channel's
    /// follower-activity notifications. Only meaningful for
    /// admins and owners, who are the ones who receive them.
    pub follower_muted: bool,
    /// The invite code (`whatsapp.com/channel/<code>`), when
    /// the server reports one.
    pub invite_code: Option<String>,
    /// Unix timestamp (seconds) the channel was created;
    /// 0 when the server did not report one.
    pub created_at: i64,
}

/// The channel info panel's payload: the channel itself plus
/// the admin-side facts the plain metadata does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChannelInfo {
    /// The channel, freshly fetched.
    pub channel: LiveChannel,
    /// How many admins the channel has. Only answered for
    /// admins and owners; `None` for everyone else.
    pub admin_count: Option<u32>,
    /// A sample of follower display names, fetched for
    /// admins and owners (the server answers one bounded
    /// page). Empty for followers, who are not entitled to
    /// the list.
    pub follower_names: Vec<String>,
}

/// Reaction and poll counters for one channel update, keyed
/// by the update's server ID. Channel live updates carry
/// counters only, never bodies; new posts arrive through the
/// normal message flow.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveChannelCounters {
    /// Channel JID the update belongs to.
    pub jid: String,
    /// Server ID of the update the counters belong to.
    pub server_id: u64,
    /// (emoji, count) reaction summary, replacing the
    /// update's previous summary.
    pub reactions: Vec<(String, u32)>,
    /// (SHA-256 of the option name, votes) per poll option,
    /// replacing the tallies of the update's poll options.
    /// The app matches hashes against the option names it
    /// already renders.
    pub poll_votes: Vec<([u8; 32], u32)>,
}

/// One group member row as the backends report it:
/// address, display name, admin flag, and the member
/// label the member set for themselves in this group
/// when they set one.
pub type GroupMemberRow = (String, String, bool, Option<String>);

/// One community this account participates in, as the server
/// reports it through the community query side. The name and
/// description come from the community's full metadata; the
/// participant count is the server-reported total when it sent
/// one. Fields the server did not report stay `None` rather
/// than being invented locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityOverview {
    /// Community (parent group) JID.
    pub jid: String,
    /// The community's name, when the server reported one.
    pub name: Option<String>,
    /// The community's description, when it has one.
    pub description: Option<String>,
    /// Server-reported total participant count, when present.
    pub participant_count: Option<u32>,
}

/// One subgroup of a community, as the server reports it
/// through the community query side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunitySubgroupInfo {
    /// Subgroup JID.
    pub jid: String,
    /// The subgroup's subject.
    pub subject: String,
    /// Server-reported participant count, when present.
    pub participant_count: Option<u32>,
    /// Whether this is the community's default subgroup.
    pub is_default_sub_group: bool,
    /// Whether this subgroup is the community's general chat.
    pub is_general_chat: bool,
    /// Whether this subgroup is hidden from non-members.
    pub is_hidden_group: bool,
}

/// One saved contact in a [`BackendEvent::SavedContacts`]
/// report. A person appears under two JID forms (phone number
/// and LID); `jid` is the canonical one, the phone-number form
/// when the backend's identity book holds the contact under
/// it, else the LID. Consumers that compare JIDs against a
/// list recorded in either form (the status privacy list is
/// the standing example) resolve every form through
/// `alt_jids` to this one key, so the comparison cannot be
/// defeated by a form mismatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedContact {
    /// The person's canonical JID.
    pub jid: String,
    /// The saved display name.
    pub name: String,
    /// The person's other known JID forms, sorted, never
    /// containing `jid` itself.
    pub alt_jids: Vec<String>,
}
