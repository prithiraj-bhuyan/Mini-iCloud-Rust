use std::path::Path;

use crate::blob_store::BlobStore;
use crate::file_index::FileIndex;
use crate::file_path;
use crate::file_revision::FileRevision;
use crate::metadata_store::MetadataStore;
use crate::revision::{ReplicaId, RevisionId};
use crate::version_vector::VersionVector;

/// Owns the storage components used by local file operations.
pub struct LocalStore {
    blobs: BlobStore,
    metadata: MetadataStore,
    index: FileIndex,
    replica: ReplicaId,
    known: VersionVector,
}

impl LocalStore {
    /// Open storage, verify saved blobs, and rebuild the revision index.
    /// initial_replica is used only if the database has no saved owner.
    pub fn open(root: &Path, initial_replica: ReplicaId) -> Result<Self, String> {
        let blobs = BlobStore::new(root.join("blobs")).map_err(|error| error.to_string())?;
        let mut metadata = MetadataStore::open(&root.join("metadata.sqlite"))
            .map_err(|error| error.to_string())?;
        let mut revisions = metadata
            .load_revisions()
            .map_err(|error| error.to_string())?;
        revisions.sort_by_key(|revision| (revision.id.replica, revision.id.seq));
        let mut known = VersionVector::new();
        for revision in &revisions {
            let expected = match known.get(revision.id.replica).checked_add(1) {
                Some(seq) => seq,
                None => return Err(String::from("saved revision sequence overflow")),
            };
            if revision.id.seq != expected {
                return Err(format!(
                    "nonconsecutive revision history for replica {}",
                    revision.id.replica,
                ));
            }
            known.increment(revision.id.replica);
        }
        for revision in &revisions {
            if !known.covers(&revision.context) {
                return Err(String::from("revision context refers to missing history"));
            }
        }
        let mut index = FileIndex::new();

        for revision in revisions {
            file_path::validate(&revision.path)?;
            blobs
                .get(&revision.blob_id)
                .map_err(|error| error.to_string())?;
            index.add_revision(revision)?;
        }

        let (replica, last_seq) = metadata
            .initialize_replica(initial_replica)
            .map_err(|error| error.to_string())?;
        if known.get(replica) != last_seq {
            return Err(String::from(
                "local counter does not match saved revision history",
            ));
        }
        Ok(Self {
            blobs,
            metadata,
            index,
            replica,
            known,
        })
    }

    /// Save complete file bytes as a new local revision.
    /// Conflicts require a separate explicit resolution operation.
    pub fn write(&mut self, path: &str, contents: &[u8]) -> Result<FileRevision, String> {
        file_path::validate(path)?;
        if self.index.has_conflict(path) {
            return Err(format!("file has conflicting revisions: {}", path));
        }

        self.save_contents(path, contents)
    }

    /// Delete a single visible version. Conflicts require an explicit resolution.
    pub fn delete(&mut self, path: &str) -> Result<FileRevision, String> {
        file_path::validate(path)?;
        let current = self.index.current_revisions(path);
        let mut live = None;
        for revision in &current {
            if !revision.is_deleted {
                live = Some(*revision);
                break;
            }
        }
        let previous = match live {
            Some(revision) => revision,
            None => return Err(format!("file not found: {}", path)),
        };
        if self.index.has_conflict(path) {
            return Err(format!("file has conflicting revisions: {}", path));
        }
        let blob_id = previous.blob_id.clone();
        self.blobs
            .get(&blob_id)
            .map_err(|error| error.to_string())?;
        self.publish_revision(path, blob_id, true)
    }

    /// Choose a current file or deletion and supersede every known head for the path.
    pub fn resolve(&mut self, path: &str, chosen: RevisionId) -> Result<FileRevision, String> {
        file_path::validate(path)?;
        if !self.index.has_conflict(path) {
            return Err(format!("file has no conflict to resolve: {}", path));
        }
        let mut selected = None;
        for revision in self.index.current_revisions(path) {
            if revision.id == chosen {
                selected = Some(revision.clone());
                break;
            }
        }
        let revision = match selected {
            Some(revision) => revision,
            None => return Err(format!("current file version not found: {}", path)),
        };
        self.blobs
            .get(&revision.blob_id)
            .map_err(|error| error.to_string())?;
        self.publish_revision(path, revision.blob_id, revision.is_deleted)
    }

    fn save_contents(&mut self, path: &str, contents: &[u8]) -> Result<FileRevision, String> {
        let blob_id = self
            .blobs
            .put(contents)
            .map_err(|error| error.to_string())?;
        self.publish_revision(path, blob_id, false)
    }

    /// Commit first, then publish to the live index and version vector.
    fn publish_revision(
        &mut self,
        path: &str,
        blob_id: String,
        is_deleted: bool,
    ) -> Result<FileRevision, String> {
        let revision = if is_deleted {
            self.metadata
                .commit_local_deletion(path.to_string(), blob_id, self.known.clone())?
        } else {
            self.metadata
                .commit_local_revision(path.to_string(), blob_id, self.known.clone())?
        };
        self.index.add_revision(revision.clone())?;
        self.known.increment(self.replica);
        Ok(revision)
    }

    /// List stored file paths, including files that need conflict resolution.
    pub fn list(&self) -> Vec<String> {
        self.index.paths()
    }

    /// Borrow the current versions so callers can inspect IDs and conflicts.
    pub fn current_revisions(&self, path: &str) -> Vec<&FileRevision> {
        self.index.current_revisions(path)
    }

    /// Read a specific current version, including one side of a conflict.
    pub fn read_version(&self, path: &str, id: RevisionId) -> Result<Vec<u8>, String> {
        for revision in self.index.current_revisions(path) {
            if revision.id == id {
                if revision.is_deleted {
                    return Err(format!("file version is deleted: {}", path));
                }
                return self
                    .blobs
                    .get(&revision.blob_id)
                    .map_err(|error| error.to_string());
            }
        }
        Err(format!("current file version not found: {}", path))
    }

    /// Read a file only when it has one current version.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let current = self.index.current_revisions(path);
        let mut has_live_version = false;
        for revision in &current {
            if !revision.is_deleted {
                has_live_version = true;
            }
        }
        if !has_live_version {
            return Err(format!("file not found: {}", path));
        }
        if current.len() > 1 {
            return Err(format!("file has conflicting revisions: {}", path));
        }

        let revision = current[0];
        self.blobs
            .get(&revision.blob_id)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
