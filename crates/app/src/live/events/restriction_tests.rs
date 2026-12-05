//! The account restriction notice: a confirmed restriction
//! is presented as an error notice carrying its expiry.

use super::chat_state_routing_tests::{drain_all, live_app};
use super::*;

#[test]
fn an_account_restriction_shows_as_an_error_notice_with_its_expiry() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::AccountRestricted {
        restriction: backend::AccountRestriction {
            kind: backend::AccountRestrictionKind::ReachoutTimelock,
            ends_at: Some(1_814_400_000),
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let notice = app.shell.notice.as_ref().expect("a restriction raises a notice");
    assert_eq!(notice.kind, crate::state::NoticeKind::Error);
    assert!(
        notice.text.contains("restricted by WhatsApp"),
        "the notice names the restriction: {}",
        notice.text
    );
    assert!(
        notice.text.contains("2027"),
        "the notice carries the expiry the server reported: {}",
        notice.text
    );
}

#[test]
fn a_new_chat_cap_shows_its_own_notice_wording() {
    let (mut app, tx, ctx, _cmd_rx, _data_dir_guard) = live_app();
    tx.send(BackendEvent::AccountRestricted {
        restriction: backend::AccountRestriction {
            kind: backend::AccountRestrictionKind::NewChatCap,
            ends_at: None,
        },
    })
    .unwrap();
    drain_all(&mut app, &ctx);
    let notice = app.shell.notice.as_ref().expect("a cap raises a notice");
    assert_eq!(notice.kind, crate::state::NoticeKind::Error);
    assert!(
        notice.text.contains("limit for starting new chats"),
        "the notice names the new-chat limit: {}",
        notice.text
    );
}
