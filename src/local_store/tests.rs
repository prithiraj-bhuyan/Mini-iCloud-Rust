use std::fs;
use std::path::Path;

use super::LocalStore;
use crate::blob_store::BlobStore;
use crate::file_revision::FileRevision;
use crate::metadata_store::MetadataStore;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

// Seed remote or deliberately incomplete histories for recovery tests.
fn save_file(root: &Path, id: RevisionId, context: VersionVector, contents: &[u8]) {
    let blobs = BlobStore::new(root.join("blobs")).unwrap();
    let blob_id = blobs.put(contents).unwrap();
    let mut metadata = MetadataStore::open(&root.join("metadata.sqlite")).unwrap();
    metadata
        .insert_revision(&FileRevision {
            is_deleted: false,
            id,
            path: String::from("notes.txt"),
            blob_id,
            context,
        })
        .unwrap();
}

#[test]
fn empty_store_reports_missing_files_and_preserves_its_owner() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("nested").join("client");
    let store = LocalStore::open(&root, 2).unwrap();
    assert_eq!(store.replica, 2);
    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "file not found: notes.txt"
    );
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
        root,
        RevisionId { replica: 1, seq: 2 },
        VersionVector::from_entries(&[(1, 1)]),
        &contents,
    );
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"old notes",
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
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"Alice's notes",
    );
    save_file(
        root,
        RevisionId { replica: 2, seq: 1 },
        VersionVector::new(),
        b"Bob's notes",
    );

    let mut store = LocalStore::open(root, 1).unwrap();
    assert_eq!(store.index.current_revisions("notes.txt").len(), 2);
    let before = store.known.clone();
    assert_eq!(
        store.write("notes.txt", b"replacement").unwrap_err(),
        "file has conflicting revisions: notes.txt",
    );
    assert_eq!(store.known, before);
    assert_eq!(store.index.len(), 2);
    assert_eq!(fs::read_dir(root.join("blobs")).unwrap().count(), 2);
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
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"notes",
    );
    fs::remove_file(root.join("blobs").join(BlobStore::id_for(b"notes"))).unwrap();

    assert!(LocalStore::open(root, 1).is_err());
}

#[test]
fn blob_damage_is_detected_during_read_and_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"original notes",
    );
    let store = LocalStore::open(root, 1).unwrap();
    fs::write(
        root.join("blobs")
            .join(BlobStore::id_for(b"original notes")),
        b"damaged",
    )
    .unwrap();

    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "stored blob contents do not match its ID",
    );
    drop(store);
    assert!(LocalStore::open(root, 1).is_err());
}

#[test]
fn writes_recover_bytes_and_continue_global_sequence_after_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    let binary = [0, 255, 128, b'\n'];
    let first = store.write("notes.txt", &binary).unwrap();
    let second = store.write("empty.txt", b"").unwrap();
    assert_eq!(first.id, RevisionId { replica: 1, seq: 1 });
    assert_eq!(second.id, RevisionId { replica: 1, seq: 2 });
    assert_eq!(second.context.entries(), vec![(1, 1)]);
    drop(store);

    let mut reopened = LocalStore::open(root, 9).unwrap();
    assert_eq!(reopened.replica, 1);
    assert_eq!(reopened.read("notes.txt").unwrap(), binary.to_vec());
    assert!(reopened.read("empty.txt").unwrap().is_empty());
    let third = reopened.write("notes.txt", b"updated notes").unwrap();
    assert_eq!(third.id, RevisionId { replica: 1, seq: 3 });
    assert_eq!(third.context.entries(), vec![(1, 2)]);
    assert!(third.supersedes(&first));
    assert_eq!(reopened.index.current_revisions("notes.txt").len(), 1);
    drop(reopened);

    let restored = LocalStore::open(root, 1).unwrap();
    assert_eq!(restored.read("notes.txt").unwrap(), b"updated notes");
    assert!(restored.read("empty.txt").unwrap().is_empty());
    assert_eq!(restored.index.len(), 3);
    assert_eq!(restored.known.get(1), 3);
}

