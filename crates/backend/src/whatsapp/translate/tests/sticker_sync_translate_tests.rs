#[cfg(test)]
mod sticker_sync_translate_tests {
    use super::translate_event;
    use crate::{BackendEvent, EventSink};
    use whatsapp_rust::wacore::types::events::{
        Event, FavoriteStickerUpdate, RemoveRecentStickerUpdate,
    };

    fn sink() -> (EventSink, std::sync::mpsc::Receiver<BackendEvent>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        (EventSink { tx, wake: std::sync::Arc::new(|| {}) }, rx)
    }

    /// A favorite-sticker sync from another device
    /// crosses the boundary as a typed backend event carrying
    /// the filehash and the direction.
    #[test]
    fn favorite_sticker_update_crosses_the_boundary() {
        let (sink, rx) = sink();
        let mut action = whatsapp_rust::prelude::wa::sync_action_value::StickerAction::default();
        action.is_favorite = Some(true);
        let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .expect("valid timestamp");
        let event = Event::FavoriteStickerUpdate(
            FavoriteStickerUpdate::builder()
                .filehash("hash-a".to_owned())
                .timestamp(at)
                .action(Box::new(action))
                .from_full_sync(false)
                .build(),
        );
        translate_event(&event, &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::StickerFavoriteChanged { ref filehash, favorite: true })
                if filehash == "hash-a"
        ));
    }

    #[test]
    fn remove_recent_sticker_update_crosses_the_boundary() {
        let (sink, rx) = sink();
        let at = whatsapp_rust::wacore::chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .expect("valid timestamp");
        let event = Event::RemoveRecentStickerUpdate(
            RemoveRecentStickerUpdate::builder()
                .filehash("hash-b".to_owned())
                .timestamp(at)
                .action(Box::new(
                    whatsapp_rust::prelude::wa::sync_action_value::RemoveRecentStickerAction::default(),
                ))
                .from_full_sync(false)
                .build(),
        );
        translate_event(&event, &sink, &[], &mut super::IdentityBook::default());
        assert!(matches!(
            rx.try_recv(),
            Ok(BackendEvent::RecentStickerRemoved { ref filehash }) if filehash == "hash-b"
        ));
    }
}
