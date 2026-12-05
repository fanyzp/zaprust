//! [`BackendCommand`]: every request the app can make of a
//! backend.

use super::types::*;

/// A command from the UI to the backend. `PartialEq` only: the location command carries degree floats, which have no `Eq`.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendCommand {
    /// Start (or continue) the QR linking flow. When the account is already linked this simply reconnects.
    ConnectQr,
    /// Request an 8-character pairing code for a phone number in international format, digits only (no `+`, no spaces).
    ConnectPairCode {
        /// Phone number, digits only.
        phone: String,
    },
    /// Answer a [`BackendEvent::PasskeyRequired`]: hand the protocol library the WebAuthn assertion the account's authenticator produced for the server's request options. `assertion_json` is the WhatsApp-shaped assertion JSON (assembled from an authenticator's raw components);
    /// `credential_id` is the raw credential ID bytes. The backend forwards both verbatim; it never sees passkey key material.
    SubmitPasskeyAssertion {
        /// The assertion JSON bytes.
        assertion_json: Vec<u8>,
        /// The raw credential ID bytes.
        credential_id: Vec<u8>,
    },
    /// Finish a passkey link after the user confirmed the [`BackendEvent::PasskeyConfirmation`] code matches what the primary
    /// device shows. Without it the link stays open at the verification stage.
    ConfirmPasskeyLink,
    /// Log the linked device out and stop.
    Disconnect,
    /// Send a plain-text message to a chat.
    SendText {
        /// Chat JID, e.g. `"12345@s.whatsapp.net"` or `"…@g.us"`.
        chat_jid: String,
        /// Caller-minted protocol ID for this send (see [`mint_message_id`]): the app files its local echo under this ID and the backend sends with it, so a retry reuses the same ID instead of minting a second
        /// one. `None` lets the backend mint at dispatch (call sites that file no echo of their own).
        send_id: Option<String>,
        /// Message body.
        body: String,
        /// Quote context when this message replies to another.
        quoted: Option<QuotedRef>,
        /// Disappearing-messages timer of the chat, in seconds: the message carries this expiration on the wire. `0`
        /// sends a normal, non-expiring message.
        ephemeral_secs: u32,
    },
    /// Send a text comment on one post of a community
    /// announcement group (a channel comment, in the official
    /// client's words). The comment is encrypted under the
    /// parent post's message secret, which the library resolves
    /// from the parent reference this command carries, so the
    /// parent must be a post this session (or an earlier one on
    /// the same linked device) received or sent. Answered like
    /// [`BackendCommand::SendText`]: [`BackendEvent::MessageSent`]
    /// with the protocol ID the library assigned (the comment
    /// send accepts no caller-minted ID, so `send_id` names the
    /// local echo for the failure event only), or
    /// [`BackendEvent::MessageSendFailed`] naming `send_id`.
    SendComment {
        /// Chat JID of the announcement group, "…@g.us".
        chat_jid: String,
        /// Caller-minted ID of the local echo, with the same
        /// contract as [`BackendCommand::SendText`]'s `send_id`
        /// except that the wire send cannot carry it (see the
        /// command docs).
        send_id: Option<String>,
        /// Protocol ID of the parent post being commented on.
        parent_id: String,
        /// JID of the parent post's author, when known.
        parent_sender_jid: Option<String>,
        /// True when the parent post is this account's own.
        parent_from_me: bool,
        /// Comment body.
        body: String,
    },
    /// Upload and send a media message to a chat. The backend encrypts and uploads `data`, builds the typed media message, and sends it; failures surface as a [`BackendEvent::MessageSendFailed`] event (an empty
    /// payload is rejected up front and never uploaded).
    SendMedia {
        /// Chat JID, e.g. `"12345@s.whatsapp.net"` or `"…@g.us"`.
        chat_jid: String,
        /// Caller-minted protocol ID for this send, with the same contract as [`BackendCommand::SendText`]'s.
        send_id: Option<String>,
        /// Which media kind to send.
        kind: MediaKind,
        /// Raw file bytes (the plaintext; the backend encrypts).
        data: Vec<u8>,
        /// MIME type of `data`, e.g. `"image/webp"`, `"video/mp4"`.
        mime: String,
        /// Caption for photo/video/document (may be empty; ignored for stickers and voice notes).
        caption: String,
        /// File name for documents.
        file_name: Option<String>,
        /// Send a video as a looping GIF-style clip.
        gif_playback: bool,
        /// Duration in seconds for video/voice (0 when unknown).
        seconds: u32,
        /// Wrap the media in a view-once wrapper (photos and videos only; ignored for other kinds).
        view_once: bool,
        /// Disappearing-messages timer of the chat, in seconds: the message carries this expiration on the wire. `0`
        /// sends a normal, non-expiring message.
        ephemeral_secs: u32,
    },
    /// Warm the send caches for one chat ahead of any send: for a direct chat, the recipient's LID mapping and device list; for a group, its routing metadata. A send to a cold chat pays those preparatory queries inline
    /// (each bounded by the library's per-IQ budget), so the app sends this when a chat is opened and for the open chat during sync. Fire-and-forget: there is no answer event, every failure is ignored (a later send simply
    /// pays the cold cost itself), and warming never changes how a send is addressed when a mapping is already cached.
    WarmChatCache {
        /// Chat JID, e.g. `"12345@s.whatsapp.net"` or `"…@g.us"`.
        chat_jid: String,
    },
    /// Set a chat's disappearing-messages timer (`0` turns it off). Direct chats and groups take different protocol paths; the backend picks the right one from the JID. The result comes back as a [`BackendEvent::DisappearingChanged`]
    /// echo, and remote changes arrive through the same event.
    SetDisappearingTimer {
        /// Chat JID.
        chat_jid: String,
        /// New timer in seconds (`0`, `86400`, `604800` or `7776000`).
        duration_secs: u32,
    },
    /// Send a location message to a chat.
    SendLocation {
        /// Chat JID.
        chat_jid: String,
        /// Caller-minted protocol ID for this send, with the same contract as [`BackendCommand::SendText`]'s.
        send_id: Option<String>,
        /// Display name of the place (may be empty).
        name: String,
        /// Latitude in degrees.
        latitude: f64,
        /// Longitude in degrees.
        longitude: f64,
        /// Disappearing-messages timer of the chat, in seconds (`0` sends a normal, non-expiring message).
        ephemeral_secs: u32,
    },
    /// Post a text status (story) update. Status posts are sender-key fan-outs, so the caller supplies the audience: the JIDs the status is encrypted for. The app passes the audience its status-privacy setting computes (see
    /// [`BackendCommand::SetStatusPrivacy`]). Answered with [`BackendEvent::StatusPosted`] on success and [`BackendEvent::StatusPostFailed`] on failure. An empty text or an empty recipient list is refused by the
    /// backends with `StatusPostFailed`, never posted. A WhatsApp Business account is refused the same way: adding status is not supported on linked devices for Business accounts.
    PostTextStatus {
        /// The status text.
        text: String,
        /// Audience JIDs (the recipients the caller's status privacy setting computes from the saved contacts).
        recipients: Vec<String>,
        /// The status privacy setting for this post, in the library's spellings: `contacts`, `allowlist` (only
        /// share with) or `denylist` (my contacts except). It sets the stanza's `status_setting` only; the caller
        /// still supplies the matching recipient list.
        privacy: String,
    },
    /// Post a photo or video status update. Like [`BackendCommand::PostTextStatus`] the caller supplies
    /// the audience; the media bytes travel with the command, the way [`BackendCommand::SendMedia`] carries them. The
    /// caller also supplies the JPEG thumbnail the receiving clients present (the photo itself at preview fidelity,
    /// or a real frame of the video); an empty thumbnail is accepted and simply leaves the post without a preview
    /// image. Answered with [`BackendEvent::StatusMediaPosted`] on success and [`BackendEvent::StatusPostFailed`] on
    /// failure (the one failure event for every status post, so a refused post of either kind settles the same composer).
    /// An empty payload, an unsupported kind, or an empty recipient list is refused with `StatusPostFailed`, never
    /// posted. A WhatsApp Business account is refused the same way, as for [`BackendCommand::PostTextStatus`].
    PostMediaStatus {
        /// Photo or video; every other kind is refused.
        kind: MediaKind,
        /// The media bytes.
        data: Vec<u8>,
        /// MIME type of the payload.
        mime: String,
        /// Caption, may be empty.
        caption: String,
        /// JPEG thumbnail bytes, may be empty (see the command docs).
        thumbnail: Vec<u8>,
        /// Duration in seconds for a video; ignored for a photo.
        seconds: u32,
        /// Audience JIDs (the recipients the caller's status privacy setting computes from the saved contacts).
        recipients: Vec<String>,
        /// The status privacy setting for this post, in the library's spellings (see [`BackendCommand::PostTextStatus`]).
        privacy: String,
    },
    /// Mute or unmute one author's status updates. The setting is an account-level app-state action, so it follows the
    /// user across devices; the app keeps its own session mirror for the feed's muted section. No event answers
    /// it: a failure surfaces as [`BackendEvent::Error`].
    SetStatusMute {
        /// The status author's JID.
        author_jid: String,
        /// True to mute, false to unmute.
        muted: bool,
    },
    /// Set the account's status privacy: who may see my status
    /// updates. Persisted through the library's app-state
    /// status-privacy action (the same record the phone edits):
    /// the write starts from the synced record and changes only
    /// the mode and the list, so untouched fields survive it.
    /// Answered like [`BackendCommand::SetPrivacy`]: a fresh
    /// [`BackendEvent::PrivacyState`], or an [`BackendEvent::Error`].
    SetStatusPrivacy {
        /// The audience mode: `contacts` (my contacts), `except` (my contacts except the list) or
        /// `share_with` (only share with the list).
        mode: String,
        /// The exception list for `except`, the share list for `share_with`; ignored for `contacts`.
        jids: Vec<String>,
    },
    /// Fetch the account's status privacy as last synced from the phone (the library's stored status-privacy action).
    /// Answered with a [`BackendEvent::PrivacyState`] whose map carries the `statusprivacy` and `statusprivacy_list`
    /// keys alongside the privacy categories; when no audience
    /// has been observed yet the keys are absent, which is not an all-contacts answer.
    FetchStatusPrivacy,
    /// Resync the account's app state from the server: the
    /// user-triggered repair for synced state that has drifted
    /// (favorites, labels, privacy, chat actions like archive,
    /// pin and mute). The backend rebuilds every app-state
    /// collection from the server's snapshot
    /// (`AppStateResyncMode::Snapshot`): the incremental mode
    /// asks from the library client's own persisted version, so
    /// it cannot repair drift in this app's mirror, which is
    /// the drift this command exists for. Answered with
    /// [`BackendEvent::AppStateResynced`] when every collection
    /// synced, or [`BackendEvent::AppStateResyncFailed`] when
    /// the run never reached the server or left collections
    /// unsynced. A second command while one is already running
    /// is answered with `AppStateResyncFailed` at once, never
    /// queued behind the first.
    ResyncAppState,
    /// Delete (revoke) one of my own status updates. The revoke is itself a status fan-out, so the caller
    /// supplies the audience the post was encrypted for: the app passes the recipient list it used for a post made
    /// this session, or its current saved contacts for a status posted from another device (the best audience it
    /// can name; a device that was not in the original audience
    /// simply never sees the revoke). Answered with [`BackendEvent::StatusDeleted`] on success and
    /// [`BackendEvent::StatusDeleteFailed`] on failure. A WhatsApp Business account is refused with
    /// `StatusDeleteFailed`: deleting status is not supported on linked devices for Business accounts.
    DeleteStatus {
        /// Protocol ID of the status to delete.
        message_id: String,
        /// Audience JIDs the revoke is encrypted for.
        recipients: Vec<String>,
    },
    /// List the channels this account follows (and owns or admins), with their server-reported metadata. Answered
    /// with [`BackendEvent::ChannelsListed`] or [`BackendEvent::ChannelsListFailed`].
    FetchChannels,
    /// Look up a channel by its invite code (the part after `whatsapp.com/channel/`, or a full invite link; the
    /// backend extracts the code). Answered with [`BackendEvent::ChannelFound`] or
    /// [`BackendEvent::ChannelLookupFailed`].
    LookupChannel {
        /// Invite code or full invite link.
        code: String,
    },
    /// Follow a channel. Answered with [`BackendEvent::ChannelFollowed`] (carrying the
    /// channel with its new role) or [`BackendEvent::ChannelFollowFailed`].
    FollowChannel {
        /// Channel JID.
        jid: String,
    },
    /// Unfollow a channel. Answered with [`BackendEvent::ChannelUnfollowed`] or
    /// [`BackendEvent::ChannelUnfollowFailed`]. The channel's
    /// chat stays in the roster history; the account simply stops receiving new updates.
    UnfollowChannel {
        /// Channel JID.
        jid: String,
    },
    /// Create a channel owned by this account. Answered with [`BackendEvent::ChannelCreated`] or
    /// [`BackendEvent::ChannelCreateFailed`].
    CreateChannel {
        /// Channel name.
        name: String,
        /// Channel description (may be empty).
        description: String,
    },
    /// Fetch one page of a channel's history, newest first:
    /// updates the account missed while it was away, with their server IDs, reaction counts and poll tallies.
    /// `before` pages further back by server ID (`None` asks for the newest page). The page's messages are
    /// delivered as ordinary [`BackendEvent::MessageUpsert`]s for the channel's chat before
    /// [`BackendEvent::ChannelHistoryFetched`] lands; failures answer [`BackendEvent::ChannelHistoryFailed`].
    FetchChannelHistory {
        /// Channel JID.
        jid: String,
        /// Page size.
        count: u32,
        /// Server ID to page before; `None` for the newest page.
        before: Option<u64>,
    },
    /// Arm live updates for a channel (reaction and poll counters as they change) for the rest of the session.
    /// Fire-and-forget: the subscription is a refresh accelerator over the history fetch, which stays the
    /// guaranteed path, so a subscription the server refuses degrades to history-only and answers nothing.
    WatchChannel {
        /// Channel JID.
        jid: String,
    },
    /// React to a channel update (an empty `emoji` removes the reaction). Channel reactions key on the update's
    /// server ID, not its protocol ID. Answered with [`BackendEvent::ChannelReactionSet`] or
    /// [`BackendEvent::ChannelReactionFailed`].
    ReactToChannelUpdate {
        /// Channel JID.
        jid: String,
        /// Server ID of the update.
        server_id: u64,
        /// Reaction emoji, or empty to remove.
        emoji: String,
    },
    /// Post a poll to a channel this account admins. The poll itself arrives back through the live-update and
    /// history paths like any other update; this command answers [`BackendEvent::ChannelPollCreated`] or
    /// [`BackendEvent::ChannelPollFailed`] for the send outcome only.
    CreateChannelPoll {
        /// Channel JID.
        jid: String,
        /// Poll question.
        question: String,
        /// Option labels (2-12).
        options: Vec<String>,
        /// Whether several options may be selected.
        multiple: bool,
    },
    /// Vote on a channel poll. Channel poll votes key on the poll's server ID and the option names (the backend
    /// hashes them the way the protocol does); channel polls
    /// are plaintext and carry no creation secret, unlike chat polls. Answered with
    /// [`BackendEvent::ChannelPollVoted`] or [`BackendEvent::ChannelPollVoteFailed`].
    VoteChannelPoll {
        /// Channel JID.
        jid: String,
        /// Server ID of the poll update.
        server_id: u64,
        /// Names of the options to select (empty clears the vote).
        options: Vec<String>,
    },
    /// Edit the text of an own channel update. Channel edits
    /// key on the update's protocol ID. Answered with [`BackendEvent::ChannelUpdateEdited`] or
    /// [`BackendEvent::ChannelUpdateEditFailed`].
    EditChannelUpdate {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the update.
        message_id: String,
        /// Replacement text.
        text: String,
    },
    /// Revoke (delete for everyone) an own channel update.
    /// Answered with [`BackendEvent::ChannelUpdateRevoked`] or [`BackendEvent::ChannelUpdateRevokeFailed`].
    RevokeChannelUpdate {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the update.
        message_id: String,
    },
    /// Fetch a channel's info-panel payload: fresh metadata
    /// plus, for admins and owners, the admin count and a follower sample. Answered with
    /// [`BackendEvent::ChannelInfoFetched`] or [`BackendEvent::ChannelInfoFailed`].
    FetchChannelInfo {
        /// Channel JID.
        jid: String,
    },
    /// Mute or unmute a followed channel's updates.
    /// Answered with [`BackendEvent::ChannelMuteSet`] or [`BackendEvent::ChannelMuteFailed`].
    SetChannelMuted {
        /// Channel JID.
        jid: String,
        /// True to mute.
        muted: bool,
    },
    /// Edit a channel's name and/or description (admins and owners). A `None` field keeps its current value; an
    /// empty description clears it. Answered with [`BackendEvent::ChannelInfoUpdated`] carrying the
    /// channel's refreshed metadata, or [`BackendEvent::ChannelInfoUpdateFailed`].
    UpdateChannelInfo {
        /// Channel JID.
        jid: String,
        /// New name, or `None` to keep the current one.
        name: Option<String>,
        /// New description, or `None` to keep the current one.
        description: Option<String>,
    },
    /// Set or remove a channel's picture (admins and owners).
    /// `Some` sets the picture to the given JPEG bytes (the caller crops and sizes them, exactly like a group's
    /// picture); `None` removes it. Answered with [`BackendEvent::ChannelPictureChanged`] or
    /// [`BackendEvent::ChannelPictureFailed`].
    SetChannelPicture {
        /// Channel JID.
        jid: String,
        /// New picture bytes, or `None` to remove the picture.
        image: Option<Vec<u8>>,
    },
    /// Transfer a channel's ownership to another account (owner only). The previous owner stays on as an admin.
    /// Answered with [`BackendEvent::ChannelOwnershipTransferred`] or
    /// [`BackendEvent::ChannelOwnershipTransferFailed`].
    TransferChannelOwnership {
        /// Channel JID.
        jid: String,
        /// JID of the account taking over ownership.
        user_jid: String,
    },
    /// Demote one of a channel's admins back to follower (owner only). Answered with
    /// [`BackendEvent::ChannelAdminDemoted`] or [`BackendEvent::ChannelAdminDemoteFailed`].
    DemoteChannelAdmin {
        /// Channel JID.
        jid: String,
        /// JID of the admin being demoted.
        user_jid: String,
    },
    /// Mute or unmute a channel's follower-activity notifications (admins and owners; the channel's own
    /// updates keep the separate [`BackendCommand::SetChannelMuted`]).
    /// Answered with [`BackendEvent::ChannelFollowerMuteSet`] or [`BackendEvent::ChannelFollowerMuteFailed`].
    SetChannelFollowerMuted {
        /// Channel JID.
        jid: String,
        /// True to mute.
        muted: bool,
    },
    /// Start an outgoing 1:1 call to a chat. `video` asks for a video call; backends without video wiring report that
    /// honestly instead of silently placing a voice call.
    StartCall {
        /// Chat JID of the person to call.
        chat_jid: String,
        /// Whether this is a video call.
        video: bool,
    },
    /// Accept the currently ringing incoming call.
    AcceptCall,
    /// Reject the currently ringing incoming call.
    RejectCall,
    /// End the current call (ringing or active).
    EndCall,
    /// Mute or unmute the microphone in the current call.
    SetCallMuted {
        /// True to mute the microphone.
        muted: bool,
    },
    /// Route call audio to the speaker (alternate output device) or back to the default output.
    SetCallSpeaker {
        /// True for the alternate (speaker) output device.
        speaker: bool,
    },
    /// Start an outgoing group call bound to a group chat: the group's current members are rung. Answered like
    /// [`BackendCommand::StartCall`], with the call's phases on
    /// [`BackendEvent::CallChanged`] and its roster on [`BackendEvent::CallParticipants`].
    StartGroupCall {
        /// Group chat JID.
        chat_jid: String,
        /// Whether this is a video call.
        video: bool,
    },
    /// Turn the local camera on or off in the current call. On a
    /// call that started as voice this upgrades it to video. The confirmed state answers on
    /// [`BackendEvent::CallVideoState`]; a failure answers with [`BackendEvent::CallControlFailed`].
    SetCallVideo {
        /// True to start sending video, false to stop.
        on: bool,
    },
    /// Send an in-call reaction (an emoji shown against my name
    /// for the other participants). An empty emoji clears it. A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    SendCallReaction {
        /// The reaction emoji, or empty to clear.
        emoji: String,
    },
    /// Raise or lower my hand in the current group or link call. A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    SetCallHandRaised {
        /// True to raise, false to lower.
        raised: bool,
    },
    /// Invite one more person into the current group call (and ring them). A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    InviteCallParticipant {
        /// JID of the person to invite.
        jid: String,
    },
    /// Create a call link others can join. Answered with [`BackendEvent::CallLinkCreated`] or
    /// [`BackendEvent::CallLinkFailed`].
    CreateCallLink {
        /// True for a video link, false for an audio link.
        video: bool,
    },
    /// Read a call link's facts (creator, kind, waiting room) before joining it. Answered with
    /// [`BackendEvent::CallLinkPreview`] or [`BackendEvent::CallLinkFailed`].
    PreviewCallLink {
        /// The link's URL or bare token.
        link: String,
    },
    /// Join a call through a call link. The call then behaves like a group call: phases on
    /// [`BackendEvent::CallChanged`], roster on [`BackendEvent::CallParticipants`]. When the link's
    /// waiting room requires approval, the call sits in Connecting until the host admits this device; a denial
    /// or a join failure ends it with the reason on the Ended phase change.
    JoinCallLink {
        /// The link's URL or bare token.
        link: String,
        /// The link's kind, as its preview reported it: a video
        /// link must be joined with video endpoints, an audio link without them.
        video: bool,
    },
    /// Let one waiting person into the current call (host side). A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    AdmitWaitingUser {
        /// JID of the waiting person.
        jid: String,
    },
    /// Refuse one waiting person entry to the current call (host side). A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    DenyWaitingUser {
        /// JID of the waiting person.
        jid: String,
    },
    /// Turn the current call's waiting-room approval on or off (host side). A failure answers with
    /// [`BackendEvent::CallControlFailed`].
    SetCallApproval {
        /// True to require approval, false to let link guests in directly.
        enabled: bool,
    },
    /// Create a poll in a chat.
    CreatePoll {
        /// Chat JID.
        chat_jid: String,
        /// Poll question.
        question: String,
        /// Option labels (2–12).
        options: Vec<String>,
        /// Whether several options may be selected.
        multiple: bool,
        /// Quiz mode: the index of the correct option. A quiz
        /// is always single-select (`multiple` is ignored);
        /// `None` creates a regular poll.
        correct: Option<usize>,
    },
    /// Vote in a poll (replaces my previous vote set).
    VotePoll {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the poll message.
        message_id: String,
        /// Selected option indices.
        options: Vec<usize>,
    },
    /// Hand the backend a poll creation secret the app kept in
    /// its archive, so a poll created or received in an earlier session stays votable and its incoming votes stay
    /// decryptable in this one. The backend's own secret cache is
    /// session-scoped (it learns secrets from creations it makes
    /// or receives); this command is how the archived copy gets back in. Registering is silent: no event answers it.
    RegisterPollSecret {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the poll message.
        message_id: String,
        /// JID of the poll's creator.
        creator_jid: String,
        /// The creation secret bytes.
        secret: Vec<u8>,
        /// Option labels, in poll order (votes refer to options by index into this list).
        options: Vec<String>,
    },
    /// Create an event in a chat. The event itself arrives back through the ordinary message flow (its creation
    /// carries the secret RSVPs are encrypted under, like a poll's); a refused creation answers the generic
    /// [`BackendEvent::Error`], like [`BackendCommand::CreatePoll`].
    CreateEvent {
        /// Chat JID.
        chat_jid: String,
        /// Event name (required, non-empty).
        name: String,
        /// Free-text details (may be empty).
        description: String,
        /// Start, unix seconds.
        start_time: i64,
        /// End, unix seconds (0 when the event has no end).
        end_time: i64,
        /// Place label (may be empty).
        location: String,
        /// Join/call link (may be empty).
        join_link: String,
        /// The event is a scheduled call.
        scheduled_call: bool,
        /// Extra guests are allowed.
        extra_guests: bool,
    },
    /// Answer an event invitation (RSVP). The answer is encrypted under the event's creation secret, so it
    /// needs the secret the session cached when the event was created or received, or that the app re-registered from
    /// its archive. A response that cannot be sent answers [`BackendEvent::EventRespondFailed`]; a landed one is
    /// reported back as [`BackendEvent::EventResponse`] with `from_me` set, like a poll vote's echo.
    RespondEvent {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// The response.
        response: EventRsvp,
        /// Extra guests I am bringing, when the event allows them (only meaningful with a Going response).
        extra_guest_count: Option<i32>,
    },
    /// Hand the backend an event creation secret the app kept in its archive, so an event from an earlier session
    /// stays answerable and its incoming responses stay decryptable in this one. The event counterpart of
    /// [`BackendCommand::RegisterPollSecret`]; registering is silent: no event answers it.
    RegisterEventSecret {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// JID of the event's creator.
        creator_jid: String,
        /// The creation secret bytes.
        secret: Vec<u8>,
    },
    /// Edit one of my own events, or cancel it. An event edit replaces the whole event payload (the protocol has no
    /// field-level patch), so every field rides along; a cancellation is the same edit with `canceled` set. The
    /// edit is encrypted under the event's creation secret, so it needs the secret the same way
    /// [`BackendCommand::RespondEvent`] does. A landed edit is reported back as [`BackendEvent::EventEdited`] with
    /// `from_me` semantics through the message flow; a refused one answers [`BackendEvent::EventEditFailed`].
    EditEvent {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// Event name.
        name: String,
        /// Free-text details (may be empty).
        description: String,
        /// Start, unix seconds.
        start_time: i64,
        /// End, unix seconds (0 when the event has no end).
        end_time: i64,
        /// Place label (may be empty).
        location: String,
        /// Join/call link (may be empty).
        join_link: String,
        /// The event is a scheduled call.
        scheduled_call: bool,
        /// Extra guests are allowed.
        extra_guests: bool,
        /// Cancel the event with this edit.
        canceled: bool,
    },
    /// Set (or clear, with an empty string) my reaction to a message.
    React {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Sender JID of the target message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the target message is my own.
        from_me: bool,
        /// The emoji, or empty to remove my reaction.
        emoji: String,
    },
    /// Mark incoming messages as read (blue ticks for the sender).
    /// The app always sends this once the user has really read
    /// the messages; whether the sender is told is the library's call, because the library holds the account's
    /// read-receipts privacy and downgrades a direct chat's receipt to a read-self one (syncing the user's own
    /// devices only) when receipts are off. Group receipts are always sent in full, and for them `sender_jid` carries
    /// the message sender, one command per sender.
    MarkAsRead {
        /// Chat JID.
        chat_jid: String,
        /// Sender JID (group participant), if any.
        sender_jid: Option<String>,
        /// Protocol IDs of the messages to mark.
        message_ids: Vec<String>,
    },
    /// Mark incoming voice or video notes as played (the played
    /// receipt for the sender). Like [`BackendCommand::MarkAsRead`]
    /// this is never gated by the read-receipts toggle in the app: the library applies the same played-self downgrade
    /// for direct chats when receipts are off.
    MarkAsPlayed {
        /// Chat JID.
        chat_jid: String,
        /// Sender JID (group participant), if any.
        sender_jid: Option<String>,
        /// Protocol IDs of the notes to mark.
        message_ids: Vec<String>,
    },
    /// Send (or stop) a "typing…" chat-state for a chat. The app
    /// sends this only when the typing-indicators toggle is ON.
    SetTyping {
        /// Chat JID.
        chat_jid: String,
        /// True = composing, false = paused.
        typing: bool,
    },
    /// Send (or stop) a "recording audio" chat-state for a chat,
    /// the voice-note counterpart of [`BackendCommand::SetTyping`].
    /// The app sends this while a voice note is being recorded in
    /// the composer, following the same lifecycle: recording on start, paused on send or cancel.
    SetRecording {
        /// Chat JID.
        chat_jid: String,
        /// True = recording, false = paused.
        recording: bool,
    },
    /// Publish this account's own presence: available while the
    /// app is in the foreground, unavailable when it leaves it.
    /// The app owns every transition (the library is built with
    /// a manual presence policy, so it never announces on its own) and only asks for `available` when the account's
    /// stored `online` privacy value allows being seen online;
    /// the server additionally enforces that privacy setting for every watcher.
    SetOwnPresence {
        /// True = available (online), false = unavailable.
        available: bool,
    },
    /// Subscribe to (or unsubscribe from) a contact's presence
    /// updates. The app watches exactly one contact at a time:
    /// the DM conversation currently open. While subscribed, the backend reports the contact's availability as
    /// [`BackendEvent::PresenceReceived`] events, starting with
    /// their current state. Presence exists only for DM chats; the app never sends this for groups or channels.
    SetPresenceSubscription {
        /// Chat JID (the contact).
        chat_jid: String,
        /// True = subscribe, false = unsubscribe.
        subscribed: bool,
    },
    /// Edit one of my own messages.
    EditMessage {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message to edit.
        message_id: String,
        /// Replacement body.
        new_body: String,
    },
    /// Delete a message for everyone. My own messages revoke as
    /// the sender; another member's message in a group revokes as a group admin delete, which the protocol refuses
    /// unless the account actually holds admin rights there.
    RevokeMessage {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message to revoke.
        message_id: String,
        /// Sender JID of the message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the message is my own.
        from_me: bool,
    },
    /// Delete a message for this account only (the other side
    /// keeps it). The app-state sync action removes it on every
    /// linked device; the app removes its local copy at once.
    DeleteMessageForMe {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message to delete.
        message_id: String,
        /// Sender JID of the message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the message is my own.
        from_me: bool,
        /// Whether the message's media goes with it.
        delete_media: bool,
        /// The message's timestamp (unix seconds), when the archive knows it.
        message_timestamp: Option<i64>,
    },
    /// Keep (or stop keeping) a disappearing message: a kept message is exempt from its chat's disappearing timer.
    /// Failures answer with [`BackendEvent::KeepFailed`] so the app can roll the optimistic kept state back.
    KeepMessage {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message to keep.
        message_id: String,
        /// Sender JID of the message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the message is my own.
        from_me: bool,
        /// True to keep, false to stop keeping.
        keep: bool,
    },
    /// Set a WhatsApp privacy option (live mode; the values are the protocol spellings: `all`, `contacts`, `none`,
    /// `contact_blacklist`, `match_last_seen`, `known`). The backend validates the value against the category and
    /// refuses pairs the category does not accept, and refuses
    /// `contact_blacklist` outright: it names an exception list this command cannot carry (that is
    /// [`BackendCommand::SetPrivacyExceptions`]' job).
    SetPrivacy {
        /// One of: `last`, `online`, `profile`, `status`, `groupadd`, `readreceipts`.
        category: String,
        /// The privacy value spelling.
        value: String,
    },
    /// Set one privacy category's exception list: the category becomes `contact_blacklist` with exactly this list of
    /// contacts excepted. Only the categories the protocol gives a disallowed list are accepted (`last`, `profile`,
    /// `status`, `groupadd`); anything else is refused with an
    /// [`BackendEvent::Error`]. Answered like [`BackendCommand::SetPrivacy`]: a fresh
    /// [`BackendEvent::PrivacyState`] on success, an error and
    /// the re-asserted state on failure, carrying the confirmed exception lists (see [`BackendEvent::PrivacyState`]).
    /// The list is the full desired list, not a delta: the backend diffs it against the list it last set this session
    /// and sends the adds and removes, addressed the way the library's update requires (LID form, PN alongside).
    SetPrivacyExceptions {
        /// The privacy category.
        category: String,
        /// The full exception list, as contact JIDs.
        jids: Vec<String>,
    },
    /// Fetch the signed-in account's own profile (push name,
    /// About, profile picture) from the server. Answered with an
    /// [`BackendEvent::OwnProfile`] event. The real backend also
    /// fetches unasked at connect; this command is the refresh for when the UI opens the profile editor.
    FetchOwnProfile,
    /// Change the signed-in account's own profile on the server.
    /// Each field is independent: `None` leaves that part of the profile untouched, so one Save in the editor is one
    /// command carrying exactly the fields the user changed.
    /// The backend applies the given fields and answers with a
    /// fresh [`BackendEvent::OwnProfile`] re-read; on failure it
    /// answers [`BackendEvent::OwnProfileSaveFailed`] and then
    /// the same re-read, so the UI can show the failure and fall back to the state the server kept.
    UpdateOwnProfile {
        /// New push name (display name), when changed. An empty
        /// or all-whitespace name is refused: WhatsApp requires a name.
        name: Option<String>,
        /// New About / text status, when changed. An empty string clears the About.
        about: Option<String>,
        /// New profile picture, when changed: `Some(Some(jpeg))` sets the picture to the given JPEG bytes (the caller
        /// crops and sizes it, the protocol carries it as is), `Some(None)` removes the picture.
        photo: Option<Option<Vec<u8>>>,
    },
    /// Forward a message to another chat. The real backend can
    /// only forward messages it saw during this session (it needs
    /// the original protocol payload); the fake backend forwards
    /// from its scripted set. View-once media is refused by both
    /// backends with an `Error` event: media the sender marked view-once is never relayed.
    ForwardMessage {
        /// Source chat JID.
        from_chat_jid: String,
        /// Protocol ID of the message to forward.
        message_id: String,
        /// Target chat JID (a single chat; there is no multi-target
        /// forward by design).
        to_chat_jid: String,
    },
    /// Star or unstar a message (chat-actions app-state sync).
    StarMessage {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Sender JID of the message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the message is my own.
        from_me: bool,
        /// True to star, false to unstar.
        star: bool,
    },
    /// Pin or unpin a message in its chat. Pinning carries the
    /// duration the user picked; unpinning ignores it.
    PinMessage {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Sender JID of the message (group participant), if any.
        sender_jid: Option<String>,
        /// Whether the message is my own.
        from_me: bool,
        /// True to pin, false to unpin.
        pin: bool,
        /// How long the pin lasts when pinning.
        duration: PinDuration,
    },
    /// Apply a chat-level action (archive, pin, mute...).
    ChatAction {
        /// Chat JID.
        chat_jid: String,
        /// Which action.
        action: ChatAction,
    },
    /// Block or unblock a contact (DM chats).
    BlockContact {
        /// Contact JID.
        chat_jid: String,
        /// True to block, false to unblock.
        block: bool,
    },
    /// Create a community with the given name. The result comes
    /// back as a [`BackendEvent::CommunityCreated`] event carrying
    /// the new community's JID; failures surface as an `Error`
    /// event.
    CreateCommunity {
        /// Community name.
        name: String,
    },
    /// Link existing groups into a community as subgroups. The
    /// answer is a [`BackendEvent::CommunityGroupsLinked`] event
    /// listing the groups that linked and the ones the server
    /// refused; each linked group also re-reports its structure
    /// with a [`BackendEvent::ChatCommunity`] event. Failures of
    /// the operation as a whole surface as an `Error` event.
    LinkCommunityGroups {
        /// Community (parent group) JID.
        community_jid: String,
        /// Group JIDs to link.
        group_jids: Vec<String>,
    },
    /// Unlink subgroups from a community. Members keep their
    /// place in the unlinked groups themselves; only the community tie is cut. Answered like
    /// [`BackendCommand::LinkCommunityGroups`], with a
    /// [`BackendEvent::CommunityGroupsUnlinked`] event.
    UnlinkCommunityGroups {
        /// Community (parent group) JID.
        community_jid: String,
        /// Group JIDs to unlink.
        group_jids: Vec<String>,
    },
    /// Create a new subgroup inside a community. The answer is a
    /// [`BackendEvent::CommunitySubgroupCreated`] event carrying
    /// the new group's roster entry, whose community parent is
    /// set. Failures surface as an `Error` event.
    CreateCommunitySubgroup {
        /// Community (parent group) JID.
        community_jid: String,
        /// Subgroup name (subject).
        name: String,
    },
    /// Remove participants from a community entirely: the parent
    /// group and every linked subgroup. Answered with a
    /// [`BackendEvent::CommunityParticipantsRemoved`] event, and
    /// the parent group's refreshed member list follows as a
    /// `GroupMembers` event. Failures surface as an `Error` event.
    RemoveCommunityParticipants {
        /// Community (parent group) JID.
        community_jid: String,
        /// Participant JIDs or phone numbers.
        participants: Vec<String>,
    },
    /// Deactivate a community. The server unlinks its subgroups
    /// rather than deleting them. Answered with a
    /// [`BackendEvent::CommunityDeactivated`] event. Failures surface as an `Error` event.
    DeactivateCommunity {
        /// Community (parent group) JID.
        community_jid: String,
    },
    /// Fetch the communities this account participates in, from
    /// the server rather than from local roster state. Answered
    /// with a [`BackendEvent::ParticipatingCommunities`] event;
    /// the reported set replaces the app's locally derived set.
    /// Failures surface as a `CommunityQueryFailed` event.
    FetchParticipatingCommunities,
    /// Fetch one community's subgroups from the server. Answered
    /// with a [`BackendEvent::CommunitySubgroups`] event, plus a
    /// [`BackendEvent::ChatCommunity`] event per subgroup. Failures surface as a `CommunityQueryFailed` event.
    FetchCommunitySubgroups {
        /// Community (parent group) JID.
        community_jid: String,
    },
    /// Join one of a community's linked subgroups. Answered with
    /// a [`BackendEvent::CommunitySubgroupJoined`] event carrying
    /// the joined group's roster entry, or with a
    /// [`BackendEvent::CommunitySubgroupJoinApprovalRequired`]
    /// event when the join needs membership approval. Failures surface as an `Error` event.
    JoinCommunitySubgroup {
        /// Community (parent group) JID.
        community_jid: String,
        /// Subgroup JID to join.
        subgroup_jid: String,
    },
    /// Fetch the participants across all of a community's linked groups. Answered with a
    /// [`BackendEvent::CommunityLinkedParticipants`] event. Failures surface as a `CommunityQueryFailed` event.
    FetchCommunityLinkedParticipants {
        /// Community (parent group) JID.
        community_jid: String,
    },
    /// Create a group with the given name and participant JIDs (or
    /// bare phone numbers, which the backend normalises).
    CreateGroup {
        /// Group name (subject).
        name: String,
        /// Participant JIDs or phone numbers.
        participants: Vec<String>,
    },
    /// Add, remove, promote, or demote group participants.
    GroupParticipants {
        /// Group JID.
        chat_jid: String,
        /// Participant JIDs or phone numbers.
        participants: Vec<String>,
        /// Which operation.
        op: ParticipantOp,
    },
    /// Add participants to a group and share recent history with the ones who were added. The added
    /// participants are the share's audience: the bundle goes
    /// to them and to this account's other devices only.
    /// Answered with a [`BackendEvent::GroupHistoryReported`]
    /// event carrying the add outcome and the share outcome
    /// separately; a hard failure of the add itself surfaces
    /// as an `Error` event, like the plain add.
    AddGroupParticipantsWithHistory {
        /// Group JID.
        chat_jid: String,
        /// Participant JIDs or phone numbers to add.
        participants: Vec<String>,
        /// Recent plain-text history from the app's archive,
        /// oldest first. The library applies its own eligibility policy and window to these.
        history: Vec<HistoryMessageRecord>,
    },
    /// Resume a group history share whose prepared bundle the
    /// backend kept after a retryable failure. The members are NOT added again. Answered with a
    /// [`BackendEvent::GroupHistoryReported`] event whose add lists are empty.
    RetryGroupHistoryShare {
        /// Group JID.
        chat_jid: String,
    },
    /// Set or clear this account's own member label in a group. An empty label clears it. Answered
    /// with [`BackendEvent::MemberLabelSet`], or [`BackendEvent::MemberLabelFailed`] when the send
    /// failed.
    SetOwnMemberLabel {
        /// Group JID.
        chat_jid: String,
        /// The label text (empty clears).
        label: String,
    },
    /// Report one message to the group's own admins.
    /// This is not a spam report to WhatsApp. Answered with
    /// [`BackendEvent::MessageReportedToAdmins`], or
    /// [`BackendEvent::ReportToAdminsFailed`] when the report did not go out.
    ReportMessageToAdmins {
        /// Group JID.
        chat_jid: String,
        /// Protocol id of the message to report.
        message_id: String,
    },
    /// Fetch the messages reported to a group's admins (the admin side). Answered with a
    /// [`BackendEvent::ReportedMessages`] event, or [`BackendEvent::ReportedMessagesFailed`].
    FetchReportedMessages {
        /// Group JID.
        chat_jid: String,
    },
    /// Answer a received buttons or list message by naming
    /// the chosen button or row. The answer rides the wire's response proto quoting the original
    /// message; locally it echoes as a text message carrying
    /// the chosen label, which is also how answers from other
    /// clients arrive. Confirmed by `MessageSent`; a failure
    /// surfaces as a [`BackendEvent::MessageSendFailed`] event.
    SendInteractiveResponse {
        /// Chat JID.
        chat_jid: String,
        /// Caller-minted protocol ID for this answer's own stanza, with the same contract as
        /// [`BackendCommand::SendText`]'s. Distinct from
        /// `message_id` below, which names the message being answered.
        send_id: Option<String>,
        /// Protocol id of the message being answered.
        message_id: String,
        /// Author JID of the original message (group chats).
        sender_jid: Option<String>,
        /// True when the original message is this account's.
        from_me: bool,
        /// True for a list row answer, false for a button.
        is_list: bool,
        /// Which wire family the answered message arrived
        /// as; the answer proto differs per family. Ignored
        /// for list answers (always a list response).
        flavor: crate::LiveButtonsFlavor,
        /// The chosen button's index in its message (a
        /// template button reply names it). 0 for the other
        /// families, whose answers do not carry an index.
        choice_index: u32,
        /// The chosen button or row's wire id.
        choice_id: String,
        /// The chosen button or row's label (the echo text).
        choice_text: String,
    },
    /// Set a group's subject and/or description.
    SetGroupInfo {
        /// Group JID.
        chat_jid: String,
        /// New subject, when changing it.
        subject: Option<String>,
        /// New description, when changing it.
        description: Option<String>,
    },
    /// Fetch a group's member list (JIDs + admin flags) for the
    /// profile panel. Answered with a `GroupMembers` event.
    FetchGroupMembers {
        /// Group JID.
        chat_jid: String,
    },
    /// Fetch a group's invite link, optionally resetting it first
    /// (a reset invalidates the previous link). Answered with a `GroupInviteLink` event.
    FetchGroupInviteLink {
        /// Group JID.
        chat_jid: String,
        /// True to mint a fresh link, invalidating the old one.
        reset: bool,
    },
    /// Turn admin approval for new members on or off for a group.
    /// Answered with a `GroupApprovalState` event.
    SetMembershipApproval {
        /// Group JID.
        chat_jid: String,
        /// True when joining needs an admin's approval.
        enabled: bool,
    },
    /// Fetch a group's pending membership requests. Answered
    /// with a `JoinRequests` event.
    FetchJoinRequests {
        /// Group JID.
        chat_jid: String,
    },
    /// Approve or reject one pending membership request. The
    /// refreshed list is answered with a `JoinRequests` event.
    ReviewJoinRequest {
        /// Group JID.
        chat_jid: String,
        /// The requester's JID or phone number.
        participant: String,
        /// True to approve, false to reject.
        approve: bool,
    },
    /// Set the account-wide default disappearing-messages timer
    /// applied to new chats (0 disables). Fire-and-forget like
    /// the privacy settings; failures surface as `Error` events.
    SetDefaultDisappearingTimer {
        /// Timer in seconds; 0 is off.
        duration_secs: u32,
    },
    /// Set whether the backend generates a link preview for the
    /// first URL in an outgoing text message (Settings > Privacy
    /// & Security > Link previews). Local to this client: nothing
    /// is sent to the server, the flag only decides whether the
    /// send path fetches the page and attaches the preview the
    /// sender's client is expected to generate. The app re-sends
    /// the persisted value whenever a session starts, so a fresh backend run never has to guess it.
    SetLinkPreviews {
        /// True to generate previews, false to send plain text.
        enabled: bool,
    },
    /// Set a group's announcement mode (only admins can send).
    /// Answered with a `GroupModesState` event.
    SetGroupAnnounce {
        /// Group JID.
        chat_jid: String,
        /// True for announcement mode.
        announce: bool,
    },
    /// Set a group's locked mode (only admins can edit the
    /// group info). Answered with a `GroupModesState` event.
    SetGroupLocked {
        /// Group JID.
        chat_jid: String,
        /// True for locked mode.
        locked: bool,
    },
    /// Set who can add members to a group (the official
    /// client's group permissions row). Answered with a `GroupPermissionsState` event.
    SetGroupMemberAddMode {
        /// Group JID.
        chat_jid: String,
        /// True when only admins can add members.
        admins_only: bool,
    },
    /// Set who can share a group's invite link (the official
    /// client's group permissions row). Answered with a `GroupPermissionsState` event.
    SetGroupMemberLinkMode {
        /// Group JID.
        chat_jid: String,
        /// True when only admins can share the invite link.
        admins_only: bool,
    },
    /// Restrict frequently-forwarded messages in a group.
    /// Answered with a `GroupPermissionsState` event.
    SetGroupNoFrequentlyForwarded {
        /// Group JID.
        chat_jid: String,
        /// True to restrict frequently-forwarded messages.
        restrict: bool,
    },
    /// Set whether members can send messages to the group's
    /// admins for review (the official client's Send for admin review setting). Answered with a
    /// `GroupPermissionsState` event.
    SetGroupAllowAdminReports {
        /// Group JID.
        chat_jid: String,
        /// True to allow reports to admins.
        allow: bool,
    },
    /// Set a group's limit sharing mode (the official
    /// client's advanced chat privacy setting for groups:
    /// limits how messages and media can be shared outside
    /// the group). Answered with a `GroupPermissionsState`
    /// event.
    SetGroupLimitSharing {
        /// Group JID.
        chat_jid: String,
        /// True to limit sharing outside the group.
        enabled: bool,
    },
    /// Fetch what an invite link points at without joining:
    /// the group's name and member count, like the preview
    /// the official client shows before a join. Answered
    /// with a `GroupInviteInfo` or `GroupInviteInfoFailed`
    /// event.
    FetchGroupInviteInfo {
        /// The full invite link or just its code.
        link: String,
    },
    /// Join a group from an invite link or bare invite code.
    /// Answered with a `ChatUpsert` for the joined group.
    JoinGroupByLink {
        /// The full invite link or just its code.
        link: String,
    },
    /// Leave a group.
    LeaveGroup {
        /// Group JID.
        chat_jid: String,
    },
    /// Download a media message's bytes to the downloads folder
    /// under the app data dir. Answered with `MediaSaved` or a
    /// `MediaDownloadFailed` event. View-once media is refused with
    /// a `MediaDownloadFailed` event and nothing is written: it is
    /// viewed inside the app only, never saved to disk.
    DownloadMedia {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the media message.
        message_id: String,
        /// Archived re-download reference of a document, when
        /// the caller has one. Used when the message is no
        /// longer in the session's protocol cache (a document
        /// received before this session); without either source the download fails.
        document_ref: Option<DocumentRef>,
    },
    /// Fetch a photo message's bytes for display. Answered with
    /// `PhotoBytes` or `PhotoFetchFailed`. The bytes travel in
    /// memory only: nothing is written to disk, which is also
    /// what makes this the one fetch path a view-once photo may
    /// take. When the message is no longer in the session's
    /// protocol cache (a photo from before this session), the
    /// caller passes the archived [`PhotoRef`] it stored with
    /// the message; without either source the fetch fails.
    FetchPhoto {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the photo message.
        message_id: String,
        /// Archived re-download reference, when the caller has one.
        photo_ref: Option<PhotoRef>,
    },
    /// Fetch a voice message's bytes for playback. Answered with
    /// `VoiceBytes` or `VoiceFetchFailed`. The bytes travel in
    /// memory only: nothing is written to disk, so playback never
    /// leaves a copy of the note behind. When the message is no
    /// longer in the session's protocol cache (a note from before
    /// this session), the caller passes the archived [`VoiceRef`]
    /// it stored with the message; without either source the fetch fails.
    FetchVoice {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the voice message.
        message_id: String,
        /// Archived re-download reference, when the caller has one.
        voice_ref: Option<VoiceRef>,
    },
    /// Fetch a video message's bytes for playback. Answered with `VideoReady` or `VideoFetchFailed`. A regular video is streamed to a file in the app's video cache (videos are far larger than photos
    /// or voice notes, so they are not buffered whole in memory) and answered with `VideoReady`. A view-once video is refused with `VideoFetchFailed`: WhatsApp does not serve view-once content on
    /// linked devices, so no byte of it moves here, in memory or into the cache folder. The caller states the message's view-once flag because a fetch served from the archived reference alone has no
    /// protocol payload left to read it from; the live backend also checks the cached payload itself. When the message is no longer in the session's protocol cache, the caller passes the archived
    /// [`VideoRef`] it stored with the message; without either source the fetch fails.
    FetchVideo {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// Archived re-download reference, when the caller has one.
        video_ref: Option<VideoRef>,
        /// Whether the message is view-once (refused fetch).
        view_once: bool,
    },
    /// Fetch a sticker message's bytes for display. Answered
    /// with `StickerBytes` or `StickerFetchFailed`. The bytes
    /// travel in memory only. When the message is no longer in
    /// the session's protocol cache (a sticker from before this
    /// session), the caller passes the archived [`StickerRef`] it
    /// stored with the message; without either source the fetch fails.
    FetchSticker {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the sticker message.
        message_id: String,
        /// Archived re-download reference, when the caller has one.
        sticker_ref: Option<StickerRef>,
    },
    /// Fetch one sticker's bytes by its archived reference
    /// alone, for a sticker no single message identifies: a
    /// synced favorite or recent in the media picker, known by
    /// its filehash and the reference the archive recorded for
    /// a message that carried it. Answered with
    /// `StickerRefBytes` or `StickerRefFetchFailed`, keyed by
    /// the same filehash. The bytes travel in memory only.
    FetchStickerByRef {
        /// The sticker's filehash (the base64 SHA-256 of its
        /// decrypted file), the identity the sync set carries.
        filehash: String,
        /// The archived re-download reference.
        sticker_ref: StickerRef,
    },
    /// Fetch a video message's hosted poster (the full-size
    /// frame image the sender's client uploaded alongside the
    /// video) for display. Answered with `VideoPosterBytes` or
    /// `VideoPosterFetchFailed`. The bytes travel in memory
    /// only. The app asks for the poster when the payload
    /// carried no embedded thumbnail, so the tile can present
    /// the video's own frame. When the message is no longer in
    /// the session's protocol cache, the caller passes the
    /// archived [`PosterRef`] it stored with the message; without either source the fetch fails.
    FetchVideoPoster {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// Archived poster reference, when the caller has one.
        poster_ref: Option<PosterRef>,
    },
    /// Fetch the profile picture of one contact, group, or
    /// community for display. Answered with `AvatarBytes` when the
    /// identity has a picture, `AvatarMissing` when it has none or
    /// its privacy settings refuse the lookup. The backend
    /// resolves the address form itself: a contact known under a
    /// LID is looked up under its phone-number form when the
    /// session's LID-to-phone cache knows the mapping, so the
    /// picture provably belongs to the identity it labels.
    FetchAvatar {
        /// JID of the contact, group, or community.
        jid: String,
        /// The JID is a community parent group: its picture is
        /// served under the library's Community target, not the
        /// Group target every other @g.us uses.
        community: bool,
    },
    /// Ask for one identity's certified business name (the usync business query). Answered with
    /// [`BackendEvent::VerifiedNameResult`]; a transport
    /// failure emits nothing, so the caller may ask again.
    FetchVerifiedName {
        /// JID of the identity.
        jid: String,
    },
    /// Resolve the display titles of chats whose stored title is
    /// still a raw identifier (a group JID or a bare number).
    /// Sent by the app when the session connects, carrying every
    /// such chat, so no chat waits for an unrelated event to be
    /// healed. Answered per chat with `ChatRenamed` (and
    /// `SenderNamed` for a DM whose contact name resolves).
    /// Failures are retried a bounded number of times inside the
    /// backend; a chat that still cannot resolve stays raw and is
    /// reported again on the next connect.
    ResolveTitles {
        /// Chat JIDs whose titles are raw identifiers.
        jids: Vec<String>,
    },
    /// Ask the phone for the next older page of one chat's
    /// history (the protocol's on-demand history sync, a peer
    /// data operation). The anchor is the oldest message the
    /// archive already holds for the chat: the phone answers
    /// with messages older than it. The answer arrives later
    /// as ordinary history message upserts for the chat,
    /// followed by one [`BackendEvent::HistoryPageFetched`]
    /// saying how many landed and whether the phone's history
    /// is exhausted; a request the phone never answers is closed by the backend's own watchdog as
    /// [`BackendEvent::HistoryFetchFailed`]. Fire-and-forget: no event answers the command itself.
    FetchOlderMessages {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the oldest archived message.
        oldest_message_id: String,
        /// Whether the anchor message is my own.
        oldest_from_me: bool,
        /// Anchor timestamp, Unix milliseconds.
        oldest_timestamp_ms: i64,
    },
    /// Set or remove a group's profile picture. `Some` sets the
    /// picture to the given JPEG bytes (the caller crops and
    /// sizes them, the protocol carries them as is, exactly
    /// like the account's own picture); `None` removes it.
    /// Answered with [`BackendEvent::GroupPictureChanged`] on
    /// success and [`BackendEvent::GroupPictureFailed`] on
    /// failure: the protocol has no typed not-admin error, so a
    /// server refusal and a transport failure are worded
    /// differently in the failure message and neither is ever silent.
    SetGroupPicture {
        /// Group JID.
        chat_jid: String,
        /// New picture bytes, or `None` to remove the picture.
        image: Option<Vec<u8>>,
    },
    /// Look up a phone number and resolve the person behind it
    /// so a chat can be started with someone outside the
    /// roster. The number is taken as typed (formatting is
    /// stripped by the backend; the protocol wants the digits
    /// of the full international form). Answered with exactly
    /// one of [`BackendEvent::ContactResolved`] (the number is
    /// on WhatsApp and the chat is ready to open),
    /// [`BackendEvent::ContactNotFound`] (the number is not on
    /// WhatsApp: an answer, not an error), or [`BackendEvent::ContactLookupFailed`] (the lookup
    /// itself failed; never reported as "not on WhatsApp").
    LookupContact {
        /// The phone number as typed.
        phone: String,
    },
    /// Resolve a Meta username (an `@handle`) to the account
    /// behind it so a chat can be started with someone known
    /// only by username. The handle is taken as typed (a
    /// leading `@` is display-only and stripped). Some
    /// accounts protect their username with a key: callers
    /// pass it as `username_key` when the user supplied one.
    /// Answered with exactly one of
    /// [`BackendEvent::ContactResolved`] (the username
    /// resolved; the chat is ready to open, titled with the
    /// certified business name when one came back, else the
    /// `@handle`), [`BackendEvent::UsernameNotFound`] (no
    /// account answers to the handle: an answer, not an
    /// error), [`BackendEvent::UsernameKeyRequired`] (the
    /// account exists but withheld its identity until the
    /// lookup repeats with its username key), or
    /// [`BackendEvent::UsernameLookupFailed`] (the lookup
    /// itself failed; never reported as not found).
    LookupUsername {
        /// The username as typed, with or without `@`.
        username: String,
        /// The account's username key, when supplied.
        username_key: Option<String>,
    },
    /// Save a contact under a name (the new-contact form's
    /// Save action): writes the contact app-state mutation
    /// the official clients write, so the name syncs to the user's other linked devices and, when
    /// `save_on_primary` is set, lands in the phone's own
    /// address book. `full_name` and `first_name` are sent
    /// verbatim, exactly as the form collected them (the
    /// display name is derived from the first name by the
    /// receiving side). The number is taken as typed, like
    /// [`BackendCommand::LookupContact`]. `request_id` is the
    /// caller's per-session save counter, echoed in the
    /// outcome so a late answer to an abandoned save cannot
    /// be mistaken for a newer save of the same number. Answered with exactly one of
    /// [`BackendEvent::ContactSaved`] or [`BackendEvent::ContactSaveFailed`].
    SaveContact {
        /// The phone number as typed.
        phone: String,
        /// The contact's full name (first name and surname
        /// as the form joined them).
        full_name: String,
        /// The contact's first name.
        first_name: String,
        /// Also save the contact to the phone's address
        /// book, not only to the WhatsApp contact list.
        save_on_primary: bool,
        /// The caller's save counter for this dispatch.
        request_id: u64,
    },
    /// Remove a saved contact (the contact form's other half, answering the same surface that saves): writes the contact app-state REMOVE mutation the official clients write, so the saved entry
    /// leaves the WhatsApp contact list on this and every linked device. The receiving side of that mutation drops the contact from the address book it syncs; this command carries no separate
    /// phone-address-book operation. The chat itself, its messages and the person's account are untouched. The number is taken as typed, like [`BackendCommand::SaveContact`]. `request_id` is the
    /// caller's per-session removal counter, echoed in the outcome so a late answer to an abandoned removal cannot be mistaken for a newer one. Answered with exactly one of
    /// [`BackendEvent::ContactRemoved`] or [`BackendEvent::ContactRemoveFailed`]; removing a number that is not a saved contact fails.
    RemoveContact {
        /// The phone number as typed.
        phone: String,
        /// The caller's removal counter for this dispatch.
        request_id: u64,
    },
    /// Clear a chat's messages (the chat itself stays in the
    /// list). Destructive: the app confirms first, then applies
    /// the clearing locally at once, the same adoption the inbound clear path performs.
    ClearChat {
        /// Chat JID.
        chat_jid: String,
        /// Whether starred messages survive the clearing.
        keep_starred: bool,
    },
    /// Delete a chat entirely: its messages and its row in the
    /// list. Destructive: the app confirms first, then applies
    /// the deletion locally at once, the same adoption the inbound delete path performs.
    DeleteChat {
        /// Chat JID.
        chat_jid: String,
    },
    /// Mark a chat as unread (the app-state sync action, NOT the
    /// read-receipt path: marking unread must never send blue
    /// ticks). The app adopts the badge locally at once through
    /// the same state the inbound sync reports.
    MarkChatUnread {
        /// Chat JID.
        chat_jid: String,
    },
    /// Mark a chat as read (the app-state sync action, the pair
    /// of [`BackendCommand::MarkChatUnread`]): the read state
    /// syncs to the account's other devices, so a chat read here
    /// stops showing as unread on the phone. This is NOT the
    /// read-receipt path either: it carries no per-message
    /// receipts and is not gated by the read-receipts privacy
    /// toggle, which governs ticks shown to other people, not
    /// state shared between the user's own devices. The app
    /// sends it when a chat is read, alongside any receipts the toggle allows.
    MarkChatRead {
        /// Chat JID.
        chat_jid: String,
    },
    /// Send a contact card to a chat: the person's display name
    /// and phone number, carried as a vCard the receiving side renders as a contact card.
    SendContact {
        /// Chat JID.
        chat_jid: String,
        /// Caller-minted protocol ID for this send, with the
        /// same contract as [`BackendCommand::SendText`]'s.
        send_id: Option<String>,
        /// Display name of the person the card is about.
        name: String,
        /// Their phone number (international form; formatting is
        /// stripped by the backend's card builder).
        phone: String,
        /// Disappearing-messages timer of the chat, in seconds
        /// (`0` sends a normal, non-expiring message).
        ephemeral_secs: u32,
    },
    /// Report one message as spam. The report names exactly the
    /// message the user picked (its protocol ID, its sender and
    /// its timestamp from the archive); the backend files it
    /// through the protocol's spam-report call and answers [`BackendEvent::SpamReported`] or
    /// [`BackendEvent::SpamReportFailed`]. Reporting neither
    /// blocks the sender nor deletes the message: those are
    /// separate actions with their own commands.
    ReportSpam {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the reported message.
        message_id: String,
        /// Sender JID of the reported message, if any.
        sender_jid: Option<String>,
        /// The reported message's timestamp (unix seconds).
        message_timestamp: i64,
    },
    /// Fetch one chat partner's business profile. Answered
    /// with [`BackendEvent::BusinessProfileFetched`] (whose
    /// profile is `None` when the account has no business
    /// profile: an answer, not an error) or
    /// [`BackendEvent::BusinessProfileFetchFailed`].
    FetchBusinessProfile {
        /// Chat JID of the business.
        chat_jid: String,
    },
    /// Fetch one contact's About (their text status) from the
    /// server. Answered with [`BackendEvent::ContactAbout`];
    /// an empty About in the answer means the contact has none
    /// set, their privacy refuses the lookup, or the query
    /// failed: the three are indistinguishable on the wire and
    /// the panel simply shows no About section for all of them.
    FetchContactAbout {
        /// Chat JID of the contact.
        chat_jid: String,
    },
    /// Fetch the About texts of many contacts in one user-info
    /// round trip (the contacts facade's bulk query), for the
    /// contact pickers' second row line. Answered with
    /// [`BackendEvent::ContactsAbout`], which carries only the
    /// contacts that hold a non-empty About (an unanswered
    /// address and an empty About are both simply absent), or
    /// [`BackendEvent::ContactsAboutFailed`] when the query
    /// itself failed.
    FetchContactsAbout {
        /// Chat JIDs of the contacts to look up.
        jids: Vec<String>,
    },
    /// Fetch one contact's public identity (the contacts
    /// facade's user-info query): About, picture id, business
    /// flag and certified name, username, and the person's
    /// other address forms, in one round trip. Answered with
    /// [`BackendEvent::ContactInfo`] (whose info is `None`
    /// when the server holds no entry for the address: an
    /// answer, not an error) or
    /// [`BackendEvent::ContactInfoFailed`].
    FetchContactInfo {
        /// Chat JID of the contact.
        chat_jid: String,
    },
    /// Fetch one page of a business's product catalog.
    /// Answered with [`BackendEvent::CatalogFetched`],
    /// whose cursor feeds the next page's `after`, or
    /// [`BackendEvent::CatalogFetchFailed`].
    FetchCatalog {
        /// Chat JID of the business.
        chat_jid: String,
        /// Cursor of the page to fetch (`None` for the
        /// first page).
        after: Option<String>,
    },
    /// Fetch a business's catalog collections (each with
    /// its first products inline). Answered with
    /// [`BackendEvent::CollectionsFetched`] or
    /// [`BackendEvent::CollectionsFetchFailed`].
    FetchCollections {
        /// Chat JID of the business.
        chat_jid: String,
    },
    /// Fetch the bytes of one catalog product image (a
    /// hosted URL the catalog itself supplied). Answered
    /// with [`BackendEvent::ProductImageBytes`] or
    /// [`BackendEvent::ProductImageFetchFailed`].
    FetchProductImage {
        /// The image URL, verbatim from the catalog data.
        url: String,
    },
    /// Fetch one order's line items and totals. Both the
    /// id and the token come from the order message
    /// itself; the token is a per-order capability.
    /// Answered with [`BackendEvent::OrderDetailsFetched`]
    /// or [`BackendEvent::OrderDetailsFetchFailed`].
    FetchOrderDetails {
        /// Chat JID of the business the order was placed
        /// with.
        chat_jid: String,
        /// Order id from the order message.
        order_id: String,
        /// Order token from the order message.
        token: String,
    },
    /// Fetch the account's own business profile (the
    /// editor's read). Answered with
    /// [`BackendEvent::OwnBusinessProfileFetched`] (whose
    /// profile is `None` when the account has no business
    /// profile) or
    /// [`BackendEvent::OwnBusinessProfileFetchFailed`].
    FetchOwnBusinessProfile,
    /// Apply a delta to the account's own business
    /// profile. Answered with
    /// [`BackendEvent::OwnBusinessProfileSaved`] or
    /// [`BackendEvent::OwnBusinessProfileSaveFailed`].
    UpdateOwnBusinessProfile {
        /// The delta (only the changed fields are set).
        update: LiveBusinessProfileUpdate,
    },
    /// Fetch the business category directory (the list a
    /// category picker picks from), optionally narrowed by
    /// a typeahead query. Answered with
    /// [`BackendEvent::BusinessCategoriesFetched`] or
    /// [`BackendEvent::BusinessCategoriesFetchFailed`].
    FetchBusinessCategories {
        /// Typeahead search string (`None` for the
        /// unfiltered directory).
        query: Option<String>,
    },
    /// Create a label or rename/recolor an existing one
    /// (one upsert on the wire). The app applies it at
    /// once; a failure answers
    /// [`BackendEvent::LabelActionFailed`] carrying the
    /// attempted action, and the app rolls back.
    SaveLabel {
        /// Label id (the caller generates it for a new
        /// label; the wire treats it as an opaque key).
        label_id: String,
        /// Label name.
        name: String,
        /// Color index.
        color: i32,
    },
    /// Delete a label. Destructive: the app confirms
    /// first and applies only when
    /// [`BackendEvent::LabelDeleted`] answers; a failure
    /// answers [`BackendEvent::LabelDeleteFailed`] and
    /// nothing changes anywhere.
    DeleteLabel {
        /// Label id.
        label_id: String,
    },
    /// Add a label to a chat or remove it. The app
    /// applies it at once; a failure answers
    /// [`BackendEvent::LabelActionFailed`] and the app
    /// rolls back.
    SetChatLabel {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat carries the label.
        labeled: bool,
    },
    /// Add a label to one message or remove it. Same
    /// apply and rollback discipline as
    /// [`BackendCommand::SetChatLabel`].
    SetMessageLabel {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Whether the message carries the label.
        labeled: bool,
    },
    /// Create or edit a synced business quick reply (one
    /// upsert on the wire). The app applies it at once; a
    /// failure answers [`BackendEvent::QuickReplyFailed`]
    /// and the app rolls back.
    SaveQuickReply {
        /// Quick reply id (the caller generates it for a
        /// new reply).
        id: String,
        /// The `/`-typed trigger, without the slash.
        shortcut: String,
        /// The expanded message text.
        message: String,
        /// Extra search terms.
        keywords: Vec<String>,
        /// The usage count the reply already has (0 for a
        /// new one). The wire's upsert replaces the stored
        /// count, so the app passes the count it last saw;
        /// it is never user-facing input.
        count: i32,
    },
    /// Delete a synced business quick reply. The app
    /// confirms first and applies only when
    /// [`BackendEvent::QuickReplyDeleted`] answers; a
    /// failure answers
    /// [`BackendEvent::QuickReplyDeleteFailed`].
    DeleteQuickReply {
        /// Quick reply id.
        id: String,
    },
    /// Stop the backend worker.
    Shutdown,
}
