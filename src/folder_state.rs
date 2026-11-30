use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::revision::RevisionId;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub blob_id: Option<String>,
    pub heads: Vec<RevisionId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub heads: Vec<RevisionId>,
    pub archive: String,
}

pub struct FolderState {
    connection: Connection,
    pub newly_bound: bool,
}

impl FolderState {
    pub fn open(state_root: &Path, working_root: &str, identity: &str) -> Result<Self, String> {
        let mut connection = Connection::open(state_root.join("folder.sqlite"))
            .map_err(|error| error.to_string())?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS binding (singleton INTEGER PRIMARY KEY CHECK(singleton=1), root TEXT NOT NULL, identity TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS files (path TEXT PRIMARY KEY, checkpoint TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS pending (path TEXT PRIMARY KEY, operation TEXT NOT NULL);",
        ).map_err(|error| error.to_string())?;
        let existing: Option<(String, String)> = transaction
            .query_row(
                "SELECT root, identity FROM binding WHERE singleton=1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let newly_bound = existing.is_none();
        match existing {
            Some((root, saved_identity)) if root != working_root || saved_identity != identity => {
                return Err(String::from(
                    "bound working folder was moved or replaced; no deletions inferred",
                ))
            }
            Some(_) => {}
            None => {
                transaction
                    .execute(
                        "INSERT INTO binding VALUES (1, ?1, ?2)",
                        [working_root, identity],
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(Self {
            connection,
            newly_bound,
        })
    }

    pub fn checkpoints(&self) -> Result<BTreeMap<String, Checkpoint>, String> {
        let mut result = BTreeMap::new();
        let mut statement = self
            .connection
            .prepare("SELECT path, checkpoint FROM files")
            .map_err(|error| error.to_string())?;
        let mut rows = statement.query([]).map_err(|error| error.to_string())?;
        while let Some(row) = rows.next().map_err(|error| error.to_string())? {
            let path: String = row.get(0).map_err(|error| error.to_string())?;
            let json: String = row.get(1).map_err(|error| error.to_string())?;
            result.insert(
                path,
                serde_json::from_str(&json).map_err(|error| error.to_string())?,
            );
        }
        Ok(result)
    }

    pub fn operations(&self) -> Result<Vec<Operation>, String> {
        let mut result = Vec::new();
        let mut statement = self
            .connection
            .prepare("SELECT operation FROM pending ORDER BY path")
            .map_err(|error| error.to_string())?;
        let mut rows = statement.query([]).map_err(|error| error.to_string())?;
        while let Some(row) = rows.next().map_err(|error| error.to_string())? {
            let json: String = row.get(0).map_err(|error| error.to_string())?;
            result.push(serde_json::from_str(&json).map_err(|error| error.to_string())?);
        }
        Ok(result)
    }

    pub fn start(&self, operation: &Operation) -> Result<(), String> {
        let json = serde_json::to_string(operation).map_err(|error| error.to_string())?;
        self.connection.execute("INSERT INTO pending VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET operation=excluded.operation", params![operation.path, json])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn complete(&mut self, path: &str, checkpoint: &Checkpoint) -> Result<(), String> {
        let json = serde_json::to_string(checkpoint).map_err(|error| error.to_string())?;
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        transaction.execute("INSERT INTO files VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET checkpoint=excluded.checkpoint", params![path, json])
            .map_err(|error| error.to_string())?;
        transaction
            .execute("DELETE FROM pending WHERE path=?1", [path])
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())
    }
}
