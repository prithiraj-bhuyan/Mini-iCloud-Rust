use serde::{Deserialize, Serialize};

/// Identifies a client that creates revisions.
pub type ReplicaId = u32;

/// Identifies one revision by its origin and that origin's sequence number.
/// Sequence numbers start at 1. A revision keeps its ID when it is synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RevisionId {
    pub replica: ReplicaId,
    pub seq: u64,
}
