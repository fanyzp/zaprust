//! Regression tests for the PR #146 landing findings: a
//! rejected privacy exception edit (N11) and media that
//! lands after its chat was deleted (N10). Kept out of the
//! burst-drain suite so that file stays inside its fence.

use super::burst_drain_tests::{drain_all, live_app, make_real, seed_media_files, video_message};
use super::*;

const CHAT_JID: &str = "6281234567890@s.whatsapp.net";
const BASE_TS: i64 = 1_700_000_000;

/// Regression (PR #146 N11): a rejected exception edit must
/// restore the confirmed list in the mirror, not leave the
/// rejected selection checked. The backend's failure
/// read-back carries the confirmed list in the category's
/// `{category}_exceptions` key; before the fix the read-back
/// carried only category values and `apply_privacy_state`
/// never touched the mirror, so the rejected JID stayed.
#[test]
fn rejected_privacy_exception_edit_restores_the_confirmed_list() {
    const KEPT: &str = "628111222333@s.whatsapp.net";
    const REJECTED: &str = "628444555666@s.whatsapp.net";
    let (mut app, tx, ctx, _cmd_rx) = live_app();
    let readback = |category: &str, value: &str, confirmed: &str| {
        let mut map = std::collections::BTreeMap::new();
        map.insert(category.to_owned(), value.to_owned());
        map.insert(format!("{category}_exceptions"), confirmed.to_owned());
        BackendEvent::PrivacyState(map)
    };
    // A first edit lands and the backend confirms it.
    app.set_privacy_exceptions("profile", vec![KEPT.to_owned()]);
    tx.send(readback("profile", "contact_blacklist", KEPT)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("profile"),
        Some(&vec![KEPT.to_owned()]),
        "the confirmed list is the mirror's list"
    );
    // A second edit is adopted optimistically, then
    // rejected: the read-back names the list the server
    // kept, and the mirror follows it.
    app.set_privacy_exceptions("profile", vec![KEPT.to_owned(), REJECTED.to_owned()]);
    assert_eq!(app.session.privacy_exception_lists["profile"].len(), 2);
    tx.send(readback("profile", "contacts", KEPT)).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("profile"),
        Some(&vec![KEPT.to_owned()]),
        "the rejected name leaves the mirror"
    );
    // A rejected first-ever edit for another category
    // restores the empty confirmed list.
    app.set_privacy_exceptions("last", vec![REJECTED.to_owned()]);
    tx.send(readback("last", "contacts", "")).unwrap();
    drain_all(&mut app, &ctx);
    assert_eq!(
        app.session.privacy_exception_lists.get("last"),
        Some(&Vec::<String>::new()),
        "a category with no confirmed list reconciles to empty"
    );
}
