//! Contact operations: the ordered contact-mutation queue:
//! saves and removals run on one queue, drained by a single
//! task (see [`spawn_contact_queue`]).

use crate::{BackendEvent, EventSink};

/// One contact mutation on the ordered queue: a save, or
/// a removal, in dispatch order.
pub(super) enum ContactOp {
    Save(String, String, String, bool, u64),
    Remove(String, u64),
}

/// Contact saves and removals run on one ordered queue,
/// drained by a single task: contact mutations then commit
/// in dispatch order, so an earlier save for a number cannot
/// land after a later removal of it (or the reverse) and
/// silently undo the later action (the app discards the stale
/// outcome event, which would otherwise hide the undo
/// completely).
/// Reconciles the session's identity book with a removal
/// this device just confirmed: the book forgets the saved
/// entries under the number's JID and its counterpart
/// form, and the shrunken saved set is reported at once,
/// the same reconciliation a removal synced from another
/// device gets in the event funnel. Without it the book
/// goes on reporting the removed contact as saved in
/// every later report this session.
fn reconcile_removed_contact(
    identities: &std::sync::Mutex<super::translate::IdentityBook>,
    events: &EventSink,
    digits: &str,
) {
    let jid = format!("{digits}@s.whatsapp.net");
    let mut book = identities.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    book.forget_saved(&jid);
    book.report_saved_contacts(events);
}

pub(super) fn spawn_contact_queue(
    client: std::sync::Arc<whatsapp_rust::Client>,
    events: EventSink,
    identities: std::sync::Arc<std::sync::Mutex<super::translate::IdentityBook>>,
) -> tokio::sync::mpsc::UnboundedSender<ContactOp> {
    let (save_tx, mut save_rx) = tokio::sync::mpsc::unbounded_channel::<ContactOp>();
    tokio::spawn(async move {
        while let Some(op) = save_rx.recv().await {
            match op {
                ContactOp::Save(phone, full_name, first_name, save_on_primary, request_id) => {
                    match crate::phone_digits(&phone) {
                        None => events.emit(BackendEvent::ContactSaveFailed {
                            phone,
                            message: "That does not look like a phone number: \
                                      use the full international format, digits only."
                                .to_owned(),
                            request_id,
                        }),
                        Some(digits) => {
                            match super::profile::save_contact(
                                &client,
                                &digits,
                                &full_name,
                                &first_name,
                                save_on_primary,
                            )
                            .await
                            {
                                Ok(()) => {
                                    events.emit(BackendEvent::ContactSaved { phone, request_id })
                                }
                                Err(message) => events.emit(BackendEvent::ContactSaveFailed {
                                    phone,
                                    message,
                                    request_id,
                                }),
                            }
                        }
                    }
                }
                ContactOp::Remove(phone, request_id) => match crate::phone_digits(&phone) {
                    None => events.emit(BackendEvent::ContactRemoveFailed {
                        phone,
                        message: "That does not look like a phone number: \
                                  use the full international format, digits only."
                            .to_owned(),
                        request_id,
                    }),
                    Some(digits) => match super::profile::remove_contact(&client, &digits).await {
                        Ok(()) => {
                            reconcile_removed_contact(&identities, &events, &digits);
                            events.emit(BackendEvent::ContactRemoved { phone, request_id })
                        }
                        Err(message) => events.emit(BackendEvent::ContactRemoveFailed {
                            phone,
                            message,
                            request_id,
                        }),
                    },
                },
            }
        }
    });
    save_tx
}

#[cfg(test)]
mod tests {
    use super::reconcile_removed_contact;
    use crate::{BackendEvent, EventSink};

    fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
    }

    /// A confirmed local removal reconciles the book: the
    /// saved entry leaves it and the shrunken set is
    /// reported at once; reconciling a number the book
    /// does not hold reports nothing.
    #[test]
    fn reconcile_forgets_the_saved_entry_and_reports_the_shrunken_set() {
        let (events, rx) = sink();
        let book = std::sync::Mutex::new(super::super::translate::IdentityBook::default());
        {
            let mut guard = book.lock().unwrap();
            guard.note_saved("6281111111111@s.whatsapp.net", "Saved Sarah");
            guard.report_saved_contacts(&events);
        }
        let _ = rx.try_iter().count();
        reconcile_removed_contact(&book, &events, "6281111111111");
        let reports: Vec<BackendEvent> = rx.try_iter().collect();
        assert_eq!(reports.len(), 1, "the shrunken set is reported once: {reports:?}");
        match &reports[0] {
            BackendEvent::SavedContacts { contacts } => {
                assert!(contacts.is_empty(), "the removed contact is gone: {contacts:?}")
            }
            other => panic!("expected a SavedContacts report, got {other:?}"),
        }
        reconcile_removed_contact(&book, &events, "6289999999999");
        assert!(rx.try_iter().next().is_none(), "an unknown number reports nothing");
    }
}