#[test]
fn failed_metadata_commit_leaves_live_state_unchanged_and_can_be_retried() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    let first = store.write("notes.txt", b"original").unwrap();
    let before = store.known.clone();
    let connection = rusqlite::Connection::open(root.join("metadata.sqlite")).unwrap();
    // A normal trigger also affects writes made through LocalStore's connection.
    connection
        .execute_batch(
            "CREATE TRIGGER fail_store_commit BEFORE UPDATE ON local_replica
         BEGIN
             SELECT RAISE(ABORT, 'test store failure');
         END;",
        )
        .unwrap();

    assert!(store.write("notes.txt", b"updated").is_err());
    assert_eq!(store.known, before);
    assert_eq!(store.read("notes.txt").unwrap(), b"original");
    assert_eq!(store.index.len(), 1);
    assert_eq!(store.metadata.load_revisions().unwrap(), vec![first]);
    assert_eq!(store.metadata.initialize_replica(1).unwrap(), (1, 1));

    connection
        .execute_batch("DROP TRIGGER fail_store_commit;")
        .unwrap();
    let saved = store.write("notes.txt", b"updated").unwrap();
    assert_eq!(saved.id, RevisionId { replica: 1, seq: 2 });
    assert_eq!(store.read("notes.txt").unwrap(), b"updated");
}

#[test]
fn failed_blob_storage_does_not_publish_a_revision_or_advance_history() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    // Put wrong bytes under the ID the incoming write would need.
    fs::write(
        root.join("blobs").join(BlobStore::id_for(b"incoming")),
        b"wrong",
    )
    .unwrap();

    assert!(store.write("notes.txt", b"incoming").is_err());
    assert_eq!(store.index.len(), 0);
    assert_eq!(store.known, VersionVector::new());
    assert!(store.metadata.load_revisions().unwrap().is_empty());
    assert_eq!(store.metadata.initialize_replica(1).unwrap(), (1, 0));
}

#[test]
fn invalid_paths_are_rejected_before_storing_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();

    for path in [
        "",
        "../outside.txt",
        "/outside.txt",
        "a//b.txt",
        r"a\b.txt",
        "C:/file.txt",
    ] {
        assert!(store.write(path, b"notes").is_err());
    }
    assert_eq!(fs::read_dir(root.join("blobs")).unwrap().count(), 0);
    assert_eq!(store.known, VersionVector::new());
    assert_eq!(store.index.len(), 0);
    assert_eq!(store.metadata.revision_count().unwrap(), 0);
    assert_eq!(store.metadata.initialize_replica(1).unwrap(), (1, 0));
}

#[test]
fn opening_rejects_missing_initial_or_middle_sequences() {
    for sequences in [vec![2], vec![1, 3]] {
        let directory = tempfile::tempdir().unwrap();
        for seq in sequences {
            save_file(
                directory.path(),
                RevisionId { replica: 1, seq },
                VersionVector::new(),
                b"notes",
            );
        }
        let error = match LocalStore::open(directory.path(), 1) {
            Ok(_) => panic!("incomplete history should not open"),
            Err(error) => error,
        };
        assert_eq!(error, "nonconsecutive revision history for replica 1");
    }
}

#[test]
fn opening_rejects_context_that_refers_to_missing_peer_history() {
    let directory = tempfile::tempdir().unwrap();
    save_file(
        directory.path(),
        RevisionId { replica: 1, seq: 1 },
        VersionVector::from_entries(&[(2, 1)]),
        b"notes",
    );

    let error = match LocalStore::open(directory.path(), 1) {
        Ok(_) => panic!("missing context history should not open"),
        Err(error) => error,
    };
    assert_eq!(error, "revision context refers to missing history");
}

#[test]
fn opening_rejects_a_counter_that_disagrees_with_saved_history() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    store.write("notes.txt", b"notes").unwrap();
    drop(store);
    let connection = rusqlite::Connection::open(root.join("metadata.sqlite")).unwrap();
    connection
        .execute("UPDATE local_replica SET last_seq = '0'", [])
        .unwrap();
    drop(connection);

    let error = match LocalStore::open(root, 1) {
        Ok(_) => panic!("inconsistent counter should not open"),
        Err(error) => error,
    };
    assert_eq!(error, "local counter does not match saved revision history");
}

