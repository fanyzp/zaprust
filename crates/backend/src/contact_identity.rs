//! A contact's public identity, as the contacts facade's
//! user-info query reports it (see [`ContactUserInfo`]).

/// One contact's public identity as the contacts facade's
/// user-info query reports it in a single round trip: the
/// About (text status), the profile picture's server id, the
/// business flag and certified name, and the Meta username.
/// Every field the server may withhold (privacy, a personal
/// account, an unset value) is an `Option`: absence is the
/// answer, never an empty-string stand-in. `jid` is the
/// address the server answered for, which may differ in form
/// from the address asked about; `pn_jid` and `lid` carry the
/// person's other address forms when the answer disclosed
/// them, so consumers can match a roster chat held under
/// either form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactUserInfo {
    /// The JID the server answered for.
    pub jid: String,
    /// The person's phone-number JID, when disclosed.
    pub pn_jid: Option<String>,
    /// The person's LID, when disclosed.
    pub lid: Option<String>,
    /// The contact's About / text status, when set and
    /// their privacy allows the query to see it.
    pub about: Option<String>,
    /// The profile picture's server-side ID, when the
    /// contact has a picture: the change-detection token
    /// for the avatar cache.
    pub picture_id: Option<String>,
    /// Whether the account is a business account.
    pub is_business: bool,
    /// The certified business name, when the account
    /// holds one.
    pub verified_name: Option<String>,
    /// The contact's Meta username, without the
    /// display-only `@` prefix, when the account has one.
    pub username: Option<String>,
}
