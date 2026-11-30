use super::VersionVector;
use crate::revision::RevisionId;

#[test]
fn empty_vector_has_no_known_revisions() {
    let version = VersionVector::new();

    assert_eq!(version.get(1), 0);
    assert!(!version.contains(RevisionId { replica: 1, seq: 1 }));
    assert!(!version.contains(RevisionId { replica: 1, seq: 0 }));
    assert!(version.covers(&VersionVector::new()));
}

#[test]
fn sequences_advance_independently_per_replica() {
    let mut version = VersionVector::new();

    assert_eq!(version.increment(1), 1);
    assert_eq!(version.increment(1), 2);
    assert_eq!(version.increment(2), 1);
    assert_eq!(version.get(1), 2);
    assert_eq!(version.get(2), 1);
    assert_eq!(version.get(3), 0);
}

#[test]
fn merge_preserves_newer_entries_and_adds_missing_origins() {
    // Local knows more from replica 1; the peer knows more from replica 2.
    let mut local = VersionVector::new();
    local.increment(1);
    local.increment(1);
    local.increment(2);

    let mut peer = VersionVector::new();
    peer.increment(1);
    peer.increment(2);
    peer.increment(2);
    peer.increment(3);
    let original_peer = peer.clone();

    local.merge(&peer);

    assert_eq!(local.get(1), 2);
    assert_eq!(local.get(2), 2);
    assert_eq!(local.get(3), 1);
    assert!(local.covers(&peer));
    assert_eq!(peer, original_peer);

    let before_empty_merge = local.clone();
    local.merge(&VersionVector::new());
    assert_eq!(local, before_empty_merge);
}

#[test]
fn increment_continues_after_a_merged_sequence() {
    let mut local = VersionVector::new();
    let mut peer = VersionVector::new();
    peer.increment(1);
    peer.increment(1);

    local.merge(&peer);

    assert_eq!(local.increment(1), 3);
    assert_eq!(peer.get(1), 2);
}

#[test]
fn merge_order_does_not_change_the_result() {
    let mut a = VersionVector::new();
    a.increment(1);
    a.increment(1);

    let mut b = VersionVector::new();
    b.increment(1);
    b.increment(2);

    let mut forward = a.clone();
    forward.merge(&b);
    let mut reverse = b.clone();
    reverse.merge(&a);

    assert_eq!(forward, reverse);
}

#[test]
fn merge_grouping_does_not_change_the_result() {
    let mut a = VersionVector::new();
    a.increment(1);

    let mut b = VersionVector::new();
    b.increment(2);

    let mut c = VersionVector::new();
    c.increment(1);
    c.increment(1);
    c.increment(3);

    // Left: (A merge B) merge C. Right: A merge (B merge C).
    let mut left = a.clone();
    left.merge(&b);
    left.merge(&c);

    let mut combined_bc = b.clone();
    combined_bc.merge(&c);
    let mut right = a.clone();
    right.merge(&combined_bc);

    assert_eq!(left, right);
}

#[test]
fn duplicate_merges_do_not_change_the_result() {
    let mut local = VersionVector::new();
    local.increment(1);
    let original = local.clone();

    local.merge(&original);
    assert_eq!(local, original);

    let mut peer = VersionVector::new();
    peer.increment(2);
    local.merge(&peer);
    let after_first_delivery = local.clone();
    local.merge(&peer);

    assert_eq!(local, after_first_delivery);
}

#[test]
fn contains_checks_both_origin_and_sequence() {
    let mut version = VersionVector::new();
    version.increment(1);
    version.increment(1);
    version.increment(1);
    version.increment(2);

    assert!(version.contains(RevisionId { replica: 1, seq: 1 }));
    assert!(version.contains(RevisionId { replica: 1, seq: 3 }));
    assert!(!version.contains(RevisionId { replica: 1, seq: 4 }));
    assert!(version.contains(RevisionId { replica: 2, seq: 1 }));
    assert!(!version.contains(RevisionId { replica: 2, seq: 2 }));
    assert!(!version.contains(RevisionId { replica: 3, seq: 1 }));
    assert!(!version.contains(RevisionId { replica: 1, seq: 0 }));
}

#[test]
fn covers_distinguishes_equal_later_and_concurrent_histories() {
    let empty = VersionVector::new();
    let mut a = VersionVector::new();
    a.increment(1);
    let equal = a.clone();

    assert!(a.covers(&empty));
    assert!(!empty.covers(&a));
    assert!(a.covers(&equal));
    assert!(equal.covers(&a));

    let mut later = a.clone();
    later.increment(2);
    assert!(later.covers(&a));
    assert!(!a.covers(&later));

    let mut independent = VersionVector::new();
    independent.increment(2);
    assert!(!a.covers(&independent));
    assert!(!independent.covers(&a));

    let mut combined = a.clone();
    combined.merge(&independent);
    assert!(combined.covers(&a));
    assert!(combined.covers(&independent));
}

#[test]
#[should_panic(expected = "revision sequence exhausted")]
fn exhausted_sequence_is_rejected_instead_of_wrapping() {
    let mut version = VersionVector::new();
    // Set the boundary directly so the test does not need billions of increments.
    version.entries.insert(1, u64::MAX);

    version.increment(1);
}

#[test]
fn entries_returns_an_owned_snapshot_in_replica_order() {
    let mut version = VersionVector::new();
    assert!(version.entries().is_empty());
    version.increment(2);
    version.increment(1);
    version.increment(1);

    let mut snapshot = version.entries();
    assert_eq!(snapshot, vec![(1, 2), (2, 1)]);

    snapshot.clear();
    assert_eq!(version.get(1), 2);
    assert_eq!(version.get(2), 1);
    assert_eq!(version.entries(), vec![(1, 2), (2, 1)]);
}

#[test]
fn rebuilding_entries_keeps_largest_sequences_and_omits_zeros() {
    let version = VersionVector::from_entries(&[(2, 1), (1, 5), (1, 3), (3, 0)]);

    assert_eq!(version.entries(), vec![(1, 5), (2, 1)]);
    assert_eq!(VersionVector::from_entries(&[]), VersionVector::new());
}

#[test]
fn entries_round_trip_without_losing_large_sequences() {
    let mut original = VersionVector::new();
    original.increment(2);
    original.entries.insert(1, u64::MAX);

    let restored = VersionVector::from_entries(&original.entries());

    assert_eq!(restored, original);
    assert!(restored.contains(RevisionId {
        replica: 1,
        seq: u64::MAX
    }));
}
