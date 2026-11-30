use std::path::Path;

use crate::blob_store::BlobStore;
use crate::file_index::FileIndex;
use crate::metadata_store::MetadataStore;
use crate::revision::ReplicaId;

/// Owns the storage components used by local file operations.
pub struct LocalStore {
    blobs: BlobStore,
    metadata: MetadataStore,
    index: FileIndex,
    replica: ReplicaId,
}

impl LocalStore {
    /// Open storage, verify saved blobs, and rebuild the revision index.
    /// initial_replica is used only if the database has no saved owner.
    pub fn open(root: &Path, initial_replica: ReplicaId) -> Result<Self, String> {
        let blobs = BlobStore::new(root.join("blobs"))
            .map_err(|error| error.to_string())?;
        let mut metadata = MetadataStore::open(&root.join("metadata.sqlite"))
            .map_err(|error| error.to_string())?;
        let revisions = metadata.load_revisions()
            .map_err(|error| error.to_string())?;
        let mut index = FileIndex::new();

        for revision in revisions {
            blobs.get(&revision.blob_id).map_err(|error| error.to_string())?;
            index.add_revision(revision)?;
        }

        let (replica, _) = metadata.initialize_replica(initial_replica)
            .map_err(|error| error.to_string())?;
        Ok(Self { blobs, metadata, index, replica })
    }

    /// Read a file only when it has one current version.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let current = self.index.current_revisions(path);
        if current.is_empty() {
            return Err(format!("file not found: {}", path));
        }
        if current.len() > 1 {
            return Err(format!("file has conflicting revisions: {}", path));
        }

        let revision = current[0];
        self.blobs.get(&revision.blob_id).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
