use super::FileRevision;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

#[test]
fn later_edit_by_same_client_supersedes_the_earlier_revision() {
    let earlier = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("first-blob"),
        context: VersionVector::new(),
    };
    let mut context = VersionVector::new();
    context.increment(1);
    let later = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 2 },
        path: String::from("notes.txt"),
        blob_id: String::from("second-blob"),
        context,
    };

    assert!(later.supersedes(&earlier));
    assert!(!earlier.supersedes(&later));
}

#[test]
fn another_client_can_supersede_a_revision_it_has_seen() {
    let earlier = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("first-blob"),
        context: VersionVector::new(),
    };
    let mut context = VersionVector::new();
    context.increment(1);
    let later = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("second-blob"),
        context,
    };

    assert!(later.supersedes(&earlier));
    assert!(!earlier.supersedes(&later));
}

#[test]
fn independent_edits_do_not_supersede_each_other() {
    // Both clients have seen revision (1, 1), then edit without syncing.
    let mut shared_history = VersionVector::new();
    shared_history.increment(1);
    let a = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 2 },
        path: String::from("notes.txt"),
        blob_id: String::from("alice-blob"),
        context: shared_history.clone(),
    };
    let b = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("bob-blob"),
        context: shared_history,
    };

    assert!(!a.supersedes(&b));
    assert!(!b.supersedes(&a));
}

#[test]
fn knowledge_of_another_file_does_not_replace_it() {
    let notes = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("notes-blob"),
        context: VersionVector::new(),
    };
    let mut context = VersionVector::new();
    context.increment(1);
    let photo = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("photo.jpg"),
        blob_id: String::from("photo-blob"),
        context,
    };

    assert!(photo.context.contains(notes.id));
    assert!(!photo.supersedes(&notes));
    assert!(!notes.supersedes(&photo));
}

#[test]
fn a_revision_does_not_supersede_its_duplicate() {
    let revision = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("first-blob"),
        context: VersionVector::new(),
    };
    let duplicate = revision.clone();

    assert!(!revision.supersedes(&duplicate));
    assert!(!duplicate.supersedes(&revision));
}

#[test]
fn an_edit_that_has_seen_both_conflicting_revisions_can_replace_both() {
    let a = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("alice-blob"),
        context: VersionVector::new(),
    };
    let b = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("bob-blob"),
        context: VersionVector::new(),
    };
    let mut context = VersionVector::new();
    context.increment(1);
    context.increment(2);
    let resolved = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 3, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: String::from("resolved-blob"),
        context,
    };

    assert!(!a.supersedes(&b));
    assert!(!b.supersedes(&a));
    assert!(resolved.supersedes(&a));
    assert!(resolved.supersedes(&b));
    assert!(!a.supersedes(&resolved));
    assert!(!b.supersedes(&resolved));
}
