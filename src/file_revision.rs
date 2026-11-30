use serde::{Deserialize, Serialize};

use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

/// Describes one saved version of a file. The file bytes are stored separately.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRevision {
    pub id: RevisionId,
    pub path: String,
    /// Deletes retain the last file's blob reference; bytes are not removed.
    pub blob_id: String,
    pub is_deleted: bool,
    /// History known before this revision was created; excludes its own ID.
    pub context: VersionVector,
}

impl FileRevision {
    /// Replace an earlier revision only if it is for the same path and was known before this edit.
    pub fn supersedes(&self, other: &Self) -> bool {
        self.path == other.path && self.context.contains(other.id)
    }
}

#[cfg(test)]
mod tests;
