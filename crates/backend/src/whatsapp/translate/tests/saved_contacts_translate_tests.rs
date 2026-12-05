use super::{translate_event, translate_history_sync};
use crate::{BackendEvent, EventSink, SavedContact};
use whatsapp_rust::prelude::wa;
use whatsapp_rust::wacore::types::events::{ContactRemoved, ContactUpdate, Event};
use whatsapp_rust::wacore_binary::Jid;

fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
}

fn saved_reports(events: &[BackendEvent]) -> Vec<Vec<SavedContact>> {
    events
        .iter()
        .filter_map(|e| match e {
            BackendEvent::SavedContacts { contacts } => Some(contacts.clone()),
            _ => None,
        })
        .collect()
}

/// A history payload's inline
/// contacts are the account's address book: the saved set
/// is reported whole, one entry per person under the
/// phone-number JID (the same person also arrives under
/// their LID and must not appear twice), and a contact
/// known only under a LID stands under that LID.
#[test]
fn history_inline_contacts_are_reported_as_saved_contacts() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![
        {
            let mut c = wa::InlineContact::default();
            c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
            c.lid_jid = Some("57243458396358@lid".to_owned());
            c.full_name = Some("Bima Prasetyo".to_owned());
            c
        },
        {
            let mut c = wa::InlineContact::default();
            c.lid_jid = Some("128815045062660@lid".to_owned());
            c.full_name = Some("Lid Only".to_owned());
            c
        },
    ];
    // The payload's mappings table also carries Bima's
    // pair; the contact record's own two fields carry it
    // too, and either source ties the forms to
    // one person.
    sync.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        m.lid_jid = Some("57243458396358@lid".to_owned());
        m
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![
            SavedContact {
                jid: "128815045062660@lid".to_owned(),
                name: "Lid Only".to_owned(),
                alt_jids: Vec::new(),
            },
            SavedContact {
                jid: "6281234567890@s.whatsapp.net".to_owned(),
                name: "Bima Prasetyo".to_owned(),
                alt_jids: vec!["57243458396358@lid".to_owned()],
            },
        ]],
        "one report, one entry per person, the phone-number form winning"
    );
    // A replay of the same payload changes nothing in the
    // saved set, so it reports nothing again.
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "an unchanged set is not re-reported");
}

/// A contact update naming a new
/// saved contact reports the new set through the event
/// funnel, under the phone-number JID when the action
/// carries both forms.
#[test]
fn contact_update_reports_the_new_saved_contact() {
    let mut action = wa::sync_action_value::ContactAction::default();
    action.full_name = Some("Sari Wulandari".to_owned());
    action.pn_jid = Some("628111222333@s.whatsapp.net".to_owned());
    action.lid_jid = Some("21750217740322@lid".to_owned());
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let event = Event::ContactUpdate(
        ContactUpdate::builder()
            .jid("628111222333@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    );
    let (sink, rx) = sink();
    translate_event(&event, &sink, &[], &mut super::IdentityBook::default(), false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "628111222333@s.whatsapp.net".to_owned(),
            name: "Sari Wulandari".to_owned(),
            alt_jids: vec!["21750217740322@lid".to_owned()],
        }]],
        "the new contact is reported once, under the phone-number JID"
    );
}

/// A contact update whose full name is the server-masked
/// phone form has not provided that name: candidate
/// selection falls through to the first name, and the mask
/// is neither reported as a saved contact nor broadcast as
/// a rename.
#[test]
fn contact_update_skips_a_server_masked_full_name() {
    let mut action = wa::sync_action_value::ContactAction::default();
    action.full_name = Some(
        "+62\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}\u{2219}33".to_owned(),
    );
    action.first_name = Some("Sari".to_owned());
    action.pn_jid = Some("628111222333@s.whatsapp.net".to_owned());
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let event = Event::ContactUpdate(
        ContactUpdate::builder()
            .jid("628111222333@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    );
    let (sink, rx) = sink();
    translate_event(&event, &sink, &[], &mut super::IdentityBook::default(), false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "628111222333@s.whatsapp.net".to_owned(),
            name: "Sari".to_owned(),
            alt_jids: Vec::new(),
        }]],
        "the first name is reported, never the mask"
    );
}

