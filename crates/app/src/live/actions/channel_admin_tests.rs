//! Channel admin operation and channel creation tests,
//! split out of the actions channel tests so that file stays
//! under its size fence; the harness helpers are shared from
//! the sibling channel_tests module.

use super::channel_tests::{
    channel_chat, channel_meta, drain_all, live_app, sent_commands, OWN_JID,
};
use crate::live::jid_id;
use backend::{BackendCommand, BackendEvent};

/// The channel admin ops' answers land in the cached
/// metadata: an edit renames the channel and its chat
/// row, the follower mute flips its flag, and a
/// transfer drops this account to Admin and asks for a
/// confirming info refetch.
#[test]
pub(super) fn channel_admin_op_answers_update_the_cached_meta() {
    let (mut app, tx, ctx, cmd_rx) = live_app();
    tx.send(channel_chat(OWN_JID, "Weekend Builds")).unwrap();
    tx.send(BackendEvent::ChannelsListed {
        channels: vec![channel_meta(OWN_JID, backend::LiveChannelRole::Owner)],
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let mut renamed = channel_meta(OWN_JID, backend::LiveChannelRole::Owner);
    renamed.name = "Weekend Builds Live".to_owned();
    renamed.description = "Build logs, live.".to_owned();
    tx.send(BackendEvent::ChannelInfoUpdated { channel: renamed }).unwrap();
    tx.send(BackendEvent::ChannelFollowerMuteSet { jid: OWN_JID.to_owned(), muted: true }).unwrap();
    drain_all(&mut app, &ctx);
    {
        let session = app.session.live.as_ref().unwrap();
        let meta = session.channel_meta.get(OWN_JID).expect("the meta is cached");
        assert_eq!(meta.name, "Weekend Builds Live", "the edit renames the cached meta");
        assert_eq!(meta.description, "Build logs, live.");
        assert!(meta.follower_muted, "the follower mute lands in the cached meta");
    }
    assert_eq!(
        app.chatlist.chats.iter().find(|c| c.id == jid_id(OWN_JID)).map(|c| c.title.as_str()),
        Some("Weekend Builds Live"),
        "the chat row follows the rename"
    );
    tx.send(BackendEvent::ChannelOwnershipTransferred {
        jid: OWN_JID.to_owned(),
        user_jid: "15551234567@s.whatsapp.net".to_owned(),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.live.as_ref().unwrap().channel_meta.get(OWN_JID).map(|m| m.role),
        Some(backend::LiveChannelRole::Admin),
        "the former owner stays on as an admin"
    );
    let sent = sent_commands(&cmd_rx);
    assert!(
        sent.contains(&BackendCommand::FetchChannelInfo { jid: OWN_JID.to_owned() }),
        "the transfer asks for a confirming info refetch: {sent:?}"
    );
}

/// A created channel opens: the create form closes and
/// the new channel's chat becomes the selection.
#[test]
pub(super) fn channel_created_opens_the_new_channel() {
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    app.panels.channel_create_open = true;
    tx.send(channel_chat(OWN_JID, "Weekend Builds")).unwrap();
    tx.send(BackendEvent::ChannelCreated {
        channel: channel_meta(OWN_JID, backend::LiveChannelRole::Owner),
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    assert!(!app.panels.channel_create_open, "the form closes");
    assert_eq!(app.chatlist.selected_chat, jid_id(OWN_JID), "the new channel opens");
    assert_eq!(
        app.session.live.as_ref().unwrap().channel_meta.get(OWN_JID).map(|m| m.role),
        Some(backend::LiveChannelRole::Owner),
        "the created metadata is cached"
    );
}