#[test]
fn listing_is_sorted_unique_and_preserves_conflicted_files_after_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let empty = LocalStore::open(root, 3).unwrap();
    assert!(empty.list().is_empty());
    drop(empty);

    // Two independent edits of notes.txt should still produce one list entry.
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"Alice's notes",
    );
    save_file(
        root,
        RevisionId { replica: 2, seq: 1 },
        VersionVector::new(),
        b"Bob's notes",
    );
    let mut store = LocalStore::open(root, 3).unwrap();
    store.write("zeta.txt", b"last in the list").unwrap();
    store.write("alpha.txt", b"first version").unwrap();
    store.write("alpha.txt", b"updated version").unwrap();

    let expected = vec![
        String::from("alpha.txt"),
        String::from("notes.txt"),
        String::from("zeta.txt"),
    ];
    assert_eq!(store.list(), expected);
    assert_eq!(store.current_revisions("notes.txt").len(), 2);
    assert_eq!(store.current_revisions("alpha.txt").len(), 1);
    drop(store);

    let reopened = LocalStore::open(root, 3).unwrap();
    assert_eq!(reopened.list(), expected);
    assert_eq!(reopened.current_revisions("notes.txt").len(), 2);
    assert_eq!(reopened.read("alpha.txt").unwrap(), b"updated version");
}

fn save_conflict(root: &Path) {
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"Alice's notes",
    );
    save_file(
        root,
        RevisionId { replica: 2, seq: 1 },
        VersionVector::new(),
        b"Bob's notes",
    );
}

#[test]
fn conflict_resolution_keeps_the_chosen_bytes_after_reopening() {
    // Either side must be a valid choice, regardless of its replica ID.
    for chosen_replica in [1, 2] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        save_conflict(root);
        let mut store = LocalStore::open(root, 3).unwrap();
        let alice = RevisionId { replica: 1, seq: 1 };
        let bob = RevisionId { replica: 2, seq: 1 };
        assert_eq!(
            store.read_version("notes.txt", alice).unwrap(),
            b"Alice's notes"
        );
        assert_eq!(
            store.read_version("notes.txt", bob).unwrap(),
            b"Bob's notes"
        );
        let chosen = RevisionId {
            replica: chosen_replica,
            seq: 1,
        };
        let expected = store.read_version("notes.txt", chosen).unwrap();

        let resolved = store.resolve("notes.txt", chosen).unwrap();
        assert_eq!(resolved.id, RevisionId { replica: 3, seq: 1 });
        assert!(resolved.context.contains(alice));
        assert!(resolved.context.contains(bob));
        assert_eq!(store.current_revisions("notes.txt"), vec![&resolved]);
        assert_eq!(store.read("notes.txt").unwrap(), expected);
        assert_eq!(store.index.len(), 3);
        assert_eq!(fs::read_dir(root.join("blobs")).unwrap().count(), 2);
        // Old records remain stored, but are no longer current choices.
        assert!(store.read_version("notes.txt", alice).is_err());
        assert!(store.read_version("notes.txt", bob).is_err());
        drop(store);

        let reopened = LocalStore::open(root, 3).unwrap();
        assert_eq!(reopened.read("notes.txt").unwrap(), expected);
        assert_eq!(reopened.current_revisions("notes.txt"), vec![&resolved]);
        assert_eq!(reopened.index.len(), 3);
    }
}

#[test]
fn invalid_resolution_choices_do_not_change_files_or_history() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_conflict(root);
    let mut store = LocalStore::open(root, 3).unwrap();
    let other = store.write("other.txt", b"unrelated file").unwrap();
    let before = store.known.clone();

    for chosen in [RevisionId { replica: 9, seq: 1 }, other.id] {
        assert!(store.read_version("notes.txt", chosen).is_err());
        assert!(store.resolve("notes.txt", chosen).is_err());
    }
    assert!(store.resolve("other.txt", other.id).is_err());
    assert!(store.resolve("missing.txt", other.id).is_err());
    assert_eq!(store.known, before);
    assert_eq!(store.index.len(), 3);
    assert_eq!(store.current_revisions("notes.txt").len(), 2);
    assert_eq!(store.read("other.txt").unwrap(), b"unrelated file");
    assert_eq!(store.metadata.initialize_replica(3).unwrap(), (3, 1));
    assert_eq!(fs::read_dir(root.join("blobs")).unwrap().count(), 3);
}

