//! Contact operations: the ordered contact-save queue.

use std::sync::Arc;

use crate::{BackendEvent, EventSink};

/// Spawns the ordered contact-save queue: saves commit in
/// dispatch order, so an earlier save for a number cannot land
/// after a later one and silently revert the name it stored.
pub(super) fn spawn_contact_save_queue(
    client: Arc<whatsapp_rust::Client>,
    events: EventSink,
) -> tokio::sync::mpsc::UnboundedSender<(String, String, String, bool, u64)> {
    let (save_tx, mut save_rx) =
        tokio::sync::mpsc::unbounded_channel::<(String, String, String, bool, u64)>();
    {
        let client = ctx.client.clone();
        let events = ctx.events.clone();
        tokio::spawn(async move {
            while let Some((phone, full_name, first_name, save_on_primary, request_id)) =
                save_rx.recv().await
            {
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
                            Ok(()) => events.emit(BackendEvent::ContactSaved { phone, request_id }),
                            Err(message) => events.emit(BackendEvent::ContactSaveFailed {
                                phone,
                                message,
                                request_id,
                            }),
                        }
                    }
                }
            }
        });
    }
    save_tx
}