/// A mapping learned AFTER the
/// saved set was reported re-reports the set with the new
/// form edge. The contact is saved under both JID forms
/// by a history payload that carries no mapping, so the
/// first report stands the person as two entries with no
/// alternate forms. A contact update with the UNCHANGED
/// name then teaches the pair: the saved notes no-op, the
/// mapping is the only thing that moves, and it alone
/// must produce a second report carrying one merged entry
/// with the LID as the phone entry's alternate form.
///
/// The unmapped twin state is built from two separate
/// single-form records: one record carrying both forms
/// teaches the pair itself, so it cannot stand as the
/// pre-mapping state.
#[test]
fn mapping_learned_by_an_unchanged_name_update_re_reports_the_saved_set() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![
        {
            let mut c = wa::InlineContact::default();
            c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
            c.full_name = Some("Bima Prasetyo".to_owned());
            c
        },
        {
            let mut c = wa::InlineContact::default();
            c.lid_jid = Some("57243458396358@lid".to_owned());
            c.full_name = Some("Bima Prasetyo".to_owned());
            c
        },
    ];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![
            SavedContact {
                jid: "57243458396358@lid".to_owned(),
                name: "Bima Prasetyo".to_owned(),
                alt_jids: Vec::new(),
            },
            SavedContact {
                jid: "6281234567890@s.whatsapp.net".to_owned(),
                name: "Bima Prasetyo".to_owned(),
                alt_jids: Vec::new(),
            },
        ]],
        "without a mapping the two forms stand as two entries with no alternates"
    );

    let mut action = wa::sync_action_value::ContactAction::default();
    action.full_name = Some("Bima Prasetyo".to_owned());
    action.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
    action.lid_jid = Some("57243458396358@lid".to_owned());
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let update = Event::ContactUpdate(
        ContactUpdate::builder()
            .jid("6281234567890@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    );
    translate_event(&update, &sink, &[], &mut book, false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "the learned mapping re-reports the set: one entry, the LID as its alternate"
    );
}

/// One history inline contact
/// carrying BOTH JID forms, with no mappings-table entry
/// at all, is one saved person from the moment of
/// absorption: the contact record's own two fields are
/// the pairing evidence, so the report carries one merged
/// entry with the LID as the phone entry's alternate, and
/// the canonical key resolves both forms to the phone
/// form. Reporting the same payload as two entries
/// with no alternates would make an except-mode status
/// exception naming one form miss the person under the
/// other.
#[test]
fn history_inline_contact_with_both_forms_is_one_saved_person_without_a_mappings_entry() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    // Deliberately no phone_number_to_lid_mappings: the
    // contact record's own fields are the only pairing
    // evidence in the payload.
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "one record with both forms reports one person, the LID as its alternate"
    );
    assert_eq!(
        book.canonical_key("57243458396358@lid"),
        "6281234567890@s.whatsapp.net",
        "the LID resolves to the phone form the saved set uses"
    );
    assert_eq!(book.canonical_key("6281234567890@s.whatsapp.net"), "6281234567890@s.whatsapp.net");
    // A replay of the same payload changes nothing in the
    // book, so it reports nothing again.
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "an unchanged set is not re-reported");
}

