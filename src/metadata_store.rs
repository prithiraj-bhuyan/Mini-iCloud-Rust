use std::path::Path;

use rusqlite::Connection;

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

    /// Count all saved revisions, including older and conflicting versions.
    pub fn revision_count(&self) -> rusqlite::Result<i64> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM revisions",
            [],
            |row| row.get(0),
        )
    }
}
