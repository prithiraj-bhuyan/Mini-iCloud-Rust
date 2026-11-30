use crate::file_revision::FileRevision;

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

    /// List live and conflicted paths once; hide paths whose heads are all deletes.
    pub fn paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for revision in &self.revisions {
            paths.push(revision.path.clone());
        }
        paths.sort();
        paths.dedup();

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

    /// Count all stored revisions, not just the current versions of a file.
    pub fn len(&self) -> usize {
        self.revisions.len()
    }
}

#[cfg(test)]
mod tests;
