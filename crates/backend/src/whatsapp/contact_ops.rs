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
pub(super) fn spawn_contact_queue(
    client: std::sync::Arc<whatsapp_rust::Client>,
    events: EventSink,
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
                        Ok(()) => events.emit(BackendEvent::ContactRemoved { phone, request_id }),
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
