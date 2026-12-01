//! Media domain state: texture caches, fetch
//! trackers, the voice and video players, and the
//! voice recorder. Owned by [`crate::state::App`] as
//! `app.media`; see MODULES.md rule 1 and
//! docs/STATE-FIELDS.md for the partition map. Moved
//! out of `state/mod.rs` at modularization step 3c.

use super::{PhotoFetchState, VoiceFetchState};

pub(crate) struct MediaState {
    /// Lazily-created demo photo texture.
    pub(crate) photo_texture: Option<egui::TextureHandle>,
    /// Decoded photo textures per app message ID: picked files and
    /// fetched received photos render their own pixels. In a real
    /// live session nothing is substituted for a photo whose bytes
    /// are not here (see `photo_fetch`); the demo photo texture
    /// stands in only in demo and test mode. Bounded (see
    /// `extras::TextureCache`): the oldest texture is evicted once
    /// the cap is passed.
    pub(crate) textures: crate::extras::TextureCache<u64>,
    /// Decoded demo persona portraits, keyed by display name (see
    /// demo_avatars.rs). Bounded like `textures`.
    pub(crate) avatar_textures: crate::extras::TextureCache<String>,
    /// Decoded live profile pictures, keyed by JID (see
    /// `live::LiveSession`'s avatar bookkeeping: the store's
    /// avatar rows and the backend's picture lookups feed this
    /// cache, and only this cache paints a real photo). Bounded
    /// like `textures`.
    pub(crate) live_avatar_textures: crate::extras::TextureCache<String>,
    /// Live sticker fetches in flight or failed, per app
    /// message ID, mirroring `photo_fetch`. A successful fetch
    /// removes the entry and lands the decoded texture in
    /// `textures` instead.
    pub(crate) sticker_fetch: std::collections::HashMap<u64, PhotoFetchState>,
    /// Decoded photo wire thumbnails per app message ID: the
    /// photo itself at preview fidelity, painted by its tile
    /// before (and while) the full bytes are fetched. Bounded
    /// like `textures`.
    pub(crate) photo_thumb_textures: crate::extras::TextureCache<u64>,
    /// View-once photos the user has already opened.
    pub(crate) opened_view_once: std::collections::HashSet<u64>,
    /// The view-once photo currently open in the viewer, if any.
    pub(crate) viewing_photo: Option<u64>,
    /// Live photo fetches in flight or failed, per app message ID.
    /// Absence means no fetch has been requested yet. A successful
    /// fetch removes the entry and lands the decoded texture in
    /// `textures` instead.
    pub(crate) photo_fetch: std::collections::HashMap<u64, PhotoFetchState>,
    /// Media downloads (save-to-disk) in flight, per app message
    /// ID: the message's download chip spins while its ID is in
    /// here, and the entry leaves when the backend answers with
    /// MediaSaved or an error.
    pub(crate) downloads: std::collections::HashSet<u64>,
    /// The view-once photo whose real pixels were actually
    /// painted in the viewer during the current viewing. Closing
    /// the viewer spends the single view only when this names the
    /// viewed message: a view-once photo whose bytes never
    /// arrived (or were never painted) has not been viewed, and
    /// its allowance survives.
    pub(crate) view_once_shown: Option<u64>,
    /// The voice-note playback session, when one note is loaded
    /// in the playback engine (playing or paused). The engine
    /// owns the position: it is the output's own consumption
    /// count, never a timed estimate.
    pub(crate) voice_player: Option<crate::player::VoicePlayer>,
    /// Voice fetches in flight or failed, per app message ID.
    /// Absence means no fetch has been requested yet; a landed
    /// fetch removes the entry and starts the player instead.
    pub(crate) voice_fetch: std::collections::HashMap<u64, VoiceFetchState>,
    /// The note the user most recently asked to hear. Fetched
    /// bytes start a player only for this note: bytes that land
    /// late for a note the user has already moved past are
    /// dropped, not played over the current one.
    pub(crate) voice_wanted: Option<u64>,
    /// The most recently decoded voice note's PCM, kept so
    /// replaying that note does not fetch and decode it again.
    /// One note only: decoded PCM is large (96 KB per second).
    pub(crate) voice_pcm: Option<(u64, std::sync::Arc<[i16]>)>,
    /// Seeks requested for a note whose bytes have not landed
    /// yet, applied to its player the moment it is created.
    pub(crate) voice_pending_seek: std::collections::HashMap<u64, f32>,
    /// Output sink for the voice player: the machine's device in
    /// normal runs. Tests and speaker-less machines substitute
    /// the null sink (see `player::VoiceSink`).
    pub(crate) voice_sink: crate::player::VoiceSink,
    /// Per-message voice playback rates chosen on the speed pill,
    /// owned here with the rest of the playback state: a fresh
    /// session starts at the stored rate, and cycling the pill
    /// mid-play updates both this map and the live session.
    pub(crate) voice_rates: std::collections::HashMap<u64, f32>,
    /// Decoded video thumbnail textures per app message ID: the
    /// real JPEG frame the sender's client embedded in the
    /// video's payload, decoded once and painted by the bubble
    /// and the viewer. A video without thumbnail bytes has no
    /// entry and paints its neutral tile; nothing generated is
    /// ever substituted. Bounded like `textures`.
    pub(crate) video_textures: crate::extras::TextureCache<u64>,
    /// Decoded embedded-thumbnail textures per app message ID
    /// for the kinds whose picture rides inside the payload: a
    /// location's map snapshot, a document's preview image, a
    /// link preview's picture. One message has one kind, so one
    /// cache serves all three. Bounded like `video_textures`.
    pub(crate) embedded_textures: crate::extras::TextureCache<u64>,
    /// Thumbnail bytes that failed to decode, keyed by
    /// (message ID, byte fingerprint): sender-controlled
    /// wire bytes that do not decode are attempted once,
    /// not once per frame for as long as they are visible.
    /// Replaced bytes carry a new fingerprint and retry.
    /// Bounded by [`MAX_DECODE_FAILURE_NEGATIVES`] through
    /// [`insert_decode_negative`], the only write path.
    pub(crate) thumb_decode_failed: std::collections::HashSet<(u64, u64)>,
    /// The same negative for staged profile picture bytes,
    /// keyed by (JID, byte fingerprint). Bounded like
    /// `thumb_decode_failed`.
    pub(crate) avatar_decode_failed: std::collections::HashSet<(String, u64)>,
    /// Video byte fetches in flight or failed, per app message
    /// ID. Absence means no fetch has been requested yet. A
    /// landed fetch removes the entry and records the source in
    /// `video_files` (regular videos) or `video_bytes`
    /// (view-once videos) instead.
    pub(crate) video_fetch: std::collections::HashMap<u64, PhotoFetchState>,
    /// Video poster fetches in flight or failed, per app
    /// message ID. Absence means no poster fetch has been
    /// requested yet. A landed fetch removes the entry and the
    /// bytes join the session's video thumbnails (and the
    /// archive's thumbnail slot), so the poster is fetched at
    /// most once per message.
    pub(crate) poster_fetch: std::collections::HashMap<u64, PhotoFetchState>,
    /// Fetched cache files for regular videos, per app message
    /// ID, ready to hand to the player.
    pub(crate) video_files: std::collections::HashMap<u64, String>,
    /// Fetched bytes for view-once videos, per app message ID.
    /// Memory only: view-once bytes are never written to disk.
    pub(crate) video_bytes: std::collections::HashMap<u64, Vec<u8>>,
    /// The video player session for the video open in the
    /// viewer, when one is loaded. The player owns the position:
    /// it is the presentation timestamp of the frame on screen
    /// or the playback clock's target, never a simulated
    /// estimate.
    pub(crate) video_player: Option<crate::video::VideoPlayer>,
    /// The view-once video whose real content (its own
    /// thumbnail or a decoded frame) was actually presented
    /// during the current viewing. Closing the viewer spends
    /// the single view only when this names the viewed message:
    /// a view-once video that never presented anything real has
    /// not been viewed, and its allowance survives.
    pub(crate) video_presented: Option<u64>,
    /// The texture holding the video player's currently
    /// presented frame, updated in place as frames advance.
    pub(crate) video_frame: Option<egui::TextureHandle>,
    /// Which frame `video_frame` currently holds, as (message
    /// ID, presentation timestamp bits): a frame is uploaded
    /// only when this changes.
    pub(crate) video_frame_key: Option<(u64, u64)>,
    /// The live voice recorder, present while a recording runs.
    pub(crate) recorder: Option<crate::recorder::Recorder>,
}
