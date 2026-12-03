//! The batch message write: many rows under one commit,
//! with a corrupt stored row isolated from the rest of its
//! batch (see `upsert_messages`).

use backend::LiveMessage;

use crate::{Store, StoreError};

impl Store {
    /// Inserts or replaces many message rows in a single
    /// transaction. A history-sync burst can carry thousands
    /// of upserts; paying one commit per row made the burst
    /// the slowest part of linking. Every row lands or none
    /// does, with one exception: a row whose stored payload
    /// no longer decodes is skipped alone, so one corrupt
    /// row cannot hold the rest of the batch hostage.
    ///
    /// # Errors
    /// [`StoreError`] on SQLite failures, and the first
    /// [`StoreError::CorruptData`] met, reported after the
    /// rest of the batch has committed.
    pub fn upsert_messages(&self, msgs: &[(LiveMessage, i64)]) -> Result<(), StoreError> {
        self.note_revision();
        let tx = self.conn.unchecked_transaction()?;
        // Each row writes under its own savepoint: a row
        // whose stored payload does not decode is rolled
        // back alone (its stored bytes stay untouched, per
        // the refusal in write_message), the remaining rows
        // commit, and the first corruption is reported to
        // the caller after the commit. Any other error
        // still aborts the whole batch.
        let mut first_corrupt: Option<StoreError> = None;
        for (msg, flags) in msgs {
            tx.execute_batch("SAVEPOINT upsert_row")?;
            match Self::write_message(&tx, msg, *flags) {
                Ok(()) => tx.execute_batch("RELEASE upsert_row")?,
                Err(e @ StoreError::CorruptData { .. }) => {
                    tx.execute_batch("ROLLBACK TO upsert_row; RELEASE upsert_row")?;
                    if first_corrupt.is_none() {
                        first_corrupt = Some(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        tx.commit()?;
        self.note_write_commit();
        match first_corrupt {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