/// A contact update carrying both
/// JID forms but NO name teaches the book the pairing
/// anyway: the pair is an identity fact, only the saved
/// name is name-gated. The contact below is saved under
/// their LID alone; the name-less update teaches the
/// pair, the funnel re-reports the set with the phone
/// form as the LID entry's alternate, and the phone form
/// now resolves to the saved name, while the update
/// itself broadcasts no name anywhere.
#[test]
fn nameless_contact_update_teaches_the_form_pair() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "57243458396358@lid".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: Vec::new(),
        }]],
        "the contact is first reported under their LID alone"
    );

    let mut action = wa::sync_action_value::ContactAction::default();
    action.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
    action.lid_jid = Some("57243458396358@lid".to_owned());
    // No full_name, first_name or username: the action
    // carries the pair and no name.
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let update = Event::ContactUpdate(
        ContactUpdate::builder()
            .jid("6281234567890@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    );
    translate_event(&update, &sink, &[], &mut book, false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "57243458396358@lid".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["6281234567890@s.whatsapp.net".to_owned()],
        }]],
        "the learned pair re-reports the set: the phone form is the LID entry's alternate"
    );
    assert!(
        events.iter().all(|e| !matches!(
            e,
            BackendEvent::SenderNamed { .. } | BackendEvent::ChatRenamed { .. }
        )),
        "a name-less update broadcasts no name"
    );
    assert_eq!(
        book.canonical_key("6281234567890@s.whatsapp.net"),
        "57243458396358@lid",
        "the phone form keys under the saved LID now that the pair is known"
    );
    assert_eq!(
        book.name_for("6281234567890@s.whatsapp.net").as_deref(),
        Some("Bima Prasetyo"),
        "the phone form resolves to the saved name through the learned pair"
    );
}

/// A mappings-only history payload
/// (no inline contacts at all) that teaches the form pair
/// of a contact the book already holds re-reports the set
/// with the new alternate form, through the absorb path.
#[test]
fn mappings_only_payload_re_reports_a_saved_contact_with_its_new_form() {
    let mut first = wa::HistorySync::default();
    first.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&first, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: Vec::new(),
        }]],
        "the contact is first reported under its phone form alone"
    );

    let mut second = wa::HistorySync::default();
    second.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        m.lid_jid = Some("57243458396358@lid".to_owned());
        m
    }];
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "the mappings-only payload re-reports the contact with its alternate form"
    );
}

/// The report discipline stays
/// bounded by the saved set. A mappings-only payload
/// naming a person the book does NOT hold changes nothing
/// the report carries, so it emits nothing, and neither
/// does its replay.
#[test]
fn mappings_only_payload_for_an_unsaved_person_reports_nothing() {
    let mut first = wa::HistorySync::default();
    first.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&first, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the saved contact is reported once");

    let mut second = wa::HistorySync::default();
    second.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("628999888777@s.whatsapp.net".to_owned());
        m.lid_jid = Some("999888777666555@lid".to_owned());
        m
    }];
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(
        saved_reports(&events).is_empty(),
        "a mapping for a person outside the saved set is not reported"
    );
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "its replay is not reported either");
}

/// A contact changes numbers: the
/// LID is stable, the phone number changes, and a live
/// mapping source teaches the new pair. The pairing maps
/// must stay inverses: the old number's reverse edge is
/// retired, the saved entry follows the person to the new
/// number, and the re-report carries exactly ONE entry
/// (the new number, the LID as its alternate). An
/// insert-only learning would leave the old number's
/// edge standing, so the set would report the person twice,
/// once per number, each entry claiming the same LID.
#[test]
fn repoint_through_note_mapping_keeps_one_saved_entry_under_the_new_number() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "the contact is first reported under the old number"
    );

    let learned = book.note_mapping("57243458396358@lid", "628999000111@s.whatsapp.net");
    assert_eq!(
        learned,
        Some(("57243458396358@lid".to_owned(), "628999000111@s.whatsapp.net".to_owned())),
        "a re-point is a learning: the caller re-runs the healing it unlocks"
    );
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "628999000111@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "after the re-point the set carries one entry, under the new number"
    );
    assert_eq!(book.canonical_key("57243458396358@lid"), "628999000111@s.whatsapp.net");
    assert_eq!(book.canonical_key("628999000111@s.whatsapp.net"), "628999000111@s.whatsapp.net");
    assert_eq!(
        book.canonical_key("6281234567890@s.whatsapp.net"),
        "6281234567890@s.whatsapp.net",
        "the old number no longer resolves to the person"
    );
    assert_eq!(
        book.name_for("6281234567890@s.whatsapp.net"),
        None,
        "the saved name left the old number with the person: a recycled number inherits nothing"
    );
    assert_eq!(book.name_for("628999000111@s.whatsapp.net").as_deref(), Some("Bima Prasetyo"));

    // The same pair taught again changes nothing and
    // reports nothing: the pairing has settled.
    assert_eq!(book.note_mapping("57243458396358@lid", "628999000111@s.whatsapp.net"), None);
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "a settled pairing does not re-report");
}

