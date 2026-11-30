use super::FileIndex;
use crate::file_revision::FileRevision;
use crate::revision::{ReplicaId, RevisionId};
use crate::version_vector::VersionVector;

// Keep test records short without hiding how their histories are built.
fn revision(
    replica: ReplicaId,
    seq: u64,
    path: &str,
    blob_id: &str,
    context: VersionVector,
) -> FileRevision {
    FileRevision {
        is_deleted: false,
        id: RevisionId { replica, seq },
        path: String::from(path),
        blob_id: String::from(blob_id),
        context,
    }
}

// Compare the same set of revision IDs even when arrival order differs.
fn current_ids(index: &FileIndex, path: &str) -> Vec<(ReplicaId, u64)> {
    let mut ids = Vec::new();
    for current in index.current_revisions(path) {
        ids.push((current.id.replica, current.id.seq));
    }
    ids.sort();
    ids
}

#[test]
fn empty_index_has_no_current_revisions() {
    let index = FileIndex::new();

    assert_eq!(index.len(), 0);
    assert!(index.current_revisions("notes.txt").is_empty());
}

#[test]
fn duplicate_delivery_keeps_one_record() {
    let mut index = FileIndex::new();
    let first = revision(1, 1, "notes.txt", "blob-a", VersionVector::new());

    assert_eq!(index.add_revision(first.clone()), Ok(true));
    assert_eq!(index.add_revision(first.clone()), Ok(false));
    assert_eq!(index.len(), 1);
    assert_eq!(current_ids(&index, "notes.txt"), vec![(1, 1)]);
    assert_eq!(index.current_revisions("notes.txt")[0], &first);
}

#[test]
fn reused_id_with_changed_metadata_is_rejected_without_changing_history() {
    let mut index = FileIndex::new();
    let first = revision(1, 1, "notes.txt", "blob-a", VersionVector::new());
    index.add_revision(first.clone()).unwrap();

    let mut different_blob = first.clone();
    different_blob.blob_id = String::from("blob-b");
    let mut different_path = first.clone();
    different_path.path = String::from("photo.jpg");
    let mut different_context = first.clone();
    different_context.context.increment(2);

    let mut different_deletion = first.clone();
    different_deletion.is_deleted = true;
    for changed in [
        different_blob,
        different_path,
        different_context,
        different_deletion,
    ] {
        assert!(index.add_revision(changed).is_err());
        assert_eq!(index.len(), 1);
        assert_eq!(index.current_revisions("notes.txt")[0], &first);
        assert!(index.current_revisions("photo.jpg").is_empty());
    }
}

#[test]
fn invalid_sequence_and_self_including_context_are_rejected() {
    let mut index = FileIndex::new();
    let zero_sequence = revision(1, 0, "notes.txt", "blob-a", VersionVector::new());
    assert!(index.add_revision(zero_sequence).is_err());
    assert_eq!(index.len(), 0);

    let mut invalid_context = VersionVector::new();
    invalid_context.increment(1);
    let self_including = revision(1, 1, "notes.txt", "blob-b", invalid_context);
    assert!(index.add_revision(self_including).is_err());
    assert_eq!(index.len(), 0);
    assert!(index.current_revisions("notes.txt").is_empty());
}

#[test]
fn old_revision_does_not_become_current_when_it_arrives_last() {
    let first = revision(1, 1, "notes.txt", "blob-a", VersionVector::new());
    let mut context = VersionVector::new();
    context.increment(1);
    let later = revision(1, 2, "notes.txt", "blob-b", context);

    let mut forward = FileIndex::new();
    forward.add_revision(first.clone()).unwrap();
    forward.add_revision(later.clone()).unwrap();

    let mut reverse = FileIndex::new();
    reverse.add_revision(later).unwrap();
    reverse.add_revision(first).unwrap();

    assert_eq!(current_ids(&forward, "notes.txt"), vec![(1, 2)]);
    assert_eq!(current_ids(&reverse, "notes.txt"), vec![(1, 2)]);
    assert_eq!(forward.len(), 2);
    assert_eq!(reverse.len(), 2);
}

