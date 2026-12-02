//! Media-adjacent stored rows: profile pictures and the
//! sticker references derived from archived messages.

use super::*;

impl Store {
    /// Stores one identity's profile picture row: the bytes
    /// when the identity has a picture, or `None` bytes for the
    /// negative (no picture, or privacy refused). `fetched_at`
    /// is unix seconds; the app ages negatives out and refetches
    /// them, while positives live until a picture-change event
    /// drops the row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn put_avatar(
        &self,
        jid: &str,
        picture_id: Option<&str>,
        bytes: Option<&[u8]>,
        fetched_at: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO avatars (jid, picture_id, bytes, fetched_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(jid) DO UPDATE SET picture_id = excluded.picture_id,
                bytes = excluded.bytes, fetched_at = excluded.fetched_at",
            params![jid, picture_id, bytes, fetched_at],
        )?;
        Ok(())
    }

    /// One identity's stored profile picture row, if any:
    /// `(picture_id, bytes, fetched_at)`. Bytes are `None` on a
    /// negative row.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn avatar(&self, jid: &str) -> Result<Option<AvatarRow>, StoreError> {
        use rusqlite::OptionalExtension;
        let row = self
            .conn
            .query_row(
                "SELECT picture_id, bytes, fetched_at FROM avatars WHERE jid = ?1",
                params![jid],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Every stored profile picture row, for the app's launch
    /// seeding of its avatar cache.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn avatars(&self) -> Result<Vec<AvatarListing>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT jid, picture_id, bytes, fetched_at FROM avatars")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<Vec<u8>>>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Drops one identity's stored profile picture (a
    /// picture-change event made it stale).
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn delete_avatar(&self, jid: &str) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM avatars WHERE jid = ?1", params![jid])?;
        Ok(())
    }

    /// Every distinct sticker the archive holds a download
    /// reference for, as `(filehash, reference, timestamp)`
    /// rows, newest first: the resolution table behind the
    /// picker's synced Favorites and Recents sections, which
    /// know stickers by filehash while the archive records
    /// references per message. A sticker received more than
    /// once appears once, under its newest message's
    /// reference. Rows whose payload does not parse are
    /// skipped: this scan is a derived index over rows whose
    /// own read paths report corruption loudly, and one bad
    /// row must not empty the index.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn sticker_refs_by_filehash(
        &self,
    ) -> Result<Vec<(String, backend::StickerRef, i64)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT data, timestamp FROM messages \
             WHERE data LIKE '%\"sticker_ref\"%' ORDER BY timestamp DESC",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?)))?;
        let mut out: Vec<(String, backend::StickerRef, i64)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            let (data_text, timestamp) = row?;
            let Some(data_text) = data_text else { continue };
            let Ok(data) = serde_json::from_str::<MessageData>(&data_text) else { continue };
            let Some(reference) = data.sticker_ref else { continue };
            let filehash = core::model::sticker_filehash(&reference.file_sha256);
            if seen.insert(filehash.clone()) {
                out.push((filehash, reference, timestamp));
            }
        }
        Ok(out)
    }
}
