use std::path::Path;

use rusqlite::{params, Connection};

use crate::file_revision::FileRevision;
use crate::revision::RevisionId;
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
            );",
        )?;
        transaction.commit()?;

        Ok(Self { connection })
    }

    /// Insert an already validated revision and its context together.
    /// An existing revision ID returns an error rather than overwriting history.
    pub fn insert_revision(&mut self, revision: &FileRevision) -> rusqlite::Result<()> {
        let transaction = self.connection.transaction()?;
        let seq = revision.id.seq.to_string();

        transaction.execute(
            "INSERT INTO revisions (replica, seq, path, blob_id)
             VALUES (?1, ?2, ?3, ?4)",
            params![revision.id.replica, seq, revision.path, revision.blob_id],
        )?;

        for (known_replica, known_seq) in revision.context.entries() {
            transaction.execute(
                "INSERT INTO revision_context
                 (revision_replica, revision_seq, known_replica, known_seq)
                 VALUES (?1, ?2, ?3, ?4)",
                params![revision.id.replica, seq, known_replica, known_seq.to_string()],
            )?;
        }

        transaction.commit()?;
        Ok(())
    }

    /// Load all revision metadata from one consistent database snapshot.
    /// The returned records are not guaranteed to be in causal order.
    pub fn load_revisions(&mut self) -> rusqlite::Result<Vec<FileRevision>> {
        let transaction = self.connection.transaction()?;
        let mut revisions = Vec::new();

        // Finish reading and release the statements before committing the transaction.
        {
            let mut statement = transaction.prepare(
                "SELECT replica, seq, path, blob_id FROM revisions",
            )?;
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
                let mut context_entries = Vec::new();
                let mut context_rows = context_statement.query(params![replica, seq_text])?;

                while let Some(context_row) = context_rows.next()? {
                    let known_replica: u32 = context_row.get(0)?;
                    let known_seq = Self::read_sequence(context_row, 1)?;
                    context_entries.push((known_replica, known_seq));
                }

                revisions.push(FileRevision {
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
    pub fn revision_count(&self) -> rusqlite::Result<i64> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM revisions",
            [],
            |row| row.get(0),
        )
    }
}

#[cfg(test)]
mod tests;