#[test]
fn concurrent_edits_remain_current_in_either_arrival_order() {
    let a = revision(1, 1, "notes.txt", "alice-blob", VersionVector::new());
    let b = revision(2, 1, "notes.txt", "bob-blob", VersionVector::new());

    let mut forward = FileIndex::new();
    forward.add_revision(a.clone()).unwrap();
    forward.add_revision(b.clone()).unwrap();

    let mut reverse = FileIndex::new();
    reverse.add_revision(b).unwrap();
    reverse.add_revision(a).unwrap();

    assert_eq!(current_ids(&forward, "notes.txt"), vec![(1, 1), (2, 1)]);
    assert_eq!(current_ids(&reverse, "notes.txt"), vec![(1, 1), (2, 1)]);
}

#[test]
fn resolution_replaces_both_conflicts_even_if_they_arrive_later() {
    let a = revision(1, 1, "notes.txt", "alice-blob", VersionVector::new());
    let b = revision(2, 1, "notes.txt", "bob-blob", VersionVector::new());
    let mut context = VersionVector::new();
    context.increment(1);
    context.increment(2);
    let resolved = revision(3, 1, "notes.txt", "resolved-blob", context);

    let mut normal_order = FileIndex::new();
    normal_order.add_revision(a.clone()).unwrap();
    normal_order.add_revision(b.clone()).unwrap();
    normal_order.add_revision(resolved.clone()).unwrap();

    let mut resolution_first = FileIndex::new();
    resolution_first.add_revision(resolved).unwrap();
    resolution_first.add_revision(b.clone()).unwrap();
    resolution_first.add_revision(a.clone()).unwrap();

    assert_eq!(current_ids(&normal_order, "notes.txt"), vec![(3, 1)]);
    assert_eq!(current_ids(&resolution_first, "notes.txt"), vec![(3, 1)]);
    assert_eq!(normal_order.len(), 3);
    assert_eq!(resolution_first.len(), 3);

    assert_eq!(normal_order.add_revision(a), Ok(false));
    assert_eq!(normal_order.add_revision(b), Ok(false));
    assert_eq!(current_ids(&normal_order, "notes.txt"), vec![(3, 1)]);
    assert_eq!(normal_order.len(), 3);
}

#[test]
fn current_revision_lookup_keeps_different_paths_separate() {
    let notes = revision(1, 1, "notes.txt", "notes-blob", VersionVector::new());
    let mut context = VersionVector::new();
    context.increment(1);
    let photo = revision(2, 1, "photo.jpg", "photo-blob", context);
    let mut index = FileIndex::new();
    index.add_revision(notes).unwrap();
    index.add_revision(photo).unwrap();

    assert_eq!(current_ids(&index, "notes.txt"), vec![(1, 1)]);
    assert_eq!(current_ids(&index, "photo.jpg"), vec![(2, 1)]);
    assert!(index.current_revisions("missing.txt").is_empty());
    assert_eq!(index.len(), 2);
}

#[test]
fn deletion_hides_a_path_even_if_older_revision_arrives_later() {
    let original = revision(1, 1, "notes.txt", "blob", VersionVector::new());
    let mut deletion = revision(
        1,
        2,
        "notes.txt",
        "blob",
        VersionVector::from_entries(&[(1, 1)]),
    );
    deletion.is_deleted = true;
    let mut index = FileIndex::new();
    index.add_revision(deletion).unwrap();
    index.add_revision(original).unwrap();
    assert!(index.paths().is_empty());
    assert_eq!(current_ids(&index, "notes.txt"), vec![(1, 2)]);
    assert!(!index.has_conflict("notes.txt"));
    assert_eq!(index.len(), 2);
}