/// The same number change arriving
/// as a later history payload whose mappings table alone
/// carries the new pair. Absorb learns through the same
/// path, so the old number's edge is retired and the
/// saved entry moves even though the payload carries no
/// saved name at all: the retired number's saved key is
/// what the relevance check must count as held.
#[test]
fn repoint_through_a_mappings_only_payload_moves_the_saved_entry() {
    let mut first = wa::HistorySync::default();
    first.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&first, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the contact is reported under the old number");

    let mut second = wa::HistorySync::default();
    second.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("628999000111@s.whatsapp.net".to_owned());
        m.lid_jid = Some("57243458396358@lid".to_owned());
        m
    }];
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "628999000111@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "the mappings-only re-point re-reports one entry, under the new number"
    );
    assert_eq!(
        book.name_for("6281234567890@s.whatsapp.net"),
        None,
        "the saved entry moved off the old number"
    );

    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "a replay of the re-point reports nothing");
}

/// The number change arriving as a
/// later payload's contact record, carrying both forms at
/// the new number. The absorbed record's own pairing
/// re-points the book, and the set still lands on one
/// entry under the new number.
#[test]
fn repoint_through_a_contact_record_payload_keeps_one_saved_entry() {
    let mut first = wa::HistorySync::default();
    first.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&first, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the contact is reported under the old number");

    let mut second = wa::HistorySync::default();
    second.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("628999000111@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "628999000111@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }]],
        "the record re-point re-reports one entry, under the new number"
    );
    assert_eq!(book.canonical_key("57243458396358@lid"), "628999000111@s.whatsapp.net");
    assert_eq!(book.name_for("6281234567890@s.whatsapp.net"), None);
}

/// Forgetting a
/// re-pointed contact removes the person completely. The
/// removal resolves through the current counterpart, and
/// because the re-point already moved the saved entry off
/// the old number, no ghost entry under the old number
/// survives the forget (forgetting through the stale
/// counterpart would leave the old number's entry behind).
#[test]
fn forgetting_a_repointed_contact_leaves_no_ghost_entry() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("57243458396358@lid".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the contact is reported under the old number");

    assert!(book.note_mapping("57243458396358@lid", "628999000111@s.whatsapp.net").is_some());
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the re-point re-reported the moved entry");

    // Forgetting under the OLD number finds nothing: the
    // entry already moved off it, so the set is unchanged
    // and nothing re-reports.
    book.forget_saved("6281234567890@s.whatsapp.net");
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "the old number holds nothing to forget");
    assert_eq!(
        book.saved_contacts(),
        vec![SavedContact {
            jid: "628999000111@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: vec!["57243458396358@lid".to_owned()],
        }],
        "the one entry stands under the new number"
    );

    // Forgetting under the LID removes the person under
    // both remaining forms; no entry survives anywhere.
    book.forget_saved("57243458396358@lid");
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![Vec::<SavedContact>::new()],
        "the removal re-reports the set with the person gone"
    );
    assert!(book.saved_contacts().is_empty(), "no ghost entry remains under any form");
    assert_eq!(book.name_for("628999000111@s.whatsapp.net"), None);
    assert_eq!(book.name_for("57243458396358@lid"), None);
    assert_eq!(book.name_for("6281234567890@s.whatsapp.net"), None);
}