#[test]
fn failed_resolution_commit_preserves_both_versions_and_can_be_retried() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_conflict(root);
    let mut store = LocalStore::open(root, 3).unwrap();
    let before = store.known.clone();
    let chosen = RevisionId { replica: 2, seq: 1 };
    let connection = rusqlite::Connection::open(root.join("metadata.sqlite")).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_resolution BEFORE UPDATE ON local_replica
         BEGIN
             SELECT RAISE(ABORT, 'test resolution failure');
         END;",
        )
        .unwrap();

    assert!(store.resolve("notes.txt", chosen).is_err());
    assert_eq!(store.known, before);
    assert_eq!(store.current_revisions("notes.txt").len(), 2);
    assert_eq!(
        store.read_version("notes.txt", chosen).unwrap(),
        b"Bob's notes"
    );
    assert_eq!(store.metadata.revision_count().unwrap(), 2);
    assert_eq!(store.metadata.initialize_replica(3).unwrap(), (3, 0));

    connection
        .execute_batch("DROP TRIGGER fail_resolution;")
        .unwrap();
    let resolved = store.resolve("notes.txt", chosen).unwrap();
    assert_eq!(resolved.id, RevisionId { replica: 3, seq: 1 });
    assert_eq!(store.read("notes.txt").unwrap(), b"Bob's notes");
}

#[test]
fn damaged_chosen_blob_cannot_be_published_as_a_resolution() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_conflict(root);
    let mut store = LocalStore::open(root, 3).unwrap();
    let before = store.known.clone();
    fs::write(
        root.join("blobs").join(BlobStore::id_for(b"Bob's notes")),
        b"damaged",
    )
    .unwrap();

    assert!(store
        .resolve("notes.txt", RevisionId { replica: 2, seq: 1 })
        .is_err());
    assert_eq!(store.known, before);
    assert_eq!(store.current_revisions("notes.txt").len(), 2);
    assert_eq!(store.metadata.revision_count().unwrap(), 2);
    assert_eq!(store.metadata.initialize_replica(3).unwrap(), (3, 0));
}

#[test]
fn recovery_rejects_invalid_saved_paths_without_rewriting_them() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"notes",
    );
    let connection = rusqlite::Connection::open(root.join("metadata.sqlite")).unwrap();
    connection
        .execute("UPDATE revisions SET path = '../outside.txt'", [])
        .unwrap();
    drop(connection);

    let error = match LocalStore::open(root, 1) {
        Ok(_) => panic!("invalid saved path should not open"),
        Err(error) => error,
    };
    assert_eq!(
        error,
        "file path must contain only named relative components"
    );
    let mut metadata = MetadataStore::open(&root.join("metadata.sqlite")).unwrap();
    let saved = metadata.load_revisions().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].path, "../outside.txt");
}

// Seed a delete concurrent with a peer edit, or with another delete.
fn save_delete_conflict(root: &Path, both_deleted: bool) {
    save_file(
        root,
        RevisionId { replica: 1, seq: 1 },
        VersionVector::new(),
        b"original",
    );
    let blobs = BlobStore::new(root.join("blobs")).unwrap();
    let original_blob = BlobStore::id_for(b"original");
    let peer_blob = if both_deleted {
        original_blob.clone()
    } else {
        blobs.put(b"peer notes").unwrap()
    };
    let mut metadata = MetadataStore::open(&root.join("metadata.sqlite")).unwrap();
    metadata
        .insert_revision(&FileRevision {
            id: RevisionId { replica: 1, seq: 2 },
            path: String::from("notes.txt"),
            blob_id: original_blob,
            is_deleted: true,
            context: VersionVector::from_entries(&[(1, 1)]),
        })
        .unwrap();
    metadata
        .insert_revision(&FileRevision {
            id: RevisionId { replica: 2, seq: 1 },
            path: String::from("notes.txt"),
            blob_id: peer_blob,
            is_deleted: both_deleted,
            context: VersionVector::from_entries(&[(1, 1)]),
        })
        .unwrap();
}

