use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

use crate::revision::{ReplicaId, RevisionId};

/// Records a contiguous prefix of known revisions for each replica.
/// For example, {1: 3} means revisions (1, 1), (1, 2), and (1, 3) are known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<(ReplicaId, u64)>", into = "Vec<(ReplicaId, u64)>")]
pub struct VersionVector {
    entries: BTreeMap<ReplicaId, u64>,
}

impl VersionVector {
    /// Start with no known revisions.
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Rebuild known prefixes from saved entries. Reverses what entries does.
    pub fn from_entries(entries: &[(ReplicaId, u64)]) -> Self {
        let mut version = Self::new();
        for &(replica, seq) in entries {
            if seq > version.get(replica) {
                version.entries.insert(replica, seq);
            }
        }
        version
    }

    /// Advance this replica's sequence and return the new number.
    pub fn increment(&mut self, replica: ReplicaId) -> u64 {
        let current_seq = self.get(replica);
        let next_seq = current_seq
            .checked_add(1)
            .expect("revision sequence exhausted");
        self.entries.insert(replica, next_seq);
        next_seq
    }

    /// Combine known prefixes without moving any replica's sequence backward.
    pub fn merge(&mut self, other: &Self) {
        for (replica, seq) in &other.entries {
            let current_seq = self.get(*replica);
            if *seq > current_seq {
                self.entries.insert(*replica, *seq);
            }
        }
    }

    /// Check whether this vector covers a revision. Sequence zero is not a valid revision.
    pub fn contains(&self, revision: RevisionId) -> bool {
        revision.seq > 0 && revision.seq <= self.get(revision.replica)
    }

    /// Return true if every revision known by other is also known by this vector.
    pub fn covers(&self, other: &Self) -> bool {
        for (replica, seq) in &other.entries {
            if self.get(*replica) < *seq {
                return false;
            }
        }
        true
    }

    /// Copy the nonzero entries in replica-ID order without exposing the private map.
    pub fn entries(&self) -> Vec<(ReplicaId, u64)> {
        let mut result = Vec::new();
        for (replica, seq) in &self.entries {
            result.push((*replica, *seq));
        }
        result
    }

    /// Return the last known sequence, or zero if this replica has no entry.
    pub fn get(&self, replica: ReplicaId) -> u64 {
        match self.entries.get(&replica) {
            Some(seq) => *seq,
            None => 0,
        }
    }
}

// Send pairs instead of JSON object keys, which turn numeric IDs into strings.
impl From<VersionVector> for Vec<(ReplicaId, u64)> {
    fn from(version: VersionVector) -> Self {
        version.entries()
    }
}

impl From<Vec<(ReplicaId, u64)>> for VersionVector {
    fn from(entries: Vec<(ReplicaId, u64)>) -> Self {
        Self::from_entries(&entries)
    }
}

#[cfg(test)]
mod tests;