/// The revision
/// discipline survives re-points. A re-point for a person
/// the address book does not hold changes nothing the
/// report carries, through either funnel (a live mapping
/// source, an absorbed payload), so it emits nothing:
/// report volume stays bounded by the saved set.
#[test]
fn repoint_for_an_unsaved_person_reports_nothing() {
    let (sink, rx) = sink();
    let mut book = mapped_book();
    // A first learning and then a re-point, both for a
    // person outside the saved set, through the live
    // mapping path.
    assert!(
        book.note_mapping("999888777666555@lid", "628999888777@s.whatsapp.net").is_some(),
        "the first learning is a learning"
    );
    assert!(
        book.note_mapping("999888777666555@lid", "628777666555@s.whatsapp.net").is_some(),
        "the re-point is a learning"
    );
    book.report_saved_contacts(&sink);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(
        saved_reports(&events).is_empty(),
        "neither the learning nor the re-point of an unsaved person is reported"
    );

    // The same through absorbed payloads: a mappings-only
    // payload teaches the pair, the next re-points it.
    let mut first = wa::HistorySync::default();
    first.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("628111000222@s.whatsapp.net".to_owned());
        m.lid_jid = Some("111222333444555@lid".to_owned());
        m
    }];
    translate_history_sync(&first, &sink, &mut book);
    let mut second = wa::HistorySync::default();
    second.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("628333000444@s.whatsapp.net".to_owned());
        m.lid_jid = Some("111222333444555@lid".to_owned());
        m
    }];
    translate_history_sync(&second, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(
        saved_reports(&events).is_empty(),
        "an absorbed re-point of an unsaved person is not reported either"
    );
}

/// A corrupt contact record (or
/// mappings entry) naming one JID as both of a contact's
/// forms teaches no pairing: the JID must not become its
/// own counterpart and stand as its own alternate form.
/// The live mapping path has always guarded the case; the
/// history paths share the guard through the one learning
/// path.
#[test]
fn self_pair_records_teach_no_pairing() {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![{
        let mut c = wa::InlineContact::default();
        c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.lid_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        c.full_name = Some("Bima Prasetyo".to_owned());
        c
    }];
    sync.phone_number_to_lid_mappings = vec![{
        let mut m = wa::PhoneNumberToLIDMapping::default();
        m.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        m.lid_jid = Some("6281234567890@s.whatsapp.net".to_owned());
        m
    }];
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![vec![SavedContact {
            jid: "6281234567890@s.whatsapp.net".to_owned(),
            name: "Bima Prasetyo".to_owned(),
            alt_jids: Vec::new(),
        }]],
        "the contact stands as one entry with no alternate form, not as its own alternate"
    );
    assert_eq!(book.canonical_key("6281234567890@s.whatsapp.net"), "6281234567890@s.whatsapp.net");
}

