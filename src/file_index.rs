use crate::file_revision::FileRevision;
use crate::version_vector::VersionVector;

/// Keeps immutable revision records, including older and conflicting revisions.
#[derive(Clone, Debug)]
pub struct FileIndex {
    revisions: Vec<FileRevision>,
}

impl FileIndex {
    pub fn new() -> Self {
        Self {
            revisions: Vec::new(),
        }
    }

    /// Return true for a new record, false for an identical duplicate, or an error.
    pub fn add_revision(&mut self, revision: FileRevision) -> Result<bool, String> {
        if revision.id.seq == 0 {
            return Err(String::from("revision sequence must start at 1"));
        }
        if revision.context.contains(revision.id) {
            return Err(String::from("revision context must exclude its own ID"));
        }

        for existing in &self.revisions {
            if existing.id == revision.id {
                if existing == &revision {
                    return Ok(false);
                }
                return Err(String::from(
                    "revision ID already belongs to different metadata",
                ));
            }
        }

        self.revisions.push(revision);
        Ok(true)
    }

    /// Borrow revisions for this path that no stored revision supersedes.
    /// Multiple results represent concurrent edits, not a preferred winner.
    pub fn current_revisions(&self, path: &str) -> Vec<&FileRevision> {
        let mut current = Vec::new();

        for candidate in &self.revisions {
            if candidate.path != path {
                continue;
            }

            let mut superseded = false;
            for other in &self.revisions {
                if other.supersedes(candidate) {
                    superseded = true;
                    break;
                }
            }

            if !superseded {
                current.push(candidate);
            }
        }

        current
    }

    /// A live version concurrent with another version needs an explicit choice.
    /// Concurrent deletes all mean the file is absent and are not a visible conflict.
    pub fn has_conflict(&self, path: &str) -> bool {
        let current = self.current_revisions(path);
        if current.len() < 2 {
            return false;
        }
        for revision in current {
            if !revision.is_deleted {
                return true;
            }
        }
        false
    }

    /// Include tombstoned paths for sync and working-folder reconciliation.
    pub fn all_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for revision in &self.revisions {
            paths.push(revision.path.clone());
        }
        paths.sort();
        paths.dedup();
        paths
    }

    /// List live and conflicted paths once; hide paths whose heads are all deletes.
    pub fn paths(&self) -> Vec<String> {
        let paths = self.all_paths();
        let mut visible = Vec::new();
        for path in paths {
            for revision in self.current_revisions(&path) {
                if !revision.is_deleted {
                    visible.push(path);
                    break;
                }
            }
        }
        visible
    }

    /// Seeing a revision also means seeing the history that revision depended on.
    pub fn context_is_closed(&self, context: &VersionVector) -> bool {
        for revision in &self.revisions {
            if context.contains(revision.id) && !context.covers(&revision.context) {
                return false;
            }
        }
        true
    }

    /// Export missing records with each origin and causal dependency in order.
    pub fn changes_since(
        &self,
        known: &VersionVector,
        limit: usize,
    ) -> Result<(Vec<FileRevision>, bool), String> {
        if limit == 0 {
            return Err(String::from("change limit must be positive"));
        }
        let mut pending = Vec::new();
        for revision in &self.revisions {
            if !known.contains(revision.id) {
                if revision.id.seq == 0
                    || revision.context.get(revision.id.replica) != revision.id.seq - 1
                    || !self.context_is_closed(&revision.context)
                {
                    return Err(String::from(
                        "saved revision has an incomplete causal context",
                    ));
                }
                pending.push(revision);
            }
        }
        let mut sent = known.clone();
        let mut changes = Vec::new();
        while !pending.is_empty() && changes.len() < limit {
            let mut ready = None;
            for (position, revision) in pending.iter().enumerate() {
                if revision.id.seq.checked_sub(1) == Some(sent.get(revision.id.replica))
                    && sent.covers(&revision.context)
                {
                    ready = Some(position);
                    break;
                }
            }
            let position = match ready {
                Some(position) => position,
                None => {
                    return Err(String::from(
                        "saved history cannot be exported in causal order",
                    ))
                }
            };
            let revision = pending.remove(position);
            sent.increment(revision.id.replica);
            changes.push(revision.clone());
        }
        Ok((changes, !pending.is_empty()))
    }

    /// Count all stored revisions, not just the current versions of a file.
    pub fn len(&self) -> usize {
        self.revisions.len()
    }
}

#[cfg(test)]
mod tests;
