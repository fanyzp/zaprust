//! Receipt id chunking for the event drain.

/// Splits one receipt's protocol IDs into the chunk this frame
/// applies and the remainder: a single receipt can name
/// thousands of messages, and applying them all inside one event
/// call ignored the frame budget entirely. The caller re-queues
/// the remainder at the front of the event queue as a
/// continuation of the same receipt, so the drain's budget check
/// runs between chunks and no newer event overtakes the rest of
/// the receipt. Both parts keep the original order.
pub(super) fn split_receipt_ids(
    message_ids: Vec<String>,
    cap: usize,
) -> (Vec<String>, Vec<String>) {
    if message_ids.len() > cap {
        let mut ids = message_ids;
        let rest = ids.split_off(cap);
        (ids, rest)
    } else {
        (message_ids, Vec::new())
    }
}
