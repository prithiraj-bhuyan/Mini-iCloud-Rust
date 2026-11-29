use super::FileIndex;
use crate::file_revision::FileRevision;
use crate::revision::{ReplicaId, RevisionId};
use crate::version_vector::VersionVector;

// Keep test records short without hiding how their histories are built.
fn revision(replica: ReplicaId, seq: u64, path: &str, blob_id: &str, context: VersionVector) -> FileRevision {
    FileRevision {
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

    for changed in [different_blob, different_path, different_context] {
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
