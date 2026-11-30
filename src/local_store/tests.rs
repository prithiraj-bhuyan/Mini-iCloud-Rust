use std::fs;
use std::path::Path;

use super::LocalStore;
use crate::blob_store::BlobStore;
use crate::file_revision::FileRevision;
use crate::metadata_store::MetadataStore;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

// Seed storage directly until LocalStore has its own write operation.
fn save_file(root: &Path, id: RevisionId, context: VersionVector, contents: &[u8]) {
    let blobs = BlobStore::new(root.join("blobs")).unwrap();
    let blob_id = blobs.put(contents).unwrap();
    let mut metadata = MetadataStore::open(&root.join("metadata.sqlite")).unwrap();
    metadata.insert_revision(&FileRevision {
        id,
        path: String::from("notes.txt"),
        blob_id,
        context,
    }).unwrap();
}

#[test]
fn empty_store_reports_missing_files_and_preserves_its_owner() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("nested").join("client");
    let store = LocalStore::open(&root, 2).unwrap();
    assert_eq!(store.replica, 2);
    assert_eq!(store.read("notes.txt").unwrap_err(), "file not found: notes.txt");
    drop(store);

    let mut reopened = LocalStore::open(&root, 9).unwrap();
    assert_eq!(reopened.replica, 2);
    assert_eq!(reopened.metadata.initialize_replica(9).unwrap(), (2, 0));
}

#[test]
fn reopened_store_reads_latest_bytes_even_when_older_record_was_saved_last() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let contents = [0, 255, 128, b'\n'];
    save_file(
        root, RevisionId { replica: 1, seq: 2 },
        VersionVector::from_entries(&[(1, 1)]), &contents,
    );
    save_file(
        root, RevisionId { replica: 1, seq: 1 },
        VersionVector::new(), b"old notes",
    );

    let store = LocalStore::open(root, 1).unwrap();
    assert_eq!(store.read("notes.txt").unwrap(), contents.to_vec());
    drop(store);
    let reopened = LocalStore::open(root, 1).unwrap();
    assert_eq!(reopened.read("notes.txt").unwrap(), contents.to_vec());
}

#[test]
fn concurrent_versions_return_a_conflict_instead_of_arbitrary_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_file(
        root, RevisionId { replica: 1, seq: 1 }, VersionVector::new(), b"Alice's notes",
    );
    save_file(
        root, RevisionId { replica: 2, seq: 1 }, VersionVector::new(), b"Bob's notes",
    );

    let store = LocalStore::open(root, 1).unwrap();
    assert_eq!(store.index.current_revisions("notes.txt").len(), 2);
    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "file has conflicting revisions: notes.txt",
    );
}

#[test]
fn opening_fails_when_a_referenced_blob_is_missing() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_file(
        root, RevisionId { replica: 1, seq: 1 }, VersionVector::new(), b"notes",
    );
    fs::remove_file(root.join("blobs").join(BlobStore::id_for(b"notes"))).unwrap();

    assert!(LocalStore::open(root, 1).is_err());
}

#[test]
fn blob_damage_is_detected_during_read_and_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_file(
        root, RevisionId { replica: 1, seq: 1 }, VersionVector::new(), b"original notes",
    );
    let store = LocalStore::open(root, 1).unwrap();
    fs::write(
        root.join("blobs").join(BlobStore::id_for(b"original notes")), b"damaged",
    ).unwrap();

    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "stored blob contents do not match its ID",
    );
    drop(store);
    assert!(LocalStore::open(root, 1).is_err());
}
