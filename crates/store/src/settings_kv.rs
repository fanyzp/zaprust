//! Key-value settings persisted in the archive's
//! `store_meta` table.

use super::*;

impl Store {
    /// The persisted blocked-chat set (chat ids), or `None` when
    /// no set has ever been stored in this archive. The
    /// distinction matters to the caller: a stored empty set is
    /// the server's word that nothing is blocked, while `None`
    /// means the archive has nothing to say and a legacy copy
    /// elsewhere (the legacy settings file) may still need
    /// migrating in. See [`BLOCKED_CHATS_KEY`] for why the set
    /// lives here and not in the settings file.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value that
    /// is not the JSON array [`Store::set_blocked_chats`] wrote.
    pub fn blocked_chats(&self) -> Result<Option<Vec<u64>>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = ?1",
                params![BLOCKED_CHATS_KEY],
                |row| row.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let ids: Vec<u64> = serde_json::from_str(&raw).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        Ok(Some(ids))
    }

    /// Replaces the persisted blocked-chat set. Called whenever
    /// the set changes locally and whenever the server's
    /// connect-time blocklist is adopted, so the stored copy
    /// always mirrors the last known truth.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_blocked_chats(&self, ids: &[u64]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&ids).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![BLOCKED_CHATS_KEY, raw],
        )?;
        Ok(())
    }

    /// Reads one raw `store_meta` value: the string under
    /// `key`, or `None` when the key was never written.
    fn meta_raw(&self, key: &str) -> Result<Option<String>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM store_meta WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        Ok(raw)
    }

    /// Writes one raw `store_meta` value, replacing what the
    /// key held.
    pub(crate) fn set_meta_raw(&self, key: &str, raw: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, raw],
        )?;
        Ok(())
    }

    /// Reads one string-set value from `store_meta`: the JSON
    /// array under `key`, or an empty vec when the key was
    /// never written. Shared by the synced sticker favorites,
    /// whose callers have no use for the never-written
    /// distinction the blocked set's reader preserves.
    fn meta_string_set(&self, key: &str) -> Result<Vec<String>, StoreError> {
        let Some(raw) = self.meta_raw(key)? else {
            return Ok(Vec::new());
        };
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
    }

    /// Writes one string-set value to `store_meta`, replacing
    /// what the key held.
    fn set_meta_string_set(&self, key: &str, values: &[String]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&values).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.set_meta_raw(key, &raw)
    }

    /// The persisted synced sticker favorites: the filehashes
    /// the app-state sync marks favorite, in stored order.
    /// Empty when no set has ever been stored.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value
    /// that is not the JSON array the setter wrote.
    pub fn sticker_favorites(&self) -> Result<Vec<String>, StoreError> {
        self.meta_string_set(STICKER_FAVORITES_KEY)
    }

    /// Replaces the persisted synced sticker favorites.
    /// Called on every sync-driven change, so the stored copy
    /// always mirrors the last known set.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_sticker_favorites(&self, filehashes: &[String]) -> Result<(), StoreError> {
        self.set_meta_string_set(STICKER_FAVORITES_KEY, filehashes)
    }

    /// The persisted synced recent-sticker removals, as
    /// (filehash, cutoff) pairs: a removal suppresses the
    /// filehash's archived sticker occurrences at or before
    /// its cutoff, and a later occurrence revives the sticker.
    /// A value written before cutoffs
    /// existed is a plain array of filehashes; those entries
    /// read back with a `None` cutoff, for the caller to
    /// resolve against the archive scan. Empty when none have
    /// ever been stored.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures or a stored value
    /// that is neither the pair array the setter wrote nor
    /// the legacy string array.
    pub fn recent_sticker_removal_cutoffs(&self) -> Result<Vec<(String, Option<i64>)>, StoreError> {
        let Some(raw) = self.meta_raw(RECENT_STICKER_REMOVALS_KEY)? else {
            return Ok(Vec::new());
        };
        let invalid = |what: &str| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_owned()),
            )))
        };
        let value: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let array =
            value.as_array().ok_or_else(|| invalid("the removals value is not an array"))?;
        let mut out = Vec::new();
        for entry in array {
            match entry {
                serde_json::Value::String(hash) => out.push((hash.clone(), None)),
                serde_json::Value::Array(pair) if pair.len() == 2 => {
                    let hash = pair[0]
                        .as_str()
                        .ok_or_else(|| invalid("a removal pair without a filehash"))?;
                    let cutoff = pair[1]
                        .as_i64()
                        .ok_or_else(|| invalid("a removal pair without a cutoff"))?;
                    out.push((hash.to_owned(), Some(cutoff)));
                }
                _ => return Err(invalid("a removal entry of no known shape")),
            }
        }
        Ok(out)
    }

    /// Replaces the persisted synced recent-sticker removals
    /// with the (filehash, cutoff) pairs given.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures.
    pub fn set_recent_sticker_removal_cutoffs(
        &self,
        removals: &[(String, i64)],
    ) -> Result<(), StoreError> {
        let raw = serde_json::to_string(&removals).map_err(|e| {
            StoreError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        self.set_meta_raw(RECENT_STICKER_REMOVALS_KEY, &raw)
    }
}