/// The book a history payload with two mapped contacts
/// leaves behind: Bima saved under both forms, and a
/// contact saved only under their LID whose phone-number
/// form the mappings still know.
fn mapped_book() -> super::IdentityBook {
    let mut sync = wa::HistorySync::default();
    sync.inline_contacts = vec![
        {
            let mut c = wa::InlineContact::default();
            c.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
            c.lid_jid = Some("57243458396358@lid".to_owned());
            c.full_name = Some("Bima Prasetyo".to_owned());
            c
        },
        {
            let mut c = wa::InlineContact::default();
            c.lid_jid = Some("128815045062660@lid".to_owned());
            c.full_name = Some("Lid Only".to_owned());
            c
        },
    ];
    sync.phone_number_to_lid_mappings = vec![
        {
            let mut m = wa::PhoneNumberToLIDMapping::default();
            m.pn_jid = Some("6281234567890@s.whatsapp.net".to_owned());
            m.lid_jid = Some("57243458396358@lid".to_owned());
            m
        },
        {
            let mut m = wa::PhoneNumberToLIDMapping::default();
            m.pn_jid = Some("628555000111@s.whatsapp.net".to_owned());
            m.lid_jid = Some("128815045062660@lid".to_owned());
            m
        },
    ];
    let (sink, _rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_history_sync(&sync, &sink, &mut book);
    book
}

/// The canonical key names the form
/// the saved set uses, whichever form the JID arrives in:
/// a person saved under both forms keys under the phone
/// number from either side, a person saved only under
/// their LID keys under the LID from either side, and an
/// unsaved JID passes through unchanged.
#[test]
fn canonical_key_names_the_saved_form_in_both_directions() {
    let book = mapped_book();
    assert_eq!(
        book.canonical_key("57243458396358@lid"),
        "6281234567890@s.whatsapp.net",
        "a LID whose phone form is saved keys under the phone form"
    );
    assert_eq!(book.canonical_key("6281234567890@s.whatsapp.net"), "6281234567890@s.whatsapp.net");
    assert_eq!(
        book.canonical_key("128815045062660@lid"),
        "128815045062660@lid",
        "a contact saved only under their LID keys under the LID"
    );
    assert_eq!(
        book.canonical_key("628555000111@s.whatsapp.net"),
        "128815045062660@lid",
        "the phone form of a LID-only contact keys under the saved LID"
    );
    assert_eq!(
        book.canonical_key("628999999999@s.whatsapp.net"),
        "628999999999@s.whatsapp.net",
        "an unsaved JID passes through unchanged"
    );
}

/// A contact removal synced from
/// another device forgets the saved contact under BOTH
/// JID forms, even though the removal event names only
/// one: the shrunken set is re-reported (here, empty), and
/// name resolution no longer returns the saved name for
/// either form.
#[test]
fn contact_removal_forgets_the_saved_contact_under_both_forms() {
    let mut action = wa::sync_action_value::ContactAction::default();
    action.full_name = Some("Sari Wulandari".to_owned());
    action.pn_jid = Some("628111222333@s.whatsapp.net".to_owned());
    action.lid_jid = Some("21750217740322@lid".to_owned());
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let update = Event::ContactUpdate(
        ContactUpdate::builder()
            .jid("628111222333@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    );
    let (sink, rx) = sink();
    let mut book = super::IdentityBook::default();
    translate_event(&update, &sink, &[], &mut book, false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(saved_reports(&events).len(), 1, "the update reported the new contact");
    assert_eq!(book.name_for("628111222333@s.whatsapp.net").as_deref(), Some("Sari Wulandari"));

    let removed = Event::ContactRemoved(
        ContactRemoved::builder()
            .jid("21750217740322@lid".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .from_full_sync(false)
            .build(),
    );
    translate_event(&removed, &sink, &[], &mut book, false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert_eq!(
        saved_reports(&events),
        vec![Vec::<SavedContact>::new()],
        "the removal re-reports the saved set with the contact gone"
    );
    assert_eq!(
        book.name_for("628111222333@s.whatsapp.net"),
        None,
        "the saved name is forgotten under the phone form too"
    );
    assert_eq!(book.name_for("21750217740322@lid"), None);
}

/// A re-point onto a number that already holds a saved
/// name: the moved name must not be dropped. It stays
/// reachable under the person's LID, and the number keeps
/// the name it already held.
#[test]
fn repoint_onto_an_occupied_number_keeps_the_moved_name_under_the_lid() {
    let mut book = super::IdentityBook::default();
    book.note_saved("628111100001@s.whatsapp.net", "Andi Wijaya");
    book.note_saved("628222200002@s.whatsapp.net", "Bima Prasetyo");
    book.note_mapping("572400000001@lid", "628111100001@s.whatsapp.net");
    // Andi's LID is re-pointed to Bima's number.
    book.note_mapping("572400000001@lid", "628222200002@s.whatsapp.net");
    assert_eq!(
        book.name_for("572400000001@lid").as_deref(),
        Some("Andi Wijaya"),
        "the displaced name stays reachable under the LID"
    );
    assert_eq!(
        book.name_for("628222200002@s.whatsapp.net").as_deref(),
        Some("Bima Prasetyo"),
        "the number keeps its own saved name"
    );
    assert_eq!(
        book.name_for("628111100001@s.whatsapp.net"),
        None,
        "the old number holds no name anymore"
    );
}

/// One payload re-pointing two contacts at once, swapping
/// their numbers: both saved names survive, each attached
/// to the right person under both of their forms.
#[test]
fn batch_repoint_swapping_two_numbers_keeps_both_names_on_the_right_people() {
    let mut book = super::IdentityBook::default();
    book.note_saved("628111100001@s.whatsapp.net", "Andi Wijaya");
    book.note_saved("628222200002@s.whatsapp.net", "Bima Prasetyo");
    book.note_mapping("572400000001@lid", "628111100001@s.whatsapp.net");
    book.note_mapping("572400000002@lid", "628222200002@s.whatsapp.net");
    let mut payload = super::IdentityBook::default();
    payload.note_mapping("572400000001@lid", "628222200002@s.whatsapp.net");
    payload.note_mapping("572400000002@lid", "628111100001@s.whatsapp.net");
    book.absorb(payload);
    assert_eq!(book.name_for("572400000001@lid").as_deref(), Some("Andi Wijaya"));
    assert_eq!(book.name_for("628222200002@s.whatsapp.net").as_deref(), Some("Andi Wijaya"));
    assert_eq!(book.name_for("572400000002@lid").as_deref(), Some("Bima Prasetyo"));
    assert_eq!(book.name_for("628111100001@s.whatsapp.net").as_deref(), Some("Bima Prasetyo"));
}

/// The same swap as above, but the payload also carries
/// its own saved-name assertions for both numbers (a
/// history payload combines an address-book snapshot with
/// its mappings): the names still follow their persons on
/// every form, the incoming assertions included.
#[test]
fn batch_repoint_swap_with_saved_assertions_keeps_names_on_the_right_people() {
    let mut book = super::IdentityBook::default();
    book.note_saved("628111100001@s.whatsapp.net", "Bima Prasetyo");
    book.note_saved("628222200002@s.whatsapp.net", "Andi Wijaya");
    book.note_mapping("572400000001@lid", "628111100001@s.whatsapp.net");
    book.note_mapping("572400000002@lid", "628222200002@s.whatsapp.net");
    let mut payload = super::IdentityBook::default();
    payload.note_saved("628111100001@s.whatsapp.net", "Bima Prasetyo");
    payload.note_saved("628222200002@s.whatsapp.net", "Andi Wijaya");
    payload.note_mapping("572400000001@lid", "628222200002@s.whatsapp.net");
    payload.note_mapping("572400000002@lid", "628111100001@s.whatsapp.net");
    book.absorb(payload);
    assert_eq!(book.name_for("572400000001@lid").as_deref(), Some("Bima Prasetyo"));
    assert_eq!(book.name_for("628222200002@s.whatsapp.net").as_deref(), Some("Bima Prasetyo"));
    assert_eq!(book.name_for("572400000002@lid").as_deref(), Some("Andi Wijaya"));
    assert_eq!(book.name_for("628111100001@s.whatsapp.net").as_deref(), Some("Andi Wijaya"));
}

/// A removal naming a contact the
/// book never saved changes nothing, so nothing is
/// re-reported: the revision discipline matches the growth
/// paths.
#[test]
fn contact_removal_of_an_unknown_contact_reports_nothing() {
    let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .expect("valid timestamp");
    let removed = Event::ContactRemoved(
        ContactRemoved::builder()
            .jid("628111222333@s.whatsapp.net".parse::<Jid>().expect("valid jid"))
            .timestamp(at)
            .from_full_sync(false)
            .build(),
    );
    let (sink, rx) = sink();
    translate_event(&removed, &sink, &[], &mut super::IdentityBook::default(), false);
    let events: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(saved_reports(&events).is_empty(), "an unknown removal is not re-reported");
}