#[test]
fn delete_reopen_and_recreate_preserve_history_and_sequences() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 7).unwrap();
    let original = store.write("notes.txt", b"original").unwrap();
    let deletion = store.delete("notes.txt").unwrap();
    assert!(deletion.is_deleted);
    assert_eq!(deletion.id, RevisionId { replica: 7, seq: 2 });
    assert_eq!(deletion.blob_id, original.blob_id);
    assert!(deletion.context.contains(original.id));
    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "file not found: notes.txt"
    );
    assert_eq!(
        store.read_version("notes.txt", deletion.id).unwrap_err(),
        "file version is deleted: notes.txt"
    );
    assert!(store.list().is_empty());
    assert!(store.delete("notes.txt").is_err());
    assert_eq!(store.known.get(7), 2);
    assert_eq!(fs::read_dir(root.join("blobs")).unwrap().count(), 1);
    drop(store);

    let mut reopened = LocalStore::open(root, 99).unwrap();
    assert!(reopened.list().is_empty());
    assert_eq!(reopened.current_revisions("notes.txt"), vec![&deletion]);
    let restored = reopened.write("notes.txt", b"restored").unwrap();
    assert!(!restored.is_deleted);
    assert_eq!(restored.id, RevisionId { replica: 7, seq: 3 });
    assert!(restored.context.contains(deletion.id));
    assert_eq!(reopened.read("notes.txt").unwrap(), b"restored");
    assert_eq!(reopened.index.len(), 3);
    drop(reopened);
    let again = LocalStore::open(root, 7).unwrap();
    assert_eq!(again.read("notes.txt").unwrap(), b"restored");
}

#[test]
fn invalid_missing_and_conflicted_deletes_do_not_change_state() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 3).unwrap();
    assert!(store.delete("../outside").is_err());
    assert!(store.delete("missing.txt").is_err());
    assert_eq!(store.known, VersionVector::new());
    assert_eq!(store.metadata.revision_count().unwrap(), 0);
    drop(store);

    save_delete_conflict(root, false);
    let mut store = LocalStore::open(root, 3).unwrap();
    let before = store.known.clone();
    assert_eq!(
        store.delete("notes.txt").unwrap_err(),
        "file has conflicting revisions: notes.txt"
    );
    assert_eq!(
        store.write("notes.txt", b"overwrite").unwrap_err(),
        "file has conflicting revisions: notes.txt"
    );
    assert_eq!(store.known, before);
    assert_eq!(store.index.len(), 3);
    assert_eq!(store.metadata.initialize_replica(3).unwrap(), (3, 0));
    assert_eq!(store.list(), vec![String::from("notes.txt")]);
}

#[test]
fn delete_edit_conflicts_can_resolve_to_either_outcome_and_reopen() {
    for choose_delete in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        save_delete_conflict(root, false);
        let mut store = LocalStore::open(root, 3).unwrap();
        let deletion = RevisionId { replica: 1, seq: 2 };
        let edit = RevisionId { replica: 2, seq: 1 };
        assert_eq!(
            store.read("notes.txt").unwrap_err(),
            "file has conflicting revisions: notes.txt"
        );
        assert_eq!(
            store.read_version("notes.txt", edit).unwrap(),
            b"peer notes"
        );
        assert!(store.read_version("notes.txt", deletion).is_err());
        let chosen = if choose_delete { deletion } else { edit };
        let resolved = store.resolve("notes.txt", chosen).unwrap();
        assert_eq!(resolved.id, RevisionId { replica: 3, seq: 1 });
        assert_eq!(resolved.is_deleted, choose_delete);
        assert!(resolved.context.contains(deletion));
        assert!(resolved.context.contains(edit));
        assert_eq!(store.index.len(), 4);
        drop(store);

        let reopened = LocalStore::open(root, 3).unwrap();
        assert_eq!(reopened.current_revisions("notes.txt"), vec![&resolved]);
        if choose_delete {
            assert!(reopened.list().is_empty());
            assert_eq!(
                reopened.read("notes.txt").unwrap_err(),
                "file not found: notes.txt"
            );
        } else {
            assert_eq!(reopened.list(), vec![String::from("notes.txt")]);
            assert_eq!(reopened.read("notes.txt").unwrap(), b"peer notes");
        }
    }
}

