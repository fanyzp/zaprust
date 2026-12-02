//! Structured send failures and confirmed account
//! restrictions: the backend's own vocabulary for what went
//! wrong, which the app turns into localized sentences.

/// Why a chat message send failed, in the backend's own
/// vocabulary: the app turns a kind (plus the stage below)
/// into a localized sentence, so no pre-formatted English
/// crosses this boundary and the wording can never drift
/// from the locale files. The raw library error stays in
/// the backend's log, recorded with its stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SendFailureKind {
    /// A step ran out of time (the library's per-IQ budget
    /// or the backend's own media budget expired).
    Timeout,
    /// The connection was down or dropped, or the account
    /// was not connected or logged in when the send ran.
    Offline,
    /// The server, the recipient's device list, or the
    /// send's own arguments refused the message; nothing
    /// was sent.
    Rejected,
    /// Anything the classifier cannot name honestly.
    Other,
}

/// The step of a chat message send that failed, when the
/// backend can know it. A send prepares the recipient's
/// addressing (the LID mapping), then the recipient device
/// lists (direct chats) or the group routing metadata
/// (groups), then writes the stanza; a failure inside the
/// library reports which of those it was only for the
/// preparatory IQs, so a failure the backend cannot place
/// honestly is [`SendFailureStage::Other`], never a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SendFailureStage {
    /// Resolving the recipient's LID mapping (the
    /// phone-number to LID usync).
    PrepLid,
    /// Resolving the recipient device lists (the
    /// device-list usync inside a direct-chat send).
    PrepDevices,
    /// Fetching the group's routing metadata (the
    /// group-info IQ inside a group send).
    PrepGroup,
    /// Writing the prepared stanza to the connection.
    Write,
    /// A step the backend cannot name (a media upload, an
    /// internal library failure, a refused argument).
    Other,
}

/// The structured failure of one chat message send, carried
/// by [`BackendEvent::MessageSendFailed`]. Deliberately
/// carries no message text: the app owns the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SendFailure {
    /// Why the send failed.
    pub kind: SendFailureKind,
    /// Which step failed, when known.
    pub stage: SendFailureStage,
}

/// Which of WhatsApp's reachout instruments is limiting the
/// account, in the backend's own vocabulary: the app turns a
/// kind (plus the expiry below) into a localized sentence, so
/// no pre-formatted English crosses this boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AccountRestrictionKind {
    /// The account reachout timelock is active: WhatsApp is
    /// temporarily limiting the account's outreach (the state
    /// the library reads through `Mex::fetch_reachout_timelock`).
    ReachoutTimelock,
    /// The account has used up its new-chat message cap for
    /// the current cycle (the state the library reads through
    /// `Mex::fetch_new_chat_message_capping_info`).
    NewChatCap,
}

/// A confirmed restriction on the account itself, carried by
/// [`BackendEvent::AccountRestricted`]. Only a state the
/// server itself reported is carried here; a failed check
/// reports nothing rather than guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AccountRestriction {
    /// Which instrument is limiting the account.
    pub kind: AccountRestrictionKind,
    /// Unix timestamp (seconds) when the restriction ends:
    /// the timelock's enforcement end, or the cap cycle's end.
    /// `None` when the server did not report one.
    pub ends_at: Option<i64>,
}