#[test]
fn concurrent_delete_and_edit_remain_a_visible_conflict_in_either_order() {
    let original = revision(1, 1, "notes.txt", "old", VersionVector::new());
    let context = VersionVector::from_entries(&[(1, 1)]);
    let mut deletion = revision(1, 2, "notes.txt", "old", context.clone());
    deletion.is_deleted = true;
    let edit = revision(2, 1, "notes.txt", "updated", context);
    for reverse in [false, true] {
        let mut index = FileIndex::new();
        index.add_revision(original.clone()).unwrap();
        if reverse {
            index.add_revision(edit.clone()).unwrap();
            index.add_revision(deletion.clone()).unwrap();
        } else {
            index.add_revision(deletion.clone()).unwrap();
            index.add_revision(edit.clone()).unwrap();
        }
        assert_eq!(index.paths(), vec![String::from("notes.txt")]);
        assert_eq!(current_ids(&index, "notes.txt"), vec![(1, 2), (2, 1)]);
        assert!(index.has_conflict("notes.txt"));
    }
}

#[test]
fn concurrent_deletes_are_hidden_without_a_visible_conflict() {
    let original = revision(1, 1, "notes.txt", "blob", VersionVector::new());
    let context = VersionVector::from_entries(&[(1, 1)]);
    let mut first = revision(1, 2, "notes.txt", "blob", context.clone());
    let mut second = revision(2, 1, "notes.txt", "blob", context);
    first.is_deleted = true;
    second.is_deleted = true;
    let mut index = FileIndex::new();
    index.add_revision(original).unwrap();
    index.add_revision(first).unwrap();
    index.add_revision(second).unwrap();
    assert!(index.paths().is_empty());
    assert!(!index.has_conflict("notes.txt"));
    assert_eq!(index.current_revisions("notes.txt").len(), 2);
}

#[test]
fn a_write_that_observed_deletion_makes_the_path_visible_again() {
    let mut deletion = revision(
        1,
        2,
        "notes.txt",
        "old",
        VersionVector::from_entries(&[(1, 1)]),
    );
    deletion.is_deleted = true;
    let restored = revision(
        1,
        3,
        "notes.txt",
        "restored",
        VersionVector::from_entries(&[(1, 2)]),
    );
    let mut index = FileIndex::new();
    index.add_revision(deletion).unwrap();
    index.add_revision(restored).unwrap();
    assert_eq!(index.paths(), vec![String::from("notes.txt")]);
    assert_eq!(current_ids(&index, "notes.txt"), vec![(1, 3)]);
}

#[test]
fn changes_are_exported_in_causal_order_even_if_storage_order_differs() {
    let first = revision(1, 1, "notes.txt", "a", VersionVector::new());
    let peer = revision(
        2,
        1,
        "notes.txt",
        "b",
        VersionVector::from_entries(&[(1, 1)]),
    );
    let latest = revision(
        1,
        2,
        "notes.txt",
        "c",
        VersionVector::from_entries(&[(1, 1), (2, 1)]),
    );
    let mut index = FileIndex::new();
    index.add_revision(latest.clone()).unwrap();
    index.add_revision(first.clone()).unwrap();
    index.add_revision(peer.clone()).unwrap();
    let (changes, more) = index.changes_since(&VersionVector::new(), 64).unwrap();
    assert_eq!(changes, vec![first, peer, latest]);
    assert!(!more);
}

#[test]
fn change_batches_resume_from_verified_prefixes() {
    let mut index = FileIndex::new();
    for seq in 1..=3 {
        index
            .add_revision(revision(
                1,
                seq,
                "notes.txt",
                "a",
                VersionVector::from_entries(&[(1, seq - 1)]),
            ))
            .unwrap();
    }
    let (first, more) = index.changes_since(&VersionVector::new(), 2).unwrap();
    assert_eq!(first.len(), 2);
    assert!(more);
    let (last, more) = index
        .changes_since(&VersionVector::from_entries(&[(1, 2)]), 2)
        .unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].id.seq, 3);
    assert!(!more);
    assert!(index.changes_since(&VersionVector::new(), 0).is_err());
}