#[test]
fn failed_delete_commit_leaves_the_live_file_and_can_be_retried() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    store.write("notes.txt", b"original").unwrap();
    let connection = rusqlite::Connection::open(root.join("metadata.sqlite")).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_delete BEFORE UPDATE ON local_replica
         BEGIN SELECT RAISE(ABORT, 'test delete failure'); END;",
        )
        .unwrap();
    assert!(store.delete("notes.txt").is_err());
    assert_eq!(store.read("notes.txt").unwrap(), b"original");
    assert_eq!(store.list(), vec![String::from("notes.txt")]);
    assert_eq!(store.known.get(1), 1);
    assert_eq!(store.metadata.initialize_replica(1).unwrap(), (1, 1));
    assert_eq!(store.metadata.revision_count().unwrap(), 1);
    connection
        .execute_batch("DROP TRIGGER fail_delete;")
        .unwrap();
    let deleted = store.delete("notes.txt").unwrap();
    assert_eq!(deleted.id, RevisionId { replica: 1, seq: 2 });
    assert!(store.list().is_empty());
}

#[test]
fn concurrent_deletes_stay_hidden_and_allow_explicit_recreation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    save_delete_conflict(root, true);
    let mut store = LocalStore::open(root, 3).unwrap();
    assert!(store.list().is_empty());
    assert_eq!(store.current_revisions("notes.txt").len(), 2);
    assert_eq!(
        store.read("notes.txt").unwrap_err(),
        "file not found: notes.txt"
    );
    assert!(store.delete("notes.txt").is_err());
    let restored = store.write("notes.txt", b"restored").unwrap();
    assert!(restored.context.contains(RevisionId { replica: 1, seq: 2 }));
    assert!(restored.context.contains(RevisionId { replica: 2, seq: 1 }));
    assert_eq!(store.current_revisions("notes.txt"), vec![&restored]);
    drop(store);
    let reopened = LocalStore::open(root, 3).unwrap();
    assert_eq!(reopened.read("notes.txt").unwrap(), b"restored");
}

#[test]
fn damaged_retained_blob_prevents_a_delete_commit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut store = LocalStore::open(root, 1).unwrap();
    let original = store.write("notes.txt", b"original").unwrap();
    fs::write(root.join("blobs").join(&original.blob_id), b"damaged").unwrap();
    assert!(store.delete("notes.txt").is_err());
    assert_eq!(store.known.get(1), 1);
    assert_eq!(store.current_revisions("notes.txt"), vec![&original]);
    assert_eq!(store.metadata.initialize_replica(1).unwrap(), (1, 1));
    assert_eq!(store.metadata.revision_count().unwrap(), 1);
}

fn stage_blobs(source: &LocalStore, target: &LocalStore, revisions: &[FileRevision]) {
    for revision in revisions {
        let contents = source.get_blob(&revision.blob_id).unwrap();
        target.put_blob(&contents).unwrap();
    }
}

#[test]
fn imports_preserve_ids_are_idempotent_and_use_the_receivers_own_counter() {
    let source_dir = tempfile::tempdir().unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let mut source = LocalStore::open(source_dir.path(), 1).unwrap();
    source.write("notes.txt", b"first").unwrap();
    source.write("notes.txt", b"second").unwrap();
    let revisions = source.changes_since(&VersionVector::new(), 64).unwrap().0;
    let mut target = LocalStore::open(target_dir.path(), 2).unwrap();
    stage_blobs(&source, &target, &revisions);
    assert_eq!(target.import(&revisions).unwrap(), 2);
    assert_eq!(target.import(&revisions).unwrap(), 0);
    assert_eq!(target.read("notes.txt").unwrap(), b"second");
    let local = target.write("other.txt", b"local").unwrap();
    assert_eq!(local.id, RevisionId { replica: 2, seq: 1 });
    assert_eq!(local.context.get(1), 2);
    drop(target);
    let reopened = LocalStore::open(target_dir.path(), 2).unwrap();
    assert_eq!(reopened.known().entries(), vec![(1, 2), (2, 1)]);
}

#[test]
fn recovering_own_revisions_advances_the_durable_allocator() {
    let source_dir = tempfile::tempdir().unwrap();
    let backup_dir = tempfile::tempdir().unwrap();
    let mut source = LocalStore::open(source_dir.path(), 1).unwrap();
    source.write("notes.txt", b"first").unwrap();
    source.write("notes.txt", b"second").unwrap();
    let revisions = source.changes_since(&VersionVector::new(), 64).unwrap().0;
    let mut backup = LocalStore::open(backup_dir.path(), 1).unwrap();
    stage_blobs(&source, &backup, &revisions);
    backup.import(&revisions).unwrap();
    drop(backup);
    let mut restored = LocalStore::open(backup_dir.path(), 1).unwrap();
    assert_eq!(restored.write("notes.txt", b"third").unwrap().id.seq, 3);
}

