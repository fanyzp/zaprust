#[cfg(test)]
mod embedded_link_preview_tests {
    use super::{embedded_link_preview, privacy_map};
    use whatsapp_rust::prelude::wa;
    use whatsapp_rust::prelude::{MessageBuilderExt, MessageField};

    fn extended_text(
        text: &str,
        matched: Option<&str>,
        title: Option<&str>,
        description: Option<&str>,
    ) -> wa::Message {
        let mut extended = wa::message::ExtendedTextMessage::default();
        extended.text = Some(text.to_owned());
        extended.matched_text = matched.map(ToOwned::to_owned);
        extended.title = title.map(ToOwned::to_owned);
        extended.description = description.map(ToOwned::to_owned);
        let mut msg = wa::Message::default();
        msg.extended_text_message = MessageField::some(extended);
        msg
    }

    #[test]
    fn an_attached_preview_is_carried_through() {
        let msg = extended_text(
            "look at this https://example.com/page",
            Some("https://example.com/page"),
            Some("Example Page"),
            Some("A page about examples"),
        );
        let preview = embedded_link_preview(&msg).expect("the wire carried a preview");
        assert_eq!(preview.title, "Example Page");
        assert_eq!(preview.description, "A page about examples");
        assert_eq!(preview.url, "https://example.com/page");
    }

    #[test]
    fn a_title_alone_still_counts_as_a_preview() {
        let msg = extended_text(
            "https://example.com",
            Some("https://example.com"),
            Some("Example"),
            None,
        );
        let preview = embedded_link_preview(&msg).expect("title-only preview");
        assert_eq!(preview.title, "Example");
        assert_eq!(preview.description, "");
    }

    #[test]
    fn extended_text_without_preview_fields_yields_none() {
        // A plain reply or link text: the extended text carries
        // no sender-generated preview, and the receiver must not
        // manufacture one by fetching.
        let msg = extended_text("just a reply with https://example.com inside", None, None, None);
        assert!(embedded_link_preview(&msg).is_none());
    }

    #[test]
    fn plain_conversation_text_yields_none() {
        let msg = wa::Message::text("hello https://example.com");
        assert!(embedded_link_preview(&msg).is_none());
    }

    /// Every category the library returns survives translation,
    /// including the ones the Privacy page has no row for and the
    /// value spellings only they use. An
    /// unknown category or value is carried under its wire
    /// spelling instead of being dropped.
    #[test]
    fn privacy_map_carries_every_category() {
        use whatsapp_rust::privacy_settings::{
            PrivacyCategory, PrivacySetting, PrivacySettingsResponse, PrivacyValue,
        };
        let resp = PrivacySettingsResponse {
            settings: vec![
                PrivacySetting { category: PrivacyCategory::Last, value: PrivacyValue::Contacts },
                PrivacySetting { category: PrivacyCategory::CallAdd, value: PrivacyValue::Known },
                PrivacySetting { category: PrivacyCategory::Messages, value: PrivacyValue::All },
                PrivacySetting {
                    category: PrivacyCategory::DefenseMode,
                    value: PrivacyValue::OnStandard,
                },
                PrivacySetting {
                    category: PrivacyCategory::Other("futurecat".to_owned()),
                    value: PrivacyValue::Other("futureval".to_owned()),
                },
            ],
        };
        let map = privacy_map(&resp);
        assert_eq!(map.get("last").map(String::as_str), Some("contacts"));
        assert_eq!(map.get("calladd").map(String::as_str), Some("known"));
        assert_eq!(map.get("messages").map(String::as_str), Some("all"));
        assert_eq!(map.get("defense").map(String::as_str), Some("on_standard"));
        assert_eq!(map.get("futurecat").map(String::as_str), Some("futureval"));
        assert_eq!(map.len(), 5, "nothing the server sent is dropped");
    }
}
