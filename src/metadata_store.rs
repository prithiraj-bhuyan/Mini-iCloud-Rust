use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::file_revision::FileRevision;
use crate::revision::{ReplicaId, RevisionId};
use crate::version_vector::VersionVector;

/// Owns the database connection for persistent revision metadata.
pub struct MetadataStore {
    connection: Connection,
}

impl MetadataStore {
    /// Open the database and create missing tables without clearing existing records.
    /// The parent directory must already exist.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;

        let transaction = connection.transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS revisions (
                replica INTEGER NOT NULL,
                seq TEXT NOT NULL,
                path TEXT NOT NULL,
                blob_id TEXT NOT NULL,
                is_deleted INTEGER NOT NULL DEFAULT 0 CHECK (is_deleted IN (0, 1)),
                PRIMARY KEY (replica, seq)
            );

            CREATE TABLE IF NOT EXISTS revision_context (
                revision_replica INTEGER NOT NULL,
                revision_seq TEXT NOT NULL,
                known_replica INTEGER NOT NULL,
                known_seq TEXT NOT NULL,
                PRIMARY KEY (revision_replica, revision_seq, known_replica),
                FOREIGN KEY (revision_replica, revision_seq)
                    REFERENCES revisions (replica, seq)
            );

            CREATE TABLE IF NOT EXISTS local_replica (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                replica INTEGER NOT NULL,
                last_seq TEXT NOT NULL
            );",
        )?;
        // Older databases have no deletion column. Existing records remain live files.
        let mut has_deletion_column = false;
        {
            let mut statement = transaction.prepare("PRAGMA table_info(revisions)")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(1)?;
                if name == "is_deleted" {
                    has_deletion_column = true;
                }
            }
        }
        if !has_deletion_column {
            transaction.execute_batch(
                "ALTER TABLE revisions ADD COLUMN is_deleted
                 INTEGER NOT NULL DEFAULT 0 CHECK (is_deleted IN (0, 1));",
            )?;
        }
        transaction.commit()?;

        Ok(Self { connection })
    }

    /// Return the saved owner and sequence, initializing them only if absent.
    /// initial_replica is used only on first setup; an existing owner is preserved.
    pub fn initialize_replica(
        &mut self,
        initial_replica: ReplicaId,
    ) -> rusqlite::Result<(ReplicaId, u64)> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let saved = transaction
            .query_row(
                "SELECT replica, last_seq FROM local_replica WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, Self::read_sequence(row, 1)?)),
            )
            .optional()?;

        if let Some(state) = saved {
            transaction.commit()?;
            return Ok(state);
        }

        // Existing demo revisions must not have their IDs allocated again.
        let mut last_seq = 0;
        {
            let mut statement =
                transaction.prepare("SELECT seq FROM revisions WHERE replica = ?1")?;
            let mut rows = statement.query([initial_replica])?;
            while let Some(row) = rows.next()? {
                let seq = Self::read_sequence(row, 0)?;
                if seq > last_seq {
                    last_seq = seq;
                }
            }
        }

        transaction.execute(
            "INSERT INTO local_replica (singleton, replica, last_seq)
             VALUES (1, ?1, ?2)",
            params![initial_replica, last_seq.to_string()],
        )?;
        transaction.commit()?;
        Ok((initial_replica, last_seq))
    }

    /// Save a local revision and advance its counter together. Store its blob first.
    /// The caller supplies an accurate known history; initialize the owner before use.
    pub fn commit_local_revision(
        &mut self,
        path: String,
        blob_id: String,
        context: VersionVector,
    ) -> Result<FileRevision, String> {
        self.commit_local_change(path, blob_id, context, false)
    }

    /// Commit a tombstone while retaining the prior file's blob reference.
    pub fn commit_local_deletion(
        &mut self,
        path: String,
        blob_id: String,
        context: VersionVector,
    ) -> Result<FileRevision, String> {
        self.commit_local_change(path, blob_id, context, true)
    }

    fn commit_local_change(
        &mut self,
        path: String,
        blob_id: String,
        context: VersionVector,
        is_deleted: bool,
    ) -> Result<FileRevision, String> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| error.to_string())?;
        let (replica, last_seq): (ReplicaId, u64) = transaction
            .query_row(
                "SELECT replica, last_seq FROM local_replica WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, Self::read_sequence(row, 1)?)),
            )
            .map_err(|error| error.to_string())?;

        if context.get(replica) != last_seq {
            return Err(String::from(
                "local revision context does not match the saved sequence",
            ));
        }
        let next_seq = match last_seq.checked_add(1) {
            Some(seq) => seq,
            None => return Err(String::from("revision sequence exhausted")),
        };
        let revision = FileRevision {
            is_deleted,
            id: RevisionId {
                replica,
                seq: next_seq,
            },
            path,
            blob_id,
            context,
        };

        Self::insert_revision_rows(&transaction, &revision).map_err(|error| error.to_string())?;
        transaction
            .execute(
                "UPDATE local_replica SET last_seq = ?1 WHERE singleton = 1",
                [next_seq.to_string()],
            )
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(revision)
    }

    /// Import a validated batch and recover the owner's counter atomically.
    pub fn commit_import(
        &mut self,
        revisions: &[FileRevision],
        owner: ReplicaId,
        previous_seq: u64,
        resulting_seq: u64,
    ) -> Result<(), String> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| error.to_string())?;
        let saved: (ReplicaId, u64) = transaction
            .query_row(
                "SELECT replica, last_seq FROM local_replica WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, Self::read_sequence(row, 1)?)),
            )
            .map_err(|error| error.to_string())?;
        if saved != (owner, previous_seq) || resulting_seq < previous_seq {
            return Err(String::from(
                "local state changed before import; reopen the store",
            ));
        }
        for revision in revisions {
            Self::insert_revision_rows(&transaction, revision)
                .map_err(|error| error.to_string())?;
        }
        transaction
            .execute(
                "UPDATE local_replica SET last_seq = ?1 WHERE singleton = 1",
                [resulting_seq.to_string()],
            )
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())
    }

    /// Insert fixtures without advancing the local edit counter.
    #[cfg(test)]
    pub fn insert_revision(&mut self, revision: &FileRevision) -> rusqlite::Result<()> {
        let transaction = self.connection.transaction()?;
        Self::insert_revision_rows(&transaction, revision)?;
        transaction.commit()?;
        Ok(())
    }

    /// Share the row inserts while letting the caller own the transaction.
    fn insert_revision_rows(
        transaction: &Transaction<'_>,
        revision: &FileRevision,
    ) -> rusqlite::Result<()> {
        let seq = revision.id.seq.to_string();
        transaction.execute(
            "INSERT INTO revisions (replica, seq, path, blob_id, is_deleted)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                revision.id.replica,
                seq,
                revision.path,
                revision.blob_id,
                revision.is_deleted
            ],
        )?;

        for (known_replica, known_seq) in revision.context.entries() {
            transaction.execute(
                "INSERT INTO revision_context
                 (revision_replica, revision_seq, known_replica, known_seq)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    revision.id.replica,
                    seq,
                    known_replica,
                    known_seq.to_string()
                ],
            )?;
        }
        Ok(())
    }

    /// Load all revision metadata from one consistent database snapshot.
    /// The returned records are not guaranteed to be in causal order.
    pub fn load_revisions(&mut self) -> rusqlite::Result<Vec<FileRevision>> {
        let transaction = self.connection.transaction()?;
        let mut revisions = Vec::new();

        // Finish reading and release the statements before committing the transaction.
        {
            let mut statement = transaction
                .prepare("SELECT replica, seq, path, blob_id, is_deleted FROM revisions")?;
            let mut rows = statement.query([])?;
            let mut context_statement = transaction.prepare(
                "SELECT known_replica, known_seq FROM revision_context
                 WHERE revision_replica = ?1 AND revision_seq = ?2",
            )?;

            while let Some(row) = rows.next()? {
                let replica: u32 = row.get(0)?;
                let seq_text: String = row.get(1)?;
                let seq = Self::read_sequence(row, 1)?;
                let path: String = row.get(2)?;
                let blob_id: String = row.get(3)?;
                let is_deleted: bool = row.get(4)?;
                let mut context_entries = Vec::new();
                let mut context_rows = context_statement.query(params![replica, seq_text])?;

                while let Some(context_row) = context_rows.next()? {
                    let known_replica: u32 = context_row.get(0)?;
                    let known_seq = Self::read_sequence(context_row, 1)?;
                    context_entries.push((known_replica, known_seq));
                }

                revisions.push(FileRevision {
                    is_deleted,
                    id: RevisionId { replica, seq },
                    path,
                    blob_id,
                    context: VersionVector::from_entries(&context_entries),
                });
            }
        }

        transaction.commit()?;
        Ok(revisions)
    }

    /// SQLite stores sequences as text so the full u64 range can be restored.
    fn read_sequence(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<u64> {
        let text: String = row.get(column)?;
        match text.parse::<u64>() {
            Ok(seq) => Ok(seq),
            Err(error) => Err(rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                Box::new(error),
            )),
        }
    }

    /// Count all saved revisions, including older and conflicting versions.
    #[cfg(test)]
    pub fn revision_count(&self) -> rusqlite::Result<i64> {
        self.connection
            .query_row("SELECT COUNT(*) FROM revisions", [], |row| row.get(0))
    }
}

#[cfg(test)]
mod tests;
