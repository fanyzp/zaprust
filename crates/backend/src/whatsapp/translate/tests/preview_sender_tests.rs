//! The "~" push-name prefix rule for group chat-list
//! previews: a non-contact sender's push name is prefixed,
//! a saved contact's name is not, and the number and masked
//! fallbacks (which are not push names) stay plain. Each
//! test derives its label through the book's own label
//! resolution first, so the pair (label, preview) is the
//! pair the translation paths actually produce.

use super::super::IdentityBook;

const PN: &str = "6281234567890@s.whatsapp.net";
const LID: &str = "123456789012345@lid";

fn book_with_push(jid: &str, push: &str) -> IdentityBook {
    let mut book = IdentityBook::default();
    book.push.insert(jid.to_owned(), push.to_owned());
    book
}

fn book_with_saved(jid: &str, saved: &str) -> IdentityBook {
    let mut book = IdentityBook::default();
    book.saved.insert(jid.to_owned(), saved.to_owned());
    book
}

#[test]
fn preview_prefixes_the_push_name_of_a_non_contact() {
    let book = book_with_push(PN, "Dani Joest");
    let label = book.sender_label(PN, "");
    assert_eq!(label, "Dani Joest");
    assert_eq!(book.preview_sender_label(Some(PN), &label), "~Dani Joest");
    assert_eq!(book.preview_sender(Some(PN), Some(&label)).as_deref(), Some("~Dani Joest"));
}

#[test]
fn preview_keeps_a_saved_contacts_name_plain() {
    // The saved name wins the label over the push name, and
    // the preview of a saved sender carries no marker: if
    // the rule prefixed saved senders too, this reads
    // "~Dani Joest" and fails.
    let mut book = book_with_saved(PN, "Dani Joest");
    book.push.insert(PN.to_owned(), "Dani J".to_owned());
    let label = book.sender_label(PN, "Dani J");
    assert_eq!(label, "Dani Joest");
    assert_eq!(book.preview_sender_label(Some(PN), &label), "Dani Joest");
}

#[test]
fn preview_prefixes_a_push_name_only_the_message_carries() {
    // No book entry at all: the label is the push name this
    // message itself carried (the live path's own-push leg),
    // which is a push name of a non-contact all the same.
    let book = IdentityBook::default();
    let label = book.sender_label(PN, "En");
    assert_eq!(label, "En");
    assert_eq!(book.preview_sender_label(Some(PN), &label), "~En");
}

#[test]
fn preview_keeps_the_number_fallback_plain() {
    // No name in any source: the label is the formatted
    // number, which is not a push name and takes no marker.
    let book = IdentityBook::default();
    let label = book.sender_label(PN, "");
    assert_eq!(label, "+6281234567890");
    assert_eq!(book.preview_sender_label(Some(PN), &label), "+6281234567890");
}

#[test]
fn preview_keeps_the_masked_fallback_plain() {
    // A LID sender with no mapping and no name: the label
    // is the masked identifier, a fallback, not a push name.
    let book = IdentityBook::default();
    let label = book.sender_label(LID, "");
    assert_eq!(label, "123 \u{2022}\u{2022}\u{2022} 2345");
    assert_eq!(book.preview_sender_label(Some(LID), &label), label);
}

#[test]
fn preview_without_a_sender_jid_keeps_the_label() {
    // No JID means no provenance to judge: the label stands
    // exactly as resolved, never prefixed on a guess.
    let book = book_with_push(PN, "Dani Joest");
    assert_eq!(book.preview_sender_label(None, "Dani Joest"), "Dani Joest");
}

#[test]
fn preview_sender_is_none_without_a_label() {
    // An own message carries no sender label, so the
    // preview slot stays empty (the row paints the delivery
    // ticks instead of a prefix).
    let book = book_with_push(PN, "Dani Joest");
    assert_eq!(book.preview_sender(Some(PN), None), None);
}

#[test]
fn preview_follows_the_counterpart_form() {
    // The person is saved under their phone-number JID and
    // addressed by LID: the saved name still governs, so
    // the preview stays plain. The same pairing with only a
    // push name prefixes it.
    let mut saved_book = book_with_saved(PN, "Saved Sarah");
    saved_book.learn_pair(LID, PN);
    let label = saved_book.sender_label(LID, "");
    assert_eq!(label, "Saved Sarah");
    assert_eq!(saved_book.preview_sender_label(Some(LID), &label), "Saved Sarah");

    let mut push_book = book_with_push(PN, "Push Sarah");
    push_book.learn_pair(LID, PN);
    let label = push_book.sender_label(LID, "");
    assert_eq!(label, "Push Sarah");
    assert_eq!(push_book.preview_sender_label(Some(LID), &label), "~Push Sarah");
}

#[test]
fn preview_sender_flattens_the_composed_label() {
    // The preview is one line: a push name carrying raw
    // whitespace flattens with the prefix attached, the
    // same flattening the plain form gets.
    let book = IdentityBook::default();
    assert_eq!(
        book.preview_sender(Some(PN), Some("Dani\n  Joest")).as_deref(),
        Some("~Dani Joest")
    );
}
