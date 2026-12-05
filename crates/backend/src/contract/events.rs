//! [`BackendEvent`]: everything a backend can report to the
//! app.

use super::types::*;
use crate::send_failure::{AccountRestriction, SendFailure};

/// An event from the backend to the UI. Parity between backends (the real session and the fake) is defined over event shapes and state convergence: for the
/// same command, every backend answers with the same typed events, applies the same refusal rules, and converges the app to the same state. Timing is deliberately NOT part of the contract: the real session's confirmations wait on the
/// server (and the `*Changed` events below are the adoption channel for changes made elsewhere), while the fake simulates that echo at zero latency. A test that needs a specific failure uses the fake's failure injection; the connection-lifecycle events (pairing expiry, bans, transport
/// loss, crashes) are produced only by a real transport or the process supervisor and are not simulated by any backend.
#[derive(Debug, Clone, PartialEq)]
// The PrivacyState payload (a settings map) makes this enum
// large, but events are infrequent and channel-passed by value
// deliberately: boxing the hot variants would tax every message.
#[allow(clippy::large_enum_variant)]
pub enum BackendEvent {
    /// A QR payload to render (replaces the previous one, payloads rotate while waiting for a scan).
    QrCode {
        /// The raw QR payload string.
        payload: String,
        /// How long this payload stays valid, as reported by the protocol library when it issued the code. A payload past its window is dead even if it is still on screen, so consumers must stop presenting it as scannable.
        valid_for: std::time::Duration,
    },
    /// Every QR payload for this session has expired unscanned. The protocol library stops issuing codes at this point (and closes the connection unless a pairing-code flow is still outstanding), so any code still held is dead.
    QrExpired,
    /// A pairing code to show the user (8 characters).
    PairCode {
        /// The pairing code.
        code: String,
    },
    /// The account is linked and connected. The server gated this link behind a passkey check (SHORTCAKE_PASSKEY): before the link can proceed, an authenticator holding a passkey already registered to the
    /// account must sign the server's WebAuthn request options. Carries the verbatim `PublicKeyCredentialRequestOptions` JSON; the answer is [`BackendCommand::SubmitPasskeyAssertion`].
    PasskeyRequired {
        /// The server's WebAuthn request options, verbatim JSON.
        request_options_json: String,
    },
    /// The passkey link reached the verification stage: show `code` and let the user confirm it matches the primary device, then send [`BackendCommand::ConfirmPasskeyLink`]. When `skip_handoff_ux` is set, continuity was already
    /// proven by the handoff proof and the code need not be shown; the confirmation command is still required from the host in the manually driven flow.
    PasskeyConfirmation {
        /// The 8-character (dashed) verification code.
        code: String,
        /// Whether the code display may be skipped (re-link with proven continuity).
        skip_handoff_ux: bool,
    },
    /// The passkey link failed. `continuation` distinguishes a failure at the verification stage (`true`) from one at the
    /// initial assertion stage (`false`).
    PasskeyFailed {
        /// Human-readable failure description.
        message: String,
        /// Whether the failure happened at the verification stage.
        continuation: bool,
    },
    /// The account is linked and connected.
    Connected {
        /// Human-readable account label (never a phone number in UI copy beyond what the protocol itself reports).
        account: String,
    },
    /// The device was logged out (by the phone or the server).
    LoggedOut,
    /// The account is temporarily banned by the server.
    TemporaryBan {
        /// Server ban reason code.
        code: u32,
    },
    /// The account itself is under a WhatsApp reachout restriction right now (see [`AccountRestriction`]). The backend reports this only from the server's own restriction
    /// state, read back after a restriction-shaped send failure or once at session connect; it is never inferred from a generic send error.
    AccountRestricted {
        /// The confirmed restriction.
        restriction: AccountRestriction,
    },
    /// The Meta AI bot this account is offered, read from the server's bot directory once per connect. `Some` carries the bot's chat JID (a `@bot` address); `None` means the
    /// directory was read and offers this account no Meta AI bot: availability is server-gated per account and region, so the app hides its Meta AI entry on `None` instead of
    /// presenting a chat that could never answer. A directory read that fails is not reported at all (the backend stays silent, like its other connect-time fetches), so this
    /// event only ever states what the server actually said. The persona a send to the bot must carry stays inside the backend; the app needs only the address.
    MetaAiOffered {
        /// Chat JID of the offered Meta AI bot, or `None` when the server offers none.
        chat_jid: Option<String>,
    },
    /// A chat appeared or changed.
    ChatUpsert(LiveChat),
    /// A community was created by this client (the answer to [`BackendCommand::CreateCommunity`]). The community's announcement group shares the community JID, so the JID doubles as the announcement chat's address.
    CommunityCreated {
        /// JID of the new community (also its announcement group).
        jid: String,
        /// The community's name, as created.
        name: String,
    },
    /// Groups were linked into a community (the answer to [`BackendCommand::LinkCommunityGroups`]).
    CommunityGroupsLinked {
        /// Community (parent group) JID.
        community_jid: String,
        /// Group JIDs that are now linked subgroups.
        linked: Vec<String>,
        /// Groups the server refused, as (group JID, server error code) pairs.
        failed: Vec<(String, u32)>,
    },
    /// Groups were unlinked from a community (the answer to [`BackendCommand::UnlinkCommunityGroups`]).
    CommunityGroupsUnlinked {
        /// Community (parent group) JID.
        community_jid: String,
        /// Group JIDs that are no longer linked.
        unlinked: Vec<String>,
        /// Groups the server refused, as (group JID, server error code) pairs.
        failed: Vec<(String, u32)>,
    },
    /// A subgroup was created inside a community (the answer to [`BackendCommand::CreateCommunitySubgroup`]). The roster entry carries its community parent.
    CommunitySubgroupCreated {
        /// Community (parent group) JID.
        community_jid: String,
        /// The new subgroup's roster entry.
        group: LiveChat,
    },
    /// Participants were removed from a community (the answer to [`BackendCommand::RemoveCommunityParticipants`]).
    CommunityParticipantsRemoved {
        /// Community (parent group) JID.
        community_jid: String,
        /// Participant JIDs that were removed.
        participants: Vec<String>,
    },
    /// A community was deactivated (the answer to [`BackendCommand::DeactivateCommunity`]). Its subgroups survive as ordinary groups; the host clears their parent tags and drops the parent chat locally.
    CommunityDeactivated {
        /// Community (parent group) JID.
        community_jid: String,
    },
    /// The communities this account participates in (the answer to [`BackendCommand::FetchParticipatingCommunities`]). This is the server's set: the host
    /// replaces its locally derived community set with exactly these entries.
    ParticipatingCommunities {
        /// One overview per participating community.
        communities: Vec<CommunityOverview>,
    },
    /// One community's subgroups (the answer to [`BackendCommand::FetchCommunitySubgroups`]). The list is
    /// the server's current list for the community; whether the account belongs to a subgroup is read off the host's roster, not carried here.
    CommunitySubgroups {
        /// Community (parent group) JID.
        community_jid: String,
        /// The community's subgroups, in server order.
        subgroups: Vec<CommunitySubgroupInfo>,
    },
    /// A subgroup join landed (the answer to [`BackendCommand::JoinCommunitySubgroup`]). The roster entry carries its community parent.
    CommunitySubgroupJoined {
        /// Community (parent group) JID.
        community_jid: String,
        /// The joined subgroup's roster entry.
        group: LiveChat,
    },
    /// A subgroup join was received but requires membership approval (the answer to [`BackendCommand::JoinCommunitySubgroup`]): the account
    /// is not in the group yet and no roster entry follows unless an admin approves the request.
    CommunitySubgroupJoinApprovalRequired {
        /// Community (parent group) JID.
        community_jid: String,
        /// Subgroup JID whose join is pending approval.
        subgroup_jid: String,
    },
    /// A community query failed: the failure answer to [`BackendCommand::FetchParticipatingCommunities`],
    /// [`BackendCommand::FetchCommunitySubgroups`] and [`BackendCommand::FetchCommunityLinkedParticipants`],
    /// so the app can release the failed query's latch and ask again instead of waiting out the session.
    CommunityQueryFailed {
        /// The community the query was about; `None` for the participating fetch, which has no single community.
        community_jid: Option<String>,
        /// What failed, in words.
        message: String,
    },
    /// The participants across all of a community's linked groups (the answer to [`BackendCommand::FetchCommunityLinkedParticipants`]).
    /// Rows have the same shape as a `GroupMembers` answer.
    CommunityLinkedParticipants {
        /// Community (parent group) JID.
        community_jid: String,
        /// (jid, display name, is admin, member label) rows.
        members: Vec<GroupMemberRow>,
    },
    /// A message appeared or changed.
    MessageUpsert(LiveMessage),
    /// A message this client sent was accepted by the server, with the protocol ID it went out under: the caller-minted `send_id` when the command carried one, otherwise the ID the library assigned at dispatch. The UI binds its
    /// pending local echo to this ID, so the backend's own upsert and later receipts find the message directly instead of guessing by content.
    MessageSent {
        /// Chat JID the message went to.
        chat_jid: String,
        /// Protocol ID assigned to the sent message.
        message_id: String,
        /// The caller-minted echo ID this confirmation belongs
        /// to, when the send's protocol ID was assigned by the
        /// library instead of carried from the command (a channel
        /// comment: the comments facade mints its own ID and
        /// accepts no caller-chosen one). The app binds a
        /// correlated confirmation to that exact echo only, never
        /// to the oldest pending echo of the chat: two sends in
        /// flight in one chat must not settle each other's
        /// echoes. `None` for every send whose `message_id` is
        /// the ID its command carried, where the echo already
        /// answers to that name directly.
        echo_id: Option<String>,
    },
    /// A message this client tried to send to a chat never reached the server: a text, media, location, contact, interactive, or interactive-response send failed. The event names the send's protocol ID (`message_id`: the
    /// caller-minted [`BackendCommand`] `send_id` when one was supplied, otherwise the ID the backend minted at dispatch), so the app binds the failure to that exact echo rather than guessing by order. The failure means
    /// UNCONFIRMED, not never sent: a failure after the stanza was written (a timeout at the write stage) can still have landed, which is why the app keeps the echo's ID bound and lets a later upsert or receipt for the same
    /// ID reconcile it. The app renders its own localized sentence from `failure`. Deliberately not the generic [`BackendEvent::Error`]: that path carries every backend failure, so the app had to guess from the message text
    /// which errors were send failures; this event is that answer, typed. The raw library error is in the backend's log with its stage, never in this event.
    MessageSendFailed {
        /// Chat JID the message was addressed to.
        chat_jid: String,
        /// Protocol ID the failed send carried.
        message_id: String,
        /// The structured failure (kind and stage).
        failure: SendFailure,
    },
    /// A delivery/read receipt. Most kinds report on outgoing messages; the self kinds instead report the
    /// account holder reading incoming messages on another device.
    Receipt {
        /// Chat JID.
        chat_jid: String,
        /// Protocol IDs the receipt covers.
        message_ids: Vec<String>,
        /// Receipt kind.
        kind: ReceiptKind,
        /// Unix timestamp (seconds) of the receipt.
        at: i64,
        /// JID of the receipt actor, when the wire names one. In a group, one member's receipt must not advance a message to Read for everyone.
        actor: Option<String>,
    },
    /// Someone reacted to a message (full per-sender mapping is the app's job; this carries one actor's current emoji).
    ReactionUpdate {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Who reacted (display name or JID user part).
        actor: String,
        /// Their current emoji; empty means removed.
        emoji: String,
    },
    /// A [`BackendCommand::React`] never reached the server: the target was invalid (a group target without its author) or the send itself failed. The app rolls the optimistic reaction back to
    /// the last state the server confirmed and shows `message` as the notice. Deliberately not the generic [`BackendEvent::Error`]: that path also fails pending message echoes, which a
    /// refused reaction must not touch.
    ReactionFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Why the reaction failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::StarMessage`] never reached the server: the target was invalid (a group target without its author) or the send itself failed. The app rolls the optimistic star back
    /// to the last state the server confirmed and shows `message` as the notice. Deliberately not the generic [`BackendEvent::Error`], for the same reason as
    /// [`BackendEvent::ReactionFailed`]: that path also fails pending message echoes, which a refused star must not touch, and it cannot name the message to roll back.
    StarFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Why the star failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::PinMessage`] never reached the server: the pin counterpart of [`BackendEvent::StarFailed`], with the same contract.
    /// The app rolls the optimistic pin back and shows `message` as the notice.
    PinFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Why the pin failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::KeepMessage`] never reached the server: the keep counterpart of [`BackendEvent::StarFailed`], with the same contract.
    /// The app rolls the optimistic kept state back and shows `message` as the notice.
    KeepFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the target message.
        message_id: String,
        /// Why the keep failed, in user words.
        message: String,
    },
    /// A message's kept state changed on the server: kept or un-kept from another device (a keep made on the phone
    /// arrives as a keep add-on message, which the backend translates into this event instead of a bubble). A keep set from this client goes out as
    /// [`BackendCommand::KeepMessage`] and applies locally at once, without waiting for this event.
    MessageKept {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the kept message.
        message_id: String,
        /// Whether the message is kept now.
        kept: bool,
    },
    /// A [`BackendCommand::ReportSpam`] was accepted by the server: the report is filed.
    SpamReported {
        /// Chat JID the reported message belongs to.
        chat_jid: String,
    },
    /// A [`BackendCommand::ReportSpam`] never reached the server, or the server refused it. The app shows
    /// `message` as the notice; nothing was reported.
    SpamReportFailed {
        /// Why the report failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::PostTextStatus`] reached the server: the text status is posted. The app adopts `text` as its
    /// current status for the rest of the session, and keeps `message_id` so the post can be revoked with [`BackendCommand::DeleteStatus`].
    StatusPosted {
        /// The status text that was posted.
        text: String,
        /// Protocol ID of the posted status.
        message_id: String,
    },
    /// A [`BackendCommand::PostMediaStatus`] reached the server: the photo or video status is posted. Carries the full
    /// [`LiveStatus`] so the app adopts the post into My Status exactly like a received one: viewable in this session and deletable by its protocol ID.
    StatusMediaPosted {
        /// The posted status.
        status: Box<LiveStatus>,
    },
    /// A status update arrived: someone in the account's audience posted one, the account's own
    /// post was delivered back, or history sync redelivered one the server still holds. Statuses
    /// arrive while the client is linked (and through history sync at link time); there is no fetch
    /// for them, so a status posted and expired while the client was offline never appears.
    /// Re-delivery of a status the app already holds carries the same ID and replaces it.
    StatusReceived {
        /// The received status.
        status: Box<LiveStatus>,
    },
    /// A [`BackendCommand::DeleteStatus`] reached the server:
    /// one of my own statuses is revoked. The app drops it from My Status.
    StatusDeleted {
        /// Protocol ID of the deleted status.
        message_id: String,
    },
    /// A [`BackendCommand::DeleteStatus`] never reached the server. The status stays in My Status and the app shows
    /// `message` where the delete was attempted.
    StatusDeleteFailed {
        /// Protocol ID of the status that could not be deleted.
        message_id: String,
        /// Why the delete failed, in user words.
        message: String,
    },
    /// The channel list landed (answering [`BackendCommand::FetchChannels`]): every channel this
    /// account follows, owns or admins, with fresh metadata.
    /// Replaces the app's channel cache wholesale.
    ChannelsListed {
        /// The channels, in the server's order.
        channels: Vec<LiveChannel>,
    },
    /// A [`BackendCommand::FetchChannels`] failed; the app keeps the channel cache it already had.
    ChannelsListFailed {
        /// Why the list failed, in user words.
        message: String,
    },
    /// A channel lookup by invite code landed (answering [`BackendCommand::LookupChannel`]).
    ChannelFound {
        /// The channel behind the invite code.
        channel: LiveChannel,
        /// The submitted invite text this answer is for,
        /// echoed so the app can tell a late answer for a
        /// superseded query from the answer it waits for.
        code: String,
    },
    /// A [`BackendCommand::LookupChannel`] found nothing or failed; `message` says which, in user words.
    ChannelLookupFailed {
        /// Why the lookup failed, in user words.
        message: String,
        /// The submitted invite text this failure is for,
        /// echoed like [`BackendEvent::ChannelFound`]'s.
        code: String,
    },
    /// A [`BackendCommand::FollowChannel`] landed: the account now follows the channel.
    ChannelFollowed {
        /// The channel, with its post-follow role.
        channel: LiveChannel,
    },
    /// A [`BackendCommand::FollowChannel`] failed; the account's role in the channel is unchanged.
    ChannelFollowFailed {
        /// Channel JID that could not be followed.
        jid: String,
        /// Why the follow failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::UnfollowChannel`] landed: the account no longer follows the channel.
    ChannelUnfollowed {
        /// Channel JID that was unfollowed.
        jid: String,
    },
    /// A [`BackendCommand::UnfollowChannel`] failed; the account still follows the channel.
    ChannelUnfollowFailed {
        /// Channel JID that could not be unfollowed.
        jid: String,
        /// Why the unfollow failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::CreateChannel`] landed: the account owns a new channel.
    ChannelCreated {
        /// The new channel.
        channel: LiveChannel,
    },
    /// A [`BackendCommand::CreateChannel`] failed; no channel was created.
    ChannelCreateFailed {
        /// Why the creation failed, in user words.
        message: String,
    },
    /// A channel history page landed (answering [`BackendCommand::FetchChannelHistory`]): its
    /// messages were already delivered as ordinary message upserts for the channel's chat before this event.
    ChannelHistoryFetched {
        /// Channel JID the page belongs to.
        jid: String,
        /// How many updates the page carried.
        added: u32,
        /// True when the page was short or empty: the channel has no older updates to page to.
        end_of_history: bool,
    },
    /// A [`BackendCommand::FetchChannelHistory`] failed; the
    /// channel's updates stay as they were and a later open or scroll may retry.
    ChannelHistoryFailed {
        /// Channel JID the fetch was for.
        jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// Reaction and poll counters for one channel update changed (a channel live update, armed by
    /// [`BackendCommand::WatchChannel`]). The app replaces
    /// the named update's reaction summary and poll tallies with these.
    ChannelCountersUpdated {
        /// The counters, keyed by the update's server ID.
        counters: LiveChannelCounters,
    },
    /// A [`BackendCommand::ReactToChannelUpdate`] landed.
    ChannelReactionSet {
        /// Channel JID.
        jid: String,
        /// Server ID of the update.
        server_id: u64,
        /// The reaction now in effect (empty when removed).
        emoji: String,
    },
    /// A [`BackendCommand::ReactToChannelUpdate`] failed;
    /// the app's optimistic reaction for the update is rolled back.
    ChannelReactionFailed {
        /// Channel JID.
        jid: String,
        /// Server ID of the update.
        server_id: u64,
        /// Why the reaction failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::CreateChannelPoll`] was accepted
    /// by the server. The poll update itself arrives through the live-update and history paths.
    ChannelPollCreated {
        /// Channel JID the poll was posted to.
        jid: String,
    },
    /// A [`BackendCommand::CreateChannelPoll`] failed; no poll was posted.
    ChannelPollFailed {
        /// Channel JID the poll was meant for.
        jid: String,
        /// Why the poll failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::VoteChannelPoll`] landed.
    ChannelPollVoted {
        /// Channel JID.
        jid: String,
        /// Server ID of the poll update.
        server_id: u64,
    },
    /// A [`BackendCommand::VoteChannelPoll`] failed; the app's optimistic vote is rolled back.
    ChannelPollVoteFailed {
        /// Channel JID.
        jid: String,
        /// Server ID of the poll update.
        server_id: u64,
        /// Why the vote failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::EditChannelUpdate`] landed.
    ChannelUpdateEdited {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the edited update.
        message_id: String,
    },
    /// A [`BackendCommand::EditChannelUpdate`] failed; the update keeps its previous text.
    ChannelUpdateEditFailed {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the update.
        message_id: String,
        /// Why the edit failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::RevokeChannelUpdate`] landed.
    ChannelUpdateRevoked {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the revoked update.
        message_id: String,
    },
    /// A [`BackendCommand::RevokeChannelUpdate`] failed; the update stays published.
    ChannelUpdateRevokeFailed {
        /// Channel JID.
        jid: String,
        /// Protocol ID of the update.
        message_id: String,
        /// Why the revoke failed, in user words.
        message: String,
    },
    /// A channel info payload landed (answering [`BackendCommand::FetchChannelInfo`]).
    ChannelInfoFetched {
        /// The info payload.
        info: LiveChannelInfo,
    },
    /// A [`BackendCommand::FetchChannelInfo`] failed.
    ChannelInfoFailed {
        /// Channel JID the fetch was for.
        jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::SetChannelMuted`] landed.
    ChannelMuteSet {
        /// Channel JID.
        jid: String,
        /// The mute state now in effect.
        muted: bool,
    },
    /// A [`BackendCommand::SetChannelMuted`] failed; the channel's mute state is unchanged.
    ChannelMuteFailed {
        /// Channel JID.
        jid: String,
        /// Why the change failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::UpdateChannelInfo`] landed: the channel carries its new name and/or description.
    ChannelInfoUpdated {
        /// The channel with its refreshed metadata.
        channel: LiveChannel,
    },
    /// A [`BackendCommand::UpdateChannelInfo`] failed; the channel's name and description are unchanged.
    ChannelInfoUpdateFailed {
        /// Channel JID.
        jid: String,
        /// Why the edit failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::SetChannelPicture`] landed. The app drops the channel's cached picture and refetches
    /// through the normal avatar funnel, like a group's.
    ChannelPictureChanged {
        /// Channel JID.
        jid: String,
    },
    /// A [`BackendCommand::SetChannelPicture`] failed; the channel's picture is unchanged.
    ChannelPictureFailed {
        /// Channel JID.
        jid: String,
        /// Why the change failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::TransferChannelOwnership`] landed: the named account owns the channel now and
    /// this account stays on as an admin.
    ChannelOwnershipTransferred {
        /// Channel JID.
        jid: String,
        /// JID of the new owner.
        user_jid: String,
    },
    /// A [`BackendCommand::TransferChannelOwnership`] failed; this account still owns the channel.
    ChannelOwnershipTransferFailed {
        /// Channel JID.
        jid: String,
        /// Why the transfer failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::DemoteChannelAdmin`] landed: the named account follows the channel as a plain follower
    /// again.
    ChannelAdminDemoted {
        /// Channel JID.
        jid: String,
        /// JID of the demoted admin.
        user_jid: String,
    },
    /// A [`BackendCommand::DemoteChannelAdmin`] failed; the named account keeps its admin role.
    ChannelAdminDemoteFailed {
        /// Channel JID.
        jid: String,
        /// Why the demotion failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::SetChannelFollowerMuted`] landed.
    ChannelFollowerMuteSet {
        /// Channel JID.
        jid: String,
        /// The mute state now in effect.
        muted: bool,
    },
    /// A [`BackendCommand::SetChannelFollowerMuted`] failed; the follower-activity mute state is unchanged.
    ChannelFollowerMuteFailed {
        /// Channel JID.
        jid: String,
        /// Why the change failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::PostTextStatus`] never reached the server: the text was empty, the audience was empty or
    /// unusable, or the send itself failed. The app keeps its
    /// previous status state and shows `message` where the post
    /// was attempted. Deliberately not the generic [`BackendEvent::Error`], for the same reason as
    /// [`BackendEvent::StarFailed`]: that path also fails pending
    /// message echoes, which a refused status post must not touch.
    StatusPostFailed {
        /// Why the post failed, in user words.
        message: String,
    },
    /// A vote landed on a poll. Votes arrive on the wire as separate encrypted messages; the backend decrypts them
    /// with the poll's creation secret and reports the voter's
    /// full current selection (last-vote-wins: a later event for
    /// the same voter replaces the earlier one wholesale, and an empty selection means the voter cleared their vote).
    /// Aggregating the selections into tallies is the app's job.
    /// A vote whose poll secret the backend does not know cannot be decrypted and is never reported.
    PollVote {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the poll message.
        message_id: String,
        /// JID of the voter.
        voter_jid: String,
        /// True when the vote is the account's own (cast from this or another of the account's devices).
        from_me: bool,
        /// Option indices the voter currently selects.
        selected: Vec<usize>,
    },
    /// A [`BackendCommand::VotePoll`] never reached the server: the poll's creation secret is unavailable on
    /// this device, an address was invalid, or the send itself failed. The app rolls the optimistic vote back
    /// to the selection it replaced and shows `message` as the notice. The poll counterpart of
    /// [`BackendEvent::StarFailed`], with the same contract.
    PollVoteFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the poll message.
        message_id: String,
        /// Why the vote failed, in user words.
        message: String,
    },
    /// A response to an event landed. Responses arrive on the wire as separate encrypted messages; the backend
    /// decrypts them with the event's creation secret and reports the responder's current answer (last-response-
    /// wins: a later event for the same responder replaces the earlier one wholesale). Aggregating the answers into
    /// tallies is the app's job. A response whose event secret the backend does not know cannot be decrypted and is
    /// never reported. The event counterpart of [`BackendEvent::PollVote`].
    EventResponse {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// JID of the responder.
        responder_jid: String,
        /// True when the response is the account's own (cast from this or another of the account's devices).
        from_me: bool,
        /// The responder's current answer.
        response: EventRsvp,
        /// Extra guests the responder is bringing, when stated.
        extra_guest_count: Option<i32>,
    },
    /// A [`BackendCommand::RespondEvent`] never reached the server: the event's creation secret is unavailable on
    /// this device, an address was invalid, or the send itself failed. The app rolls the optimistic response back to
    /// the answer it replaced and shows `message` as the notice. The event counterpart of
    /// [`BackendEvent::PollVoteFailed`], with the same contract.
    EventRespondFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// Why the response failed, in user words.
        message: String,
    },
    /// An event was edited by its organizer (a cancellation is an edit with `canceled` set). The edit replaces the
    /// whole event payload, so every field rides along, in the
    /// same shape as [`LiveMessageKind::Event`]. Own edits made
    /// from another of the account's devices arrive here too; the app applies the payload as the event's new state.
    EventEdited {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// Event name.
        name: String,
        /// Free-text details (may be empty).
        description: String,
        /// Start, unix seconds (0 when the payload stated none).
        start_time: i64,
        /// End, unix seconds (0 when the event has no end).
        end_time: i64,
        /// Place label the payload states (may be empty).
        location: String,
        /// Join/call link (may be empty).
        join_link: String,
        /// The event is a scheduled call.
        scheduled_call: bool,
        /// Extra guests are allowed.
        extra_guests: bool,
        /// The organizer cancelled the event with this edit.
        canceled: bool,
    },
    /// A [`BackendCommand::EditEvent`] never reached the server: the event's creation secret is unavailable on
    /// this device, an address was invalid, or the send itself
    /// failed. The app restores the event's previous fields and
    /// shows `message` as the notice. The event counterpart of
    /// [`BackendEvent::EditMessageFailed`], with the same contract.
    EventEditFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the event message.
        message_id: String,
        /// Why the edit failed, in user words.
        message: String,
    },
    /// A message was edited by its sender.
    MessageEdited {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the edited message.
        message_id: String,
        /// Replacement body.
        new_body: String,
    },
    /// A message was deleted for everyone by its sender.
    MessageRevoked {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the revoked message.
        message_id: String,
    },
    /// A [`BackendCommand::EditMessage`] never reached the server. The app restores the message's previous body
    /// and shows `message` as the notice. The edit counterpart
    /// of [`BackendEvent::StarFailed`], with the same contract.
    EditMessageFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Why the edit failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::RevokeMessage`] never reached the server: the message was not deleted for anyone. The app
    /// restores the message's not-deleted state and shows `message` as the notice. The revoke counterpart of
    /// [`BackendEvent::StarFailed`], with the same contract.
    RevokeMessageFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Why the revoke failed, in user words.
        message: String,
    },
    /// A chat's disappearing-messages timer changed: set from this client (the echo of
    /// [`BackendCommand::SetDisappearingTimer`]) or by another participant / device. `duration_secs` is `0` for off.
    DisappearingChanged {
        /// Chat JID.
        chat_jid: String,
        /// New timer in seconds (`0` is off).
        duration_secs: u32,
    },
    /// The account-wide default disappearing-messages timer changed on another device (the phone included): the
    /// server pushes it as an account sync notification, and the
    /// app adopts it the way it adopts a fetched privacy setting.
    /// There is no fetch for this value; this event is the only
    /// reconciliation channel, so a default changed while this
    /// client was offline is adopted when the sync delivers it.
    DefaultDisappearingTimerChanged {
        /// New default timer in seconds (`0` is off).
        duration_secs: u32,
    },
    /// The account's link-previews preference changed on another device (the phone included): app-state sync
    /// carries it as `setting_disableLinkPreviews`, and the app
    /// adopts it into the persisted toggle the way it adopts a
    /// pushed default timer. There is no fetch for this value; this event is the only reconciliation channel, so a
    /// change made while this client was offline is adopted when the sync delivers it.
    LinkPreviewsChanged {
        /// True when outgoing link previews are generated.
        enabled: bool,
    },
    /// A chat's mute state changed on the server: muted or unmuted from another device, or the account state as a
    /// full sync reports it. This is the authoritative path for
    /// mute changes made elsewhere; a mute set from this client
    /// goes out as [`BackendCommand::ChatAction`] and applies locally at once, without waiting for this event.
    MuteChanged {
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat is muted now. A timed mute whose end has passed reports `false`.
        muted: bool,
        /// Unix second at which a timed mute ends; `0` when unmuted or muted indefinitely.
        mute_until: i64,
    },
    /// A status author's mute state changed on the server:
    /// muted or unmuted from another device, or the account state as a full sync reports it (the library dispatches
    /// the app-state user-status-mute action as its own event). This is the authoritative path for status
    /// mutes made elsewhere; a mute set from this client goes out as [`BackendCommand::SetStatusMute`] and applies
    /// locally at once, without waiting for this event.
    StatusMuteChanged {
        /// Status author JID.
        author_jid: String,
        /// Whether the author's statuses are muted now.
        muted: bool,
    },
    /// A chat's pin state changed on the server: pinned or unpinned from another device, or the account state as a
    /// full sync reports it. This is the authoritative path for
    /// pin changes made elsewhere; a pin set from this client goes out as [`BackendCommand::ChatAction`] and applies
    /// locally at once, without waiting for this event.
    PinChanged {
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat is pinned now.
        pinned: bool,
    },
    /// A chat's archive state changed on the server: archived or unarchived from another device, or the account state
    /// as a full sync reports it. This is the authoritative
    /// path for archive changes made elsewhere; an archive set from this client goes out as
    /// [`BackendCommand::ChatAction`] and applies locally at once, without waiting for this event.
    ArchiveChanged {
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat is archived now.
        archived: bool,
    },
    /// A chat's lock state changed on the server: locked or unlocked from another device, or the account state as
    /// a full sync reports it (the link-time delivery of the phone's locked set rides this path). This is the
    /// authoritative path for lock changes made elsewhere; a lock set from this client goes out as
    /// [`BackendCommand::ChatAction`] and applies locally at once, without waiting for this event.
    LockChanged {
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat is locked now.
        locked: bool,
    },
    /// A message's star state changed on the server: starred or
    /// unstarred from another device, or the account state as a
    /// full sync reports it. This is the authoritative path for
    /// star changes made elsewhere; a star set from this client
    /// goes out as [`BackendCommand::StarMessage`] and applies locally at once, without waiting for this event.
    StarChanged {
        /// Chat JID the message belongs to.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Whether the message is starred now.
        starred: bool,
    },
    /// A chat's read state changed on the server: marked read or
    /// marked unread from another device, or the account state
    /// as a full sync reports it. This is state adoption only:
    /// the device that made the change already sent any read receipts, so the app must never answer this event with
    /// [`BackendCommand::MarkAsRead`]. A read set from this
    /// client goes out as that command (the receipt path) and clears the badge locally at once.
    ChatReadChanged {
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat is read now.
        read: bool,
        /// Unread count to adopt when `read` is false: the number of messages the sync action's message range
        /// lists as unread (0 when it lists none). Ignored when `read` is true; the count is 0 then.
        unread_count: u32,
    },
    /// A chat was deleted on the server (deleted on the phone, or this client's own [`BackendCommand::DeleteChat`]
    /// confirmed back). The app removes the chat from its list,
    /// its session mirror and its archive. A deletion made from this client applies locally only when this event
    /// confirms it: nothing is destroyed on a command whose outcome is not yet known.
    ChatDeleted {
        /// Chat JID.
        chat_jid: String,
        /// Whether this deletion was replayed by a snapshot
        /// app-state resync (see [`BackendCommand::ResyncAppState`]):
        /// the replay re-emits the account's stored mutations,
        /// so a deletion it carries names what the server once
        /// recorded, not a fresh instruction to wipe the local
        /// archive. The app suppresses the local archive
        /// deletion for replayed events; a deletion arriving
        /// outside a replay (`false`) applies in full.
        from_snapshot_replay: bool,
    },
    /// A chat's messages were cleared on the server (cleared on the phone, or this client's own
    /// [`BackendCommand::ClearChat`] confirmed back; the chat itself stays in the list). The app removes the cleared
    /// messages from its session mirror and its archive; the chat, its list position and its settings are untouched.
    /// A clearing made from this client applies locally only
    /// when this event confirms it, for the same reason as [`BackendEvent::ChatDeleted`].
    ChatCleared {
        /// Chat JID.
        chat_jid: String,
        /// Whether the clear deleted starred messages too
        /// (the clearing device's choice). When this is false, starred messages survive the clear.
        delete_starred: bool,
        /// The clear's bound, from the sync action's message range: messages stamped at or before this Unix
        /// timestamp (seconds) are cleared; later messages are not the clear's to remove. `None` when the
        /// action carries no bound; the clear then covers the whole chat.
        last_message_timestamp: Option<i64>,
        /// Whether this clear was replayed by a snapshot
        /// app-state resync, with the same meaning as
        /// [`BackendEvent::ChatDeleted`]'s tag: the app
        /// suppresses the local archive deletion for a
        /// replayed clear.
        from_snapshot_replay: bool,
    },
    /// A [`BackendCommand::ResyncAppState`] finished with every
    /// app-state collection synced: the server's snapshot was
    /// replayed, so the app's synced favorites, labels, privacy
    /// and chat actions now reflect the server's state. The
    /// replayed mutations themselves arrive as their usual
    /// events alongside this one.
    AppStateResynced,
    /// A [`BackendCommand::ResyncAppState`] did not complete:
    /// it never reached the server, another resync was already
    /// running, or some collections were left unsynced (the
    /// server refused them, or a retryable failure stopped the
    /// run). The app keeps the state it already had and shows
    /// `message` where the resync was attempted.
    AppStateResyncFailed {
        /// Why the resync failed, in user words.
        message: String,
    },
    /// One message was deleted for the account on the server (deleted with "delete for me" on the phone): it is
    /// gone from the account's own view but was not revoked for anyone else. The app removes it from its session
    /// mirror and its archive. A delete made from this client goes out as [`BackendCommand::DeleteMessageForMe`] and
    /// applies locally at once through the same adoption, without waiting for this event.
    MessageDeletedForMe {
        /// Chat JID the message belongs to.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Whether this deletion was replayed by a snapshot
        /// app-state resync (see [`BackendCommand::ResyncAppState`]):
        /// the app suppresses the local archive deletion for
        /// replayed events; a deletion arriving outside a replay
        /// (`false`) applies in full.
        from_snapshot_replay: bool,
    },
    /// A [`BackendCommand::ChatAction`] never reached the server. The app rolls the chat's archive/pin/mute state
    /// back to the snapshot it took when the action was sent and shows `message` as the notice. The chat-action
    /// counterpart of [`BackendEvent::StarFailed`], with the same contract.
    ChatActionFailed {
        /// Chat JID.
        chat_jid: String,
        /// The action that failed.
        action: ChatAction,
        /// Why the action failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::ClearChat`] never reached the server. Nothing was cleared anywhere: the app staged
    /// no local deletion for the command, so there is nothing to restore; it only shows `message` as the notice.
    ClearChatFailed {
        /// Chat JID.
        chat_jid: String,
        /// Why the clear failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::DeleteChat`] never reached the server. Nothing was deleted anywhere: the app staged
    /// no local deletion for the command, so there is nothing to restore; it only shows `message` as the notice.
    DeleteChatFailed {
        /// Chat JID.
        chat_jid: String,
        /// Why the delete failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::DeleteMessageForMe`] never reached the server. The app restores the message it removed
    /// optimistically (its archive row included) and shows `message` as the notice. The delete-for-me counterpart
    /// of [`BackendEvent::StarFailed`], with the same contract.
    DeleteForMeFailed {
        /// Chat JID the message belongs to.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Why the delete failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::MarkChatUnread`] never reached the server. The app removes the unread badge it set
    /// optimistically and shows `message` as the notice.
    MarkUnreadFailed {
        /// Chat JID.
        chat_jid: String,
        /// Why marking unread failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::MarkChatRead`] never reached the server. The chat stays read in this app (the read really
    /// happened here); only the sync to the account's other
    /// devices failed, so the app shows `message` as the notice and changes nothing else.
    MarkReadFailed {
        /// Chat JID.
        chat_jid: String,
        /// Why marking read failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::BlockContact`] never reached the server. The app restores the blocked set (and its
    /// persisted copy) to the state before the toggle and shows `message` as the notice.
    BlockFailed {
        /// JID of the contact the toggle named.
        chat_jid: String,
        /// Why the toggle failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::SetGroupInfo`] was accepted by the server: every field the command carried is saved. The
    /// app applies the new title and shows its saved notice
    /// only from this event, never at click time.
    GroupInfoSaved {
        /// Chat JID of the group.
        chat_jid: String,
    },
    /// A [`BackendCommand::SetGroupInfo`] failed on the
    /// server: a field the command carried was refused or the
    /// send failed. The app keeps the group's previous title and shows `message` as the notice.
    GroupInfoFailed {
        /// Chat JID of the group.
        chat_jid: String,
        /// Why saving failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::LeaveGroup`] never reached the
    /// server: the account is still a member. The app restores
    /// the chat row it archived optimistically and shows `message` as the notice.
    LeaveGroupFailed {
        /// Chat JID of the group.
        chat_jid: String,
        /// Why leaving failed, in user words.
        message: String,
    },
    /// A [`BackendCommand::SetDisappearingTimer`] never
    /// reached the server. The app restores the chat's
    /// previous timer (mirror and archive, without a new
    /// in-stream announcement) and shows `message` as the notice.
    DisappearingTimerFailed {
        /// Chat JID.
        chat_jid: String,
        /// Why the timer change failed, in user words.
        message: String,
    },
    /// A message was pinned or unpinned in a chat (a
    /// pin-in-chat protocol notice from any device): apply
    /// the state to the named message. The notice itself also
    /// translates as a message and renders as the system line that names the act.
    MessagePinChanged {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message whose pin state changed.
        message_id: String,
        /// The new pin state.
        pinned: bool,
    },
    /// Current privacy settings as fetched from the account
    /// (category → value spellings; see [`BackendCommand::SetPrivacy`]).
    /// The map also carries the confirmed privacy exception
    /// lists in `{category}_exceptions` keys (comma-joined JIDs),
    /// so a rejected edit's read-back restores the server's list.
    PrivacyState(std::collections::BTreeMap<String, String>),
    /// The signed-in account's own profile, read back from the
    /// server (see [`OwnProfile`]). Emitted at connect, in answer to
    /// [`BackendCommand::FetchOwnProfile`], and as the reconciling
    /// re-read after every [`BackendCommand::UpdateOwnProfile`].
    OwnProfile(OwnProfile),
    /// An [`BackendCommand::UpdateOwnProfile`] change was refused
    /// or failed on the server; the message is in user words. A
    /// reconciling [`BackendEvent::OwnProfile`] re-read follows,
    /// carrying the state the server kept.
    OwnProfileSaveFailed {
        /// Why the change failed, in user words.
        message: String,
    },
    /// The account's blocklist as fetched at connect: the JIDs
    /// blocked on the server, in the server's own spelling. The
    /// app adopts the list as its blocked set, replacing any
    /// locally persisted copy: the server is the source of truth
    /// for blocks, and a client that only remembers its own
    /// toggles shows the wrong state after a restart.
    Blocklist(Vec<String>),
    /// An incoming call is ringing. Accept or reject it with
    /// the matching commands; only one call exists at a time.
    IncomingCall {
        /// Call identifier (protocol call id).
        call_id: String,
        /// Chat JID of the caller (the 1:1 chat with them). For
        /// a group invitation this is the group's chat JID: the
        /// call belongs to the group, whoever sent the invite.
        chat_jid: String,
        /// Whether the offer asks for video.
        video: bool,
        /// The group this invitation belongs to, when it is a
        /// group call invitation; None for a 1:1 call.
        group_jid: Option<String>,
    },
    /// An in-call audio toggle (mute, speaker) was applied by
    /// the call engine: the confirmed state, answering [`BackendCommand::SetCallMuted`] or
    /// [`BackendCommand::SetCallSpeaker`]. The app flips its
    /// toggles optimistically and confirms them from this event; a failure answers with
    /// [`BackendEvent::CallAudioFailed`] and the app reverts the flip.
    CallAudioState {
        /// The confirmed microphone mute state, when this
        /// event answers the mute toggle.
        muted: Option<bool>,
        /// The confirmed speaker state, when this event
        /// answers the speaker toggle.
        speaker: Option<bool>,
    },
    /// An in-call audio toggle failed: the answering event for [`BackendCommand::SetCallMuted`] and
    /// [`BackendCommand::SetCallSpeaker`] when the call
    /// engine refuses or no call is in progress. It is typed,
    /// not the generic error, for the same reason
    /// [`BackendEvent::ReactionFailed`] is: the app must roll
    /// exactly one optimistic change back (the toggle's
    /// backup pair), and an unrelated generic error must never trip that revert.
    CallAudioFailed {
        /// The toggle whose command failed.
        control: CallAudioControl,
        /// Why the toggle failed, in user words.
        message: String,
    },
    /// The current call changed phase. While `Active`, the
    /// backend re-emits this roughly once a second with the running duration in `seconds`.
    CallChanged {
        /// Call identifier.
        call_id: String,
        /// Chat JID the call belongs to.
        chat_jid: String,
        /// New phase.
        phase: CallPhase,
        /// Talk duration in seconds (0 until Active).
        seconds: u32,
        /// For `Ended`: how it ended, in user words. None while
        /// the call is live.
        reason: Option<String>,
    },
    /// A call rang this account and ended unanswered, and it was
    /// never announced with [`BackendEvent::IncomingCall`]: its
    /// offer could not be shown (another call was already in
    /// progress), or it was replayed from the offline queue on
    /// reconnect for a call that rang while this device was
    /// away. Emitted once per such call, for the call history;
    /// the signal carries no media kind, so the history records
    /// these as voice calls. A missed call whose offer WAS shown
    /// does not produce this event: it ends through
    /// [`BackendEvent::CallChanged`] like any other call.
    CallMissed {
        /// Call identifier (protocol call id).
        call_id: String,
        /// Chat JID of the caller (the 1:1 chat with them).
        chat_jid: String,
        /// When the call rang, unix seconds (the protocol
        /// event's own timestamp; in the past for offline replays).
        at: i64,
    },
    /// A call that rang this account ended on another of the
    /// account's devices: the phone answered it, or the phone
    /// declined it. Emitted once per such call, whether or not
    /// this device ever showed the call ringing: when it did,
    /// the event ends the ringing prompt; when it did not
    /// (another call held the line, or the call rang and ended
    /// while this device was away), the event is the only word
    /// the history gets about the call. Either way the call
    /// was answered somewhere, so its history entry is an
    /// incoming call that is NOT missed, with no duration on
    /// this device: the talk happened on the other one.
    CallEndedElsewhere {
        /// Call identifier (protocol call id).
        call_id: String,
        /// Chat JID of the caller (the 1:1 chat with them).
        chat_jid: String,
        /// True when another device answered the call; false
        /// when another device declined it.
        answered: bool,
        /// When the call ended elsewhere, unix seconds (the
        /// protocol event's own timestamp).
        at: i64,
    },
    /// The current group or link call's roster, re-sent whole
    /// on every change (someone joins, leaves, raises a hand,
    /// starts or stops sharing). The app replaces its copy.
    CallParticipants {
        /// The roster, in the call engine's own order.
        participants: Vec<CallParticipant>,
    },
    /// A participant's in-call reaction changed. Reactions ride
    /// the same channel as the roster but arrive on their own
    /// events: they are transient display state, not roster facts.
    CallReaction {
        /// JID of the participant reacting.
        jid: String,
        /// Their current reaction, or None when it cleared.
        emoji: Option<String>,
    },
    /// The current call's waiting room, re-sent whole on every
    /// change. Only a call with a waiting room (a hosted call link) produces these.
    CallWaitingRoom {
        /// This device hosts the call and may admit or deny.
        is_admin: bool,
        /// Joining currently requires the host's approval.
        approval_required: bool,
        /// The people waiting, in arrival order.
        users: Vec<CallWaitingUser>,
    },
    /// The current call's video state, confirmed by the call
    /// engine: answers [`BackendCommand::SetCallVideo`] and reports the peer's side as it changes.
    CallVideoState {
        /// My camera is sending.
        local_on: bool,
        /// The other side's video is on (a peer's camera, or
        /// any group participant's).
        remote_on: bool,
        /// Why local video cannot run, when it cannot (no
        /// camera on this machine, the camera would not open),
        /// in user words. None when local video works.
        local_note: Option<String>,
    },
    /// One remote video frame (an encoded H.264 access unit)
    /// for the call's video stage. Frames are the one event
    /// kind the backend may drop under pressure (see
    /// [`EventSink::try_emit`]): a stale frame is worthless
    /// once the next one exists, and the decoder resyncs at the next keyframe.
    CallVideoAu {
        /// JID of the participant sending these frames, in a
        /// group or link call; None on a 1:1 call, where the sender is the peer by definition.
        sender: Option<String>,
        /// The access unit, Annex-B start codes included.
        data: Vec<u8>,
        /// The unit carries a keyframe (a decoder can start
        /// or resync from it).
        keyframe: bool,
        /// Frame rotation bits (0..3) from the stream's own
        /// metadata.
        orientation: u8,
    },
    /// The local camera's latest preview frame, already
    /// decoded and downscaled by the capture side: RGBA
    /// pixels for the call card's local tile. Dropped under
    /// pressure like [`BackendEvent::CallVideoAu`]; only the newest preview matters.
    CallVideoFrame {
        /// RGBA pixels, row-major, `width` by `height`.
        rgba: Vec<u8>,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
    },
    /// A call link was created: the answer to
    /// [`BackendCommand::CreateCallLink`].
    CallLinkCreated {
        /// The link's URL, ready to share.
        url: String,
        /// True for a video link.
        video: bool,
    },
    /// A call link's facts, read before joining: the answer to
    /// [`BackendCommand::PreviewCallLink`].
    CallLinkPreview {
        /// The link's canonical URL.
        url: String,
        /// JID of the account that created the link.
        creator_jid: String,
        /// True for a video link.
        video: bool,
        /// Joining waits for the host to admit this device.
        waiting_room: bool,
    },
    /// Creating or reading a call link failed: the answer to [`BackendCommand::CreateCallLink`] and
    /// [`BackendCommand::PreviewCallLink`]. Typed, like
    /// [`BackendEvent::CallAudioFailed`], so the link dialog
    /// can show the failure where the user is looking instead of relying on the generic error path.
    CallLinkFailed {
        /// Why it failed, in user words.
        message: String,
    },
    /// An in-call control other than the audio toggles failed:
    /// the answer to [`BackendCommand::SetCallVideo`], [`BackendCommand::SendCallReaction`],
    /// [`BackendCommand::SetCallHandRaised`], [`BackendCommand::InviteCallParticipant`],
    /// [`BackendCommand::AdmitWaitingUser`], [`BackendCommand::DenyWaitingUser`] or
    /// [`BackendCommand::SetCallApproval`] when the call
    /// engine refuses or no call is in progress. Typed for the
    /// same reason [`BackendEvent::CallAudioFailed`] is: the
    /// app flips the video and hand toggles optimistically and
    /// must revert exactly those flips, and an unrelated generic error must never trip that revert.
    CallControlFailed {
        /// The control whose command failed.
        control: CallControl,
        /// Why the control failed, in user words.
        message: String,
    },
    /// A media download finished; the file is on disk.
    MediaSaved {
        /// Chat JID the media belongs to.
        chat_jid: String,
        /// Protocol ID of the media message.
        message_id: String,
        /// Absolute path of the saved file.
        path: String,
    },
    /// A media download failed, reported per message (not
    /// as a global `Error`): a ZIP export waiting on a
    /// document settles only from this event, which names the message it belongs to.
    MediaDownloadFailed {
        /// Chat JID the media belongs to.
        chat_jid: String,
        /// Protocol ID of the media message.
        message_id: String,
        /// Why the download failed, in user words.
        message: String,
    },
    /// A photo fetch for display finished; the decrypted bytes
    /// are carried in memory and were never written to disk.
    PhotoBytes {
        /// Chat JID the photo belongs to.
        chat_jid: String,
        /// Protocol ID of the photo message.
        message_id: String,
        /// The photo's decrypted bytes (an encoded image).
        bytes: Vec<u8>,
    },
    /// A photo fetch for display failed. Reported per message
    /// (not as a global `Error`) so a chat full of unavailable
    /// photos cannot flood the notice line; the message is in user words.
    PhotoFetchFailed {
        /// Chat JID the photo belongs to.
        chat_jid: String,
        /// Protocol ID of the photo message.
        message_id: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A voice fetch for playback finished; the decrypted bytes
    /// are carried in memory and were never written to disk.
    VoiceBytes {
        /// Chat JID the voice message belongs to.
        chat_jid: String,
        /// Protocol ID of the voice message.
        message_id: String,
        /// The voice note's decrypted bytes (an encoded audio file).
        bytes: Vec<u8>,
    },
    /// A voice fetch for playback failed. Reported per message
    /// (not as a global `Error`); the message is in user words.
    VoiceFetchFailed {
        /// Chat JID the voice message belongs to.
        chat_jid: String,
        /// Protocol ID of the voice message.
        message_id: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A view-once video fetch for playback finished; the
    /// decrypted bytes are carried in memory and were never written to disk.
    VideoBytes {
        /// Chat JID the video belongs to.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// The video's decrypted bytes (an encoded MP4 file).
        bytes: Vec<u8>,
    },
    /// A regular video fetch for playback finished; the
    /// decrypted bytes were streamed to a file in the app's
    /// video cache, never buffered whole in memory.
    VideoReady {
        /// Chat JID the video belongs to.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// Absolute path of the cached video file.
        path: String,
    },
    /// A video poster fetch for display finished; the decrypted
    /// bytes are carried in memory and were never written to disk.
    VideoPosterBytes {
        /// Chat JID the video belongs to.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// The poster's decrypted bytes (an encoded image).
        bytes: Vec<u8>,
    },
    /// A video poster fetch for display failed. Reported per
    /// message (not as a global `Error`); the message is in user words.
    VideoPosterFetchFailed {
        /// Chat JID the video belongs to.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A video fetch for playback failed. Reported per message
    /// (not as a global `Error`); the message is in user words.
    VideoFetchFailed {
        /// Chat JID the video belongs to.
        chat_jid: String,
        /// Protocol ID of the video message.
        message_id: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A chat partner started or stopped typing (or recording).
    TypingReceived {
        /// Chat JID.
        chat_jid: String,
        /// True while typing/recording, false when idle.
        typing: bool,
    },
    /// A watched contact's presence changed (or was first
    /// reported after subscribing). Only ever sent for a chat the app subscribed to with
    /// [`BackendCommand::SetPresenceSubscription`].
    PresenceReceived {
        /// Chat JID (the contact).
        chat_jid: String,
        /// True when the contact is online now.
        online: bool,
        /// When the contact was last seen, unix seconds, when
        /// the report carries it. `None` when the contact is
        /// online, and also when their privacy settings hide their last seen from this account.
        last_seen: Option<i64>,
    },
    /// A group's member list, answering `FetchGroupMembers`.
    GroupMembers {
        /// Group JID.
        chat_jid: String,
        /// (jid, display name, is admin, member label) rows.
        /// The display name is the name the server rendered
        /// for the participant, or empty when it rendered
        /// none; the host then resolves a label from its own
        /// data or masks the identifier. It is never the raw
        /// phone number or LID. The member label is the participant's own label in this group, or
        /// `None` when they have not set one.
        members: Vec<GroupMemberRow>,
        /// Whether this account is itself an admin of the
        /// group, computed by the backend from the account's
        /// own addresses against the member list (the app never
        /// guesses its own role from names or row order). Gates
        /// the admin-only message actions in the UI.
        own_admin: bool,
        /// The account's own member label in this group, read off its own participant row: the app
        /// cannot pick its own row out of the list, so the
        /// backend names the value. `None` when unset.
        own_label: Option<String>,
    },
    /// The outcome of an add-with-history or a history-share
    /// retry. The add outcome and the share outcome
    /// are separate fields because a share can fail after the
    /// members were added, and the app must say exactly that.
    GroupHistoryReported {
        /// Group JID.
        chat_jid: String,
        /// JIDs that were added (empty for a retry).
        added: Vec<String>,
        /// (jid, reason) pairs the server refused to add.
        refused: Vec<(String, String)>,
        /// The history share's own outcome.
        report: HistoryShareReport,
    },
    /// The server refused part of a participant change ([`BackendCommand::GroupParticipants`] or
    /// [`BackendCommand::RemoveCommunityParticipants`]): each
    /// named participant was NOT changed, with the refusal in
    /// words. The server answers participant changes per
    /// participant, so a change can land for some and be
    /// refused for others; the ones that landed are not listed
    /// here (the refreshed member list shows them). Emitted
    /// only when at least one participant was refused.
    ParticipantsRefused {
        /// Group or community JID the change targeted.
        chat_jid: String,
        /// Which operation was refused.
        op: ParticipantOp,
        /// (participant JID, refusal words) pairs.
        refused: Vec<(String, String)>,
    },
    /// This account's own member label in a group was set (or
    /// cleared, when empty), answering `SetOwnMemberLabel`.
    MemberLabelSet {
        /// Group JID.
        chat_jid: String,
        /// The label now in effect (empty when cleared).
        label: String,
    },
    /// A [`BackendCommand::SetOwnMemberLabel`] failed; the
    /// previous label still stands.
    MemberLabelFailed {
        /// Group JID.
        chat_jid: String,
        /// What failed, in words.
        message: String,
    },
    /// A group member's label changed, reported from the
    /// member-label protocol message in the group. `label` is `None` when the member cleared it.
    MemberLabelChanged {
        /// Group JID.
        chat_jid: String,
        /// The member whose label changed.
        member_jid: String,
        /// The new label, or `None` when cleared.
        label: Option<String>,
    },
    /// A message was reported to the group's admins,
    /// answering `ReportMessageToAdmins`. The protocol answer
    /// confirms the report went out; it says nothing about which ids the server accepted.
    MessageReportedToAdmins {
        /// Group JID.
        chat_jid: String,
        /// The reported message's protocol id.
        message_id: String,
    },
    /// A [`BackendCommand::ReportMessageToAdmins`] failed;
    /// no report went out.
    ReportToAdminsFailed {
        /// Group JID.
        chat_jid: String,
        /// The message that was not reported.
        message_id: String,
        /// What failed, in words.
        message: String,
    },
    /// The messages reported to a group's admins, answering
    /// `FetchReportedMessages`.
    ReportedMessages {
        /// Group JID.
        chat_jid: String,
        /// The outstanding reports.
        reports: Vec<ReportedMessageEntry>,
    },
    /// A [`BackendCommand::FetchReportedMessages`] failed.
    ReportedMessagesFailed {
        /// Group JID.
        chat_jid: String,
        /// What failed, in words.
        message: String,
    },
    /// A group's invite link, answering `FetchGroupInviteLink`.
    GroupInviteLink {
        /// Group JID.
        chat_jid: String,
        /// The full invite link.
        link: String,
    },
    /// Whether a group requires admin approval for new members,
    /// answering `FetchGroupMembers` and `SetMembershipApproval`.
    GroupApprovalState {
        /// Group JID.
        chat_jid: String,
        /// True when joining needs an admin's approval.
        enabled: bool,
    },
    /// A group's announcement and locked modes, answering
    /// `FetchGroupMembers`, `SetGroupAnnounce` and `SetGroupLocked`.
    GroupModesState {
        /// Group JID.
        chat_jid: String,
        /// True when only admins can send messages.
        announce: bool,
        /// True when only admins can edit the group info.
        locked: bool,
    },
    /// A group's permission settings beyond announce and
    /// locked, answering `FetchGroupMembers` and the `SetGroup*` permission commands.
    GroupPermissionsState {
        /// Group JID.
        chat_jid: String,
        /// True when only admins can add members.
        member_add_admins_only: bool,
        /// True when only admins can share the invite link.
        member_link_admins_only: bool,
        /// True when frequently-forwarded messages are
        /// restricted in the group.
        no_frequently_forwarded: bool,
        /// True when members can send messages to the
        /// group's admins for review.
        allow_admin_reports: bool,
        /// True when sharing outside the group is limited.
        limit_sharing: bool,
    },
    /// What an invite link points at, answering `FetchGroupInviteInfo`: the preview shown before
    /// joining.
    GroupInviteInfo {
        /// The link or code the info was fetched for, as sent.
        link: String,
        /// The group's JID.
        group_jid: String,
        /// The group's name.
        title: String,
        /// The group's member count as the server reported it.
        member_count: u32,
    },
    /// A [`BackendCommand::FetchGroupInviteInfo`] failed.
    GroupInviteInfoFailed {
        /// The link or code the info was fetched for, as sent.
        link: String,
        /// What failed, in words.
        message: String,
    },
    /// A group's pending membership requests, answering
    /// `FetchJoinRequests` and `ReviewJoinRequest`.
    JoinRequests {
        /// Group JID.
        chat_jid: String,
        /// (jid, display name) rows. The protocol carries no
        /// name for a requester, so the real backend leaves the
        /// display name empty and the host resolves a label from
        /// its own data or masks the identifier; it is never the raw phone number or LID.
        requests: Vec<(String, String)>,
    },
    /// A sticker's bytes, answering `FetchSticker`.
    StickerBytes {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the sticker message.
        message_id: String,
        /// The sticker bytes (WebP as sent).
        bytes: Vec<u8>,
    },
    /// A sticker fetch failed; the tile keeps its placeholder.
    StickerFetchFailed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the sticker message.
        message_id: String,
    },
    /// A sticker's bytes, answering `FetchStickerByRef`.
    StickerRefBytes {
        /// The sticker's filehash, as the command carried it.
        filehash: String,
        /// The sticker bytes (WebP as sent).
        bytes: Vec<u8>,
    },
    /// A by-reference sticker fetch failed; the picker tile
    /// keeps its placeholder.
    StickerRefFetchFailed {
        /// The sticker's filehash, as the command carried it.
        filehash: String,
    },
    /// The answer to [`BackendCommand::FetchVerifiedName`]:
    /// the identity's certified business name, or `None` when
    /// the identity holds no certified name. A certified name
    /// is not the verification badge; the badge hangs on the tier a message envelope asserts.
    VerifiedNameResult {
        /// JID that was looked up.
        jid: String,
        /// The certified name, when the identity holds one.
        name: Option<String>,
    },
    /// A profile picture's bytes, answering `FetchAvatar`.
    AvatarBytes {
        /// JID the picture belongs to (the JID the app asked
        /// for, which is the identity the picture labels).
        jid: String,
        /// The picture's server-side ID, for change detection.
        picture_id: Option<String>,
        /// The picture bytes (JPEG as served).
        bytes: Vec<u8>,
    },
    /// The identity has no profile picture, or its privacy
    /// settings refuse the lookup; the avatar falls back to the
    /// initial disc. A transport failure does NOT produce this
    /// event: it stays retryable instead of being cached as a negative.
    AvatarMissing {
        /// JID that was looked up.
        jid: String,
    },
    /// A profile picture lookup could not be answered at all
    /// (a transport failure, or an identity form the lookup
    /// cannot address yet, such as a LID whose phone mapping is
    /// still unknown). Nothing is cached either way: the app
    /// clears the in-flight mark so a later display retries,
    /// under a short cooldown instead of a per-paint storm.
    AvatarUnavailable {
        /// JID that was looked up.
        jid: String,
    },
    /// A group join asked through an invite link is waiting
    /// for an admin's approval: a successful outcome, not an
    /// error. No chat row exists yet; the group appears when
    /// the approval lands and the roster syncs it in.
    JoinRequestPending,
    /// A profile picture changed on the wire (or its owner's
    /// contact entry was updated, which is the signal WA Web
    /// refreshes pictures on). Any cached picture for this JID
    /// is stale: drop it and refetch on next display.
    AvatarChanged {
        /// JID whose picture changed.
        jid: String,
    },
    /// An older-history page requested with [`BackendCommand::FetchOlderMessages`] has landed: its
    /// messages were already delivered as ordinary message
    /// upserts for the chat (and persisted by the app's normal
    /// path) before this event, so the app can clear the
    /// chat's loading state against content that is already on screen.
    HistoryPageFetched {
        /// Chat JID the page belongs to.
        chat_jid: String,
        /// How many messages the page carried for the chat.
        added: u32,
        /// True when the phone's history for this chat is
        /// exhausted (its transfer marker says no more messages
        /// remain, or the page carried nothing): the app
        /// latches the chat's history state and never asks again for this chat's older pages.
        end_of_history: bool,
    },
    /// A history transfer for this chat reported that older
    /// messages remain on the phone beyond what the transfer
    /// carried (the conversation's end-of-history marker says
    /// the primary still holds more): the app shows the
    /// native "use your phone to see older messages" pill at
    /// the top of the conversation until a fetched page
    /// reports the history exhausted. Emitted alongside the
    /// history sync that carried the marker; the app latches
    /// it, so repeats are harmless.
    HistoryBoundary {
        /// Chat JID the transfer belongs to.
        chat_jid: String,
        /// Older messages remain on the phone.
        more_on_phone: bool,
    },
    /// An older-history request ended without an answer: the
    /// send itself failed, or the phone never answered within
    /// the backend's watchdog window. The chat returns to idle
    /// (a later scroll to the top may retry); this is never reported as end-of-history.
    HistoryFetchFailed {
        /// Chat JID the request was for.
        chat_jid: String,
        /// Why the request failed, in user words.
        message: String,
    },
    /// A group's profile picture was set or removed by this
    /// client (answering [`BackendCommand::SetGroupPicture`]).
    /// The app drops the group's cached picture and refetches
    /// through the normal avatar funnel, so every surface repaints from the server's new state.
    GroupPictureChanged {
        /// Group JID.
        chat_jid: String,
    },
    /// A group picture change never reached the server or was refused by it (answering
    /// [`BackendCommand::SetGroupPicture`]). The picture the
    /// app shows stays the server's; `message` says why, in user words.
    GroupPictureFailed {
        /// Group JID.
        chat_jid: String,
        /// Why the change failed, in user words.
        message: String,
    },
    /// A number lookup found its person (answering
    /// [`BackendCommand::LookupContact`]): the chat is ready
    /// to open. The app upserts it through the normal path (which persists it) and selects it.
    ContactResolved {
        /// The resolved person's chat.
        chat: LiveChat,
        /// The person's other address form (their LID when the
        /// chat is addressed by phone number, or the reverse),
        /// when the lookup disclosed it. A person has two JID
        /// forms and the roster may already hold a chat under
        /// the other one; the app checks it before creating a second chat for the same person.
        alt_jid: Option<String>,
    },
    /// A number lookup completed and the number is not on
    /// WhatsApp (answering [`BackendCommand::LookupContact`]). An answer, not a failure.
    ContactNotFound {
        /// The number that was looked up, as typed.
        phone: String,
    },
    /// A number lookup itself failed (answering
    /// [`BackendCommand::LookupContact`]): the number could
    /// not be one, the server refused the query, or the
    /// connection failed. Never reported as "not on WhatsApp".
    ContactLookupFailed {
        /// The number that was looked up, as typed.
        phone: String,
        /// Why the lookup failed, in user words.
        message: String,
    },
    /// A username lookup completed and no account answers
    /// to the handle (answering
    /// [`BackendCommand::LookupUsername`]). An answer, not
    /// a failure.
    UsernameNotFound {
        /// The username that was looked up, as typed.
        username: String,
    },
    /// A username exists but the server withheld the
    /// identity behind it (answering
    /// [`BackendCommand::LookupUsername`]): the lookup has
    /// to be repeated with the account's username key.
    UsernameKeyRequired {
        /// The username that was looked up, as typed.
        username: String,
        /// The username as the server spelled it back,
        /// when it did.
        server_username: Option<String>,
    },
    /// A username lookup itself failed (answering
    /// [`BackendCommand::LookupUsername`]): the handle
    /// could not be one, the server refused the query, or
    /// the connection failed. Never reported as not found.
    UsernameLookupFailed {
        /// The username that was looked up, as typed.
        username: String,
        /// Why the lookup failed, in user words.
        message: String,
    },
    /// A contact save landed (answering [`BackendCommand::SaveContact`]): the contact stands
    /// under the saved name from here on; the identity book's
    /// next saved-contacts report carries it like any other saved contact.
    ContactSaved {
        /// The number that was saved, as typed.
        phone: String,
        /// The save counter of the dispatch it answers.
        request_id: u64,
    },
    /// A contact save failed (answering [`BackendCommand::SaveContact`]): the number could
    /// not be one, the server refused the mutation, or the connection failed. Nothing was saved.
    ContactSaveFailed {
        /// The number that was to be saved, as typed.
        phone: String,
        /// Why the save failed, in user words.
        message: String,
        /// The save counter of the dispatch it answers.
        request_id: u64,
    },
    /// A saved contact was removed (answering [`BackendCommand::RemoveContact`]): the entry no longer stands in the saved set; the identity book's next saved-contacts report no longer carries it.
    ContactRemoved {
        /// The number that was removed, as typed.
        phone: String,
        /// The removal counter of the dispatch it answers.
        request_id: u64,
    },
    /// Removing a saved contact failed (answering [`BackendCommand::RemoveContact`]): the number is not a saved contact, could not be one, the server refused the mutation, or the connection failed.
    /// Nothing was removed.
    ContactRemoveFailed {
        /// The number that was to be removed, as typed.
        phone: String,
        /// Why the removal failed, in user words.
        message: String,
        /// The removal counter of the dispatch it answers.
        request_id: u64,
    },
    /// A media fetch recovered through the media-retry flow: the
    /// sender's device re-uploaded the media and the message's
    /// CDN path changed. The app persists the fresh path with
    /// the archived reference so later sessions download directly.
    MediaRefreshed {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the media message.
        message_id: String,
        /// The fresh CDN direct path.
        direct_path: String,
    },
    /// The phone's favorite-chat set, synced from app state. The
    /// list is complete: it replaces the app's favorite set.
    FavoritesSync {
        /// Chat JIDs marked favorite on the account.
        chat_jids: Vec<String>,
    },
    /// A sticker was favorited or unfavorited on a linked
    /// device (app-state sync). `filehash` is the sticker's
    /// identity (the base64 SHA-256 of its decrypted file, the index key the sync itself uses).
    StickerFavoriteChanged {
        /// The sticker's filehash identity.
        filehash: String,
        /// True when the sticker entered the favorites, false
        /// when it left them.
        favorite: bool,
    },
    /// A sticker was removed from the recent-stickers list on
    /// a linked device (app-state sync).
    RecentStickerRemoved {
        /// The sticker's filehash identity.
        filehash: String,
    },
    /// A business profile arrived, answering [`BackendCommand::FetchBusinessProfile`]. `None`
    /// means the account has no business profile: an answer, not an error.
    BusinessProfileFetched {
        /// Chat JID of the business.
        chat_jid: String,
        /// The profile, when the account has one.
        profile: Option<LiveBusinessProfile>,
    },
    /// A contact's About arrived, answering [`BackendCommand::FetchContactAbout`]. Empty when the
    /// contact has no About or their privacy refuses the lookup (see the command's docs).
    ContactAbout {
        /// Chat JID of the contact.
        chat_jid: String,
        /// The contact's About text.
        about: String,
    },
    /// Many contacts' About texts arrived, answering
    /// [`BackendCommand::FetchContactsAbout`]. Only contacts
    /// holding a non-empty About are carried, as
    /// (chat JID, About) pairs spelled with the address the
    /// answer names; a requested contact missing from the
    /// list has no About the caller may show.
    ContactsAbout {
        /// The (chat JID, About) pairs that hold an About.
        abouts: Vec<(String, String)>,
    },
    /// A bulk About fetch failed (answering
    /// [`BackendCommand::FetchContactsAbout`]): the query
    /// could not be sent or the server refused it. Nothing
    /// is known about any of the requested contacts.
    ContactsAboutFailed {
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A contact's public identity arrived, answering
    /// [`BackendCommand::FetchContactInfo`]. `None` means
    /// the server holds no entry for the address: an
    /// answer, not an error.
    ContactInfo {
        /// Chat JID of the contact.
        chat_jid: String,
        /// The contact's public identity, when the
        /// server holds one.
        info: Option<crate::ContactUserInfo>,
    },
    /// A contact identity fetch failed (answering
    /// [`BackendCommand::FetchContactInfo`]): the address
    /// could not be one, the server refused the query, or
    /// the connection failed. Nothing is known about the
    /// contact, so the caller may ask again.
    ContactInfoFailed {
        /// Chat JID of the contact.
        chat_jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A business profile fetch failed.
    BusinessProfileFetchFailed {
        /// Chat JID of the business.
        chat_jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// One page of a business catalog arrived, answering
    /// [`BackendCommand::FetchCatalog`].
    CatalogFetched {
        /// Chat JID of the business.
        chat_jid: String,
        /// The page's products, in catalog order.
        products: Vec<LiveProduct>,
        /// Cursor for the next page; `None` on the last
        /// page.
        after_cursor: Option<String>,
    },
    /// A catalog fetch failed.
    CatalogFetchFailed {
        /// Chat JID of the business.
        chat_jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A business's catalog collections arrived,
    /// answering [`BackendCommand::FetchCollections`].
    CollectionsFetched {
        /// Chat JID of the business.
        chat_jid: String,
        /// The collections, in the server's order.
        collections: Vec<LiveCollection>,
    },
    /// A collections fetch failed.
    CollectionsFetchFailed {
        /// Chat JID of the business.
        chat_jid: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// The bytes of one catalog product image arrived,
    /// answering [`BackendCommand::FetchProductImage`].
    ProductImageBytes {
        /// The URL the bytes belong to.
        url: String,
        /// The image bytes.
        bytes: Vec<u8>,
    },
    /// A product image fetch failed. Carries no message:
    /// the surface falls back to its neutral tile and the failure needs no words.
    ProductImageFetchFailed {
        /// The URL that failed.
        url: String,
    },
    /// An order's details arrived, answering
    /// [`BackendCommand::FetchOrderDetails`].
    OrderDetailsFetched {
        /// Chat JID of the business.
        chat_jid: String,
        /// Order id the details belong to.
        order_id: String,
        /// The order's line items and totals.
        order: LiveOrder,
    },
    /// An order details fetch failed.
    OrderDetailsFetchFailed {
        /// Chat JID of the business.
        chat_jid: String,
        /// Order id that was asked for.
        order_id: String,
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// The account's own business profile arrived,
    /// answering [`BackendCommand::FetchOwnBusinessProfile`].
    /// `None` means the account has no business profile.
    OwnBusinessProfileFetched {
        /// The profile, when the account has one.
        profile: Option<LiveBusinessProfile>,
    },
    /// The own business profile fetch failed.
    OwnBusinessProfileFetchFailed {
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// The own business profile delta was applied,
    /// answering [`BackendCommand::UpdateOwnBusinessProfile`].
    OwnBusinessProfileSaved,
    /// The own business profile delta failed; nothing was
    /// applied.
    OwnBusinessProfileSaveFailed {
        /// Why the save failed, in user words.
        message: String,
    },
    /// The business category directory arrived,
    /// answering [`BackendCommand::FetchBusinessCategories`].
    BusinessCategoriesFetched {
        /// The directory, flattened from the wire's tree
        /// into pickable id and name pairs.
        categories: Vec<LiveBusinessCategory>,
    },
    /// The business category directory fetch failed.
    BusinessCategoriesFetchFailed {
        /// Why the fetch failed, in user words.
        message: String,
    },
    /// A label was created, renamed, recolored, or
    /// deleted, reported by app-state sync (a change made
    /// on another linked device, the pairing-time full
    /// sync replaying the account's set, or the echo of
    /// this client's own save). `deleted` removes the
    /// definition; associations it had are pruned by the
    /// app the same way the official clients prune them.
    LabelEdited {
        /// Label id.
        label_id: String,
        /// New name (absent on a deletion).
        name: Option<String>,
        /// New color index (absent on a deletion).
        color: Option<i32>,
        /// Predefined label id, when this label is one of the protocol's predefined labels.
        predefined_id: Option<i32>,
        /// Whether this report deletes the label.
        deleted: bool,
    },
    /// A label was added to or removed from a chat,
    /// reported by app-state sync.
    ChatLabelChanged {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// Whether the chat now carries the label.
        labeled: bool,
    },
    /// A label was added to or removed from one message,
    /// reported by app-state sync.
    MessageLabelChanged {
        /// Label id.
        label_id: String,
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Whether the message now carries the label.
        labeled: bool,
    },
    /// A label was deleted, answering [`BackendCommand::DeleteLabel`]. The app applies
    /// the deletion (and prunes the label's associations)
    /// only on this answer.
    LabelDeleted {
        /// Label id.
        label_id: String,
    },
    /// A label deletion failed; nothing changed.
    LabelDeleteFailed {
        /// Label id.
        label_id: String,
        /// Why the deletion failed, in user words.
        message: String,
    },
    /// A label mutation the app applied at once failed;
    /// the app rolls back exactly the apply the carried
    /// action names.
    LabelActionFailed {
        /// The attempted action.
        action: LabelAction,
        /// Why it failed, in user words.
        message: String,
    },
    /// A synced business quick reply was created, edited,
    /// or deleted, reported by app-state sync (another
    /// device's change, the pairing-time full sync, or
    /// the echo of this client's own save). On a deletion
    /// only the id is meaningful.
    QuickReplyEdited {
        /// Quick reply id.
        id: String,
        /// The reply's shortcut (empty on a deletion).
        shortcut: String,
        /// The reply's message text (empty on a deletion).
        message: String,
        /// The reply's keywords.
        keywords: Vec<String>,
        /// The reply's usage count.
        count: i32,
        /// Whether this report deletes the reply.
        deleted: bool,
    },
    /// A quick reply save the app applied at once failed;
    /// the app restores the reply's previous state.
    QuickReplyFailed {
        /// Quick reply id.
        id: String,
        /// Why it failed, in user words.
        message: String,
    },
    /// A quick reply was deleted, answering
    /// [`BackendCommand::DeleteQuickReply`]. The app
    /// applies the deletion only on this answer.
    QuickReplyDeleted {
        /// Quick reply id.
        id: String,
    },
    /// A quick reply deletion failed; nothing changed.
    QuickReplyDeleteFailed {
        /// Quick reply id.
        id: String,
        /// Why the deletion failed, in user words.
        message: String,
    },
    /// One call from the phone's own call history, delivered by
    /// the pairing-time history or a later app-state sync. The
    /// record's direction was derived from the event's creator
    /// comparison, never from the wire record's own incoming
    /// flag (the library documents that flag as unreliable). The
    /// store dedups by call ID, so replays are harmless.
    CallHistoryRecord {
        /// The completed call.
        record: CallRecord,
    },
    /// A group changed on the wire in a way that is not a rename
    /// (members added or removed, modes flipped): any cached
    /// member list for this group is stale.
    GroupChanged {
        /// Group JID.
        chat_jid: String,
    },
    /// A message arrived that this client could not decrypt, and
    /// the wire's failure mode says to show a placeholder (WA Web
    /// renders one in the same case). The app inserts the
    /// placeholder only if it has no copy of the message: a later
    /// successful decryption upserts the real message over it.
    MessageUnavailable {
        /// Chat JID.
        chat_jid: String,
        /// Protocol ID of the message.
        message_id: String,
        /// Author JID, when known.
        sender_jid: Option<String>,
        /// True when this device sent the message.
        from_me: bool,
        /// Unix timestamp (seconds).
        timestamp: i64,
    },
    /// The connection dropped (the backend will try to reconnect).
    ConnectionLost {
        /// Short human-readable reason.
        reason: String,
    },
    /// Catch-up sync (history sync after pairing, offline sync on
    /// reconnect) is running. `percent` is the library's reported
    /// progress when it provides one: a per-chunk stamp from the
    /// phone with no monotonicity and no guaranteed final value.
    /// A host may display it only as reported (max-clamped within
    /// one sync episode, never extrapolated, and never as 100:
    /// 100 is reserved for the `SyncCompleted` event). Phases
    /// that report no number carry `None` and stay indeterminate.
    SyncProgress {
        /// Progress 0 to 100, when the library reports it.
        percent: Option<u32>,
    },
    /// The catch-up sync finished: the roster and recent history
    /// the phone sent are fully applied.
    SyncCompleted,
    /// The offline drain was interrupted before finishing: the
    /// client is NOT caught up and the remainder stays queued
    /// server-side for redelivery. This must never be treated as
    /// completion and must never latch the synced state.
    SyncInterrupted,
    /// A group's community structure, learned from its group
    /// metadata: the parent community JID (when the group is a
    /// linked subgroup) and whether this group is itself a
    /// community parent.
    ChatCommunity {
        /// Group JID the structure describes.
        chat_jid: String,
        /// Parent community group JID, when linked.
        parent_jid: Option<String>,
        /// True when this group is a community parent.
        is_parent: bool,
    },
    /// A better display name was resolved for a chat (a contact update arrived, group metadata supplied the subject, or the LID-to-phone mapping identified a direct chat). With `authoritative: false`
    /// the event is a heal: the host applies it only where the current title is still a raw identifier or the chat's own formatted phone number, and a resolved name is never downgraded. With
    /// `authoritative: true` the server has stated the chat's current name (a saved contact renamed on a device, a group subject change): the host replaces the title outright, because the heal
    /// discipline would otherwise freeze the first resolved name forever.
    ChatRenamed {
        /// The chat whose title improved.
        chat_jid: String,
        /// The resolved display name.
        title: String,
        /// Whether this rename replaces a resolved title too.
        authoritative: bool,
    },
    /// A better display name was resolved for a message sender
    /// (a contact update, group metadata, or a history payload's
    /// identity data). The host rewrites stored sender labels that
    /// still show the raw identifier for this sender, in every
    /// chat; resolved labels are never downgraded.
    SenderNamed {
        /// The sender's JID, in whichever form the name source
        /// used.
        sender_jid: String,
        /// The resolved display name.
        name: String,
    },
    /// The account's saved contacts as the backend's identity
    /// book knows them: one entry per person, under the
    /// phone-number JID when known, else the LID, with the
    /// person's other known JID forms alongside. Emitted whole
    /// whenever the set changes, so the receiver replaces its
    /// copy rather than merging. This is the address book that
    /// contacts audiences and people pickers draw from.
    SavedContacts {
        /// One entry per saved contact.
        contacts: Vec<SavedContact>,
    },
    /// The backend worker panicked and was contained by the
    /// supervisor. `restarted` says whether the single automatic
    /// restart was attempted after this crash.
    Crashed {
        /// Short failure summary: the panic message, or the
        /// reason a run returned when it died before or outside a
        /// session. Scrubbed by the supervisor before emission
        /// with the crash reports' display scrubber (secret
        /// shapes and phone-like numbers masked, the user's home
        /// path replaced with `~`), because the app renders it
        /// verbatim in the connection status.
        summary: String,
        /// Whether the supervisor restarted the backend afterwards.
        restarted: bool,
    },
    /// A non-fatal error the user should see.
    Error {
        /// Short human-readable message.
        message: String,
    },
}