#[test]
fn invalid_import_batches_publish_nothing_and_reused_ids_cannot_change_metadata() {
    let source_dir = tempfile::tempdir().unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let mut source = LocalStore::open(source_dir.path(), 1).unwrap();
    source.write("notes.txt", b"first").unwrap();
    source.write("notes.txt", b"second").unwrap();
    let revisions = source.changes_since(&VersionVector::new(), 64).unwrap().0;
    let mut target = LocalStore::open(target_dir.path(), 2).unwrap();
    target.put_blob(b"first").unwrap();
    assert!(target.import(&revisions).is_err()); // Second blob is not present.
    assert_eq!(target.known(), VersionVector::new());
    assert_eq!(target.metadata.revision_count().unwrap(), 0);
    stage_blobs(&source, &target, &revisions);
    assert!(target
        .import(&[revisions[1].clone(), revisions[0].clone()])
        .is_err());
    assert_eq!(target.metadata.revision_count().unwrap(), 0);
    target.import(&revisions).unwrap();
    let mut changed = revisions[0].clone();
    changed.is_deleted = true;
    assert!(target.import(&[changed]).is_err());
    assert_eq!(target.metadata.revision_count().unwrap(), 2);
    assert_eq!(target.read("notes.txt").unwrap(), b"second");
}

#[test]
fn failed_import_transaction_rolls_back_all_records_and_live_state() {
    let source_dir = tempfile::tempdir().unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let mut source = LocalStore::open(source_dir.path(), 1).unwrap();
    source.write("notes.txt", b"first").unwrap();
    source.write("notes.txt", b"second").unwrap();
    let revisions = source.changes_since(&VersionVector::new(), 64).unwrap().0;
    let mut target = LocalStore::open(target_dir.path(), 2).unwrap();
    stage_blobs(&source, &target, &revisions);
    let connection = rusqlite::Connection::open(target_dir.path().join("metadata.sqlite")).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_import BEFORE UPDATE ON local_replica BEGIN SELECT RAISE(ABORT, 'test import failure'); END;").unwrap();
    assert!(target.import(&revisions).is_err());
    assert_eq!(target.metadata.revision_count().unwrap(), 0);
    assert_eq!(target.known(), VersionVector::new());
    assert!(target.list().is_empty());
    connection
        .execute_batch("DROP TRIGGER fail_import;")
        .unwrap();
    assert_eq!(target.import(&revisions).unwrap(), 2);
}

#[test]
fn recovery_rejects_cyclic_causal_history() {
    let directory = tempfile::tempdir().unwrap();
    save_file(
        directory.path(),
        RevisionId { replica: 1, seq: 1 },
        VersionVector::from_entries(&[(2, 1)]),
        b"first",
    );
    save_file(
        directory.path(),
        RevisionId { replica: 2, seq: 1 },
        VersionVector::from_entries(&[(1, 1)]),
        b"second",
    );
    assert!(LocalStore::open(directory.path(), 3).is_err());
}

#[test]
fn import_rejects_a_context_that_omits_an_observed_revisions_dependencies() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = LocalStore::open(directory.path(), 3).unwrap();
    let blob_id = store.put_blob(b"notes").unwrap();
    let peer = FileRevision {
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("peer.txt"),
        blob_id: blob_id.clone(),
        is_deleted: false,
        context: VersionVector::new(),
    };
    let first = FileRevision {
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: blob_id.clone(),
        is_deleted: false,
        context: VersionVector::from_entries(&[(2, 1)]),
    };
    store.import(&[peer, first]).unwrap();
    // This claims to have seen (1, 1) but omits the (2, 1) that (1, 1) saw.
    let invalid = FileRevision {
        id: RevisionId { replica: 1, seq: 2 },
        path: String::from("notes.txt"),
        blob_id,
        is_deleted: false,
        context: VersionVector::from_entries(&[(1, 1)]),
    };
    assert!(store.import(&[invalid]).is_err());
    assert_eq!(store.known().entries(), vec![(1, 1), (2, 1)]);
    assert_eq!(store.metadata.revision_count().unwrap(), 2);
}
