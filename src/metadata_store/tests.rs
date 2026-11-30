use super::MetadataStore;
use crate::blob_store::BlobStore;
use crate::file_index::FileIndex;
use crate::file_revision::FileRevision;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

fn example_revision() -> FileRevision {
    let mut context = VersionVector::new();
    context.increment(1);
    context.increment(1);
    context.increment(2);

    FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 3 },
        path: String::from("notes.txt"),
        blob_id: BlobStore::id_for(b"saved notes"),
        context,
    }
}

#[test]
fn revision_and_context_survive_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let revision = example_revision();
    let independent = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("other.txt"),
        blob_id: BlobStore::id_for(b"other notes"),
        context: VersionVector::new(),
    };
    let mut store = MetadataStore::open(&path).unwrap();
    assert!(store.load_revisions().unwrap().is_empty());

    store.insert_revision(&revision).unwrap();
    store.insert_revision(&independent).unwrap();
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    let loaded = reopened.load_revisions().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.contains(&revision));
    assert!(loaded.contains(&independent));
    assert_eq!(reopened.revision_count().unwrap(), 2);
}

#[test]
fn duplicate_id_cannot_overwrite_saved_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let original = example_revision();
    store.insert_revision(&original).unwrap();

    assert!(store.insert_revision(&original).is_err());
    let mut changed = original.clone();
    changed.blob_id = BlobStore::id_for(b"different notes");
    changed.context.increment(2);
    assert!(store.insert_revision(&changed).is_err());

    assert_eq!(store.revision_count().unwrap(), 1);
    let saved_blob: String = store
        .connection
        .query_row("SELECT blob_id FROM revisions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(saved_blob, original.blob_id);
    let saved_seq: String = store
        .connection
        .query_row(
            "SELECT known_seq FROM revision_context WHERE known_replica = 2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved_seq, "1");
}

#[test]
fn failed_context_insert_rolls_back_the_whole_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let revision = example_revision();

    // Fail on the second context entry, after earlier inserts have succeeded.
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER fail_context_insert
         BEFORE INSERT ON revision_context
         WHEN NEW.known_replica = 2
         BEGIN
             SELECT RAISE(ABORT, 'test context failure');
         END;",
        )
        .unwrap();

    assert!(store.insert_revision(&revision).is_err());
    assert_eq!(store.revision_count().unwrap(), 0);
    let context_count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM revision_context", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(context_count, 0);

    store
        .connection
        .execute_batch("DROP TRIGGER fail_context_insert;")
        .unwrap();
    store.insert_revision(&revision).unwrap();
    assert_eq!(store.revision_count().unwrap(), 1);
    let context_count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM revision_context", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(context_count, 2);
}

#[test]
fn loading_preserves_the_full_sequence_range() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    // A boundary fixture avoids creating billions of earlier revisions.
    let revision = FileRevision {
        is_deleted: false,
        id: RevisionId {
            replica: u32::MAX,
            seq: u64::MAX,
        },
        path: String::from("large-sequence.txt"),
        blob_id: BlobStore::id_for(b"boundary notes"),
        context: VersionVector::from_entries(&[(u32::MAX, u64::MAX - 1), (1, u64::MAX)]),
    };
    store.insert_revision(&revision).unwrap();
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.load_revisions().unwrap(), vec![revision]);
}

#[test]
fn invalid_saved_sequences_return_errors_without_breaking_later_reads() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let revision = example_revision();
    store.insert_revision(&revision).unwrap();

    let invalid_sequences = ["not a number", "-1", "18446744073709551616"];
    for invalid in invalid_sequences {
        // Damage a context value, then repair it after checking the error.
        store
            .connection
            .execute(
                "UPDATE revision_context SET known_seq = ?1 WHERE known_replica = 2",
                [invalid],
            )
            .unwrap();
        assert!(matches!(
            store.load_revisions(),
            Err(rusqlite::Error::FromSqlConversionFailure(..))
        ));
        store
            .connection
            .execute(
                "UPDATE revision_context SET known_seq = '1' WHERE known_replica = 2",
                [],
            )
            .unwrap();
    }

    // This separate record has no context rows referring to its sequence.
    let independent = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 3, seq: 1 },
        path: String::from("independent.txt"),
        blob_id: BlobStore::id_for(b"independent notes"),
        context: VersionVector::new(),
    };
    store.insert_revision(&independent).unwrap();
    for invalid in invalid_sequences {
        store
            .connection
            .execute("UPDATE revisions SET seq = ?1 WHERE replica = 3", [invalid])
            .unwrap();
        assert!(matches!(
            store.load_revisions(),
            Err(rusqlite::Error::FromSqlConversionFailure(..))
        ));
        store
            .connection
            .execute("UPDATE revisions SET seq = '1' WHERE replica = 3", [])
            .unwrap();
    }

    let loaded = store.load_revisions().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.contains(&revision));
    assert!(loaded.contains(&independent));
}

#[test]
fn rebuilding_index_after_reopening_preserves_conflicts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let base = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: BlobStore::id_for(b"original notes"),
        context: VersionVector::new(),
    };
    let first_edit = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 2 },
        path: String::from("notes.txt"),
        blob_id: BlobStore::id_for(b"first edit"),
        context: VersionVector::from_entries(&[(1, 1)]),
    };
    let second_edit = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 2, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: BlobStore::id_for(b"second edit"),
        context: VersionVector::from_entries(&[(1, 1)]),
    };

    // Both edits saw the original, but neither saw the other edit.
    store.insert_revision(&second_edit).unwrap();
    store.insert_revision(&first_edit).unwrap();
    store.insert_revision(&base).unwrap();
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    let loaded = reopened.load_revisions().unwrap();
    let mut restored = FileIndex::new();
    for revision in loaded {
        restored.add_revision(revision).unwrap();
    }

    assert_eq!(restored.len(), 3);
    let mut current_ids = Vec::new();
    for revision in restored.current_revisions("notes.txt") {
        current_ids.push((revision.id.replica, revision.id.seq));
    }
    current_ids.sort();
    assert_eq!(current_ids, vec![(1, 2), (2, 1)]);
}

#[test]
fn published_file_can_be_read_after_reopening_both_stores() {
    let directory = tempfile::tempdir().unwrap();
    let blob_path = directory.path().join("blobs");
    let metadata_path = directory.path().join("metadata.sqlite");
    let blob_store = BlobStore::new(blob_path.clone()).unwrap();
    let mut metadata_store = MetadataStore::open(&metadata_path).unwrap();
    let contents = b"notes saved before restart";

    let blob_id = blob_store.put(contents).unwrap();
    let revision = FileRevision {
        is_deleted: false,
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id,
        context: VersionVector::new(),
    };
    let mut index = FileIndex::new();
    index.add_revision(revision.clone()).unwrap();
    metadata_store.insert_revision(&revision).unwrap();
    drop(index);
    drop(metadata_store);
    drop(blob_store);

    let reopened_blobs = BlobStore::new(blob_path).unwrap();
    let mut reopened_metadata = MetadataStore::open(&metadata_path).unwrap();
    let mut restored_index = FileIndex::new();
    for saved in reopened_metadata.load_revisions().unwrap() {
        restored_index.add_revision(saved).unwrap();
    }

    let current = restored_index.current_revisions("notes.txt");
    assert_eq!(current.len(), 1);
    assert_eq!(current[0], &revision);
    // Find the bytes using the recovered metadata, not the original blob ID.
    let recovered_contents = reopened_blobs.get(&current[0].blob_id).unwrap();
    assert_eq!(recovered_contents.as_slice(), contents);
}

#[test]
fn replica_identity_survives_reopening_and_cannot_be_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    assert_eq!(store.initialize_replica(2).unwrap(), (2, 0));
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.initialize_replica(9).unwrap(), (2, 0));
    let count: i64 = reopened
        .connection
        .query_row("SELECT COUNT(*) FROM local_replica", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn replica_initialization_uses_numeric_maximum_from_its_own_revisions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();

    // Text ordering would put "9" after "10". Compare parsed numbers instead.
    for seq in [9, 10] {
        let mut revision = example_revision();
        revision.id.seq = seq;
        revision.context = VersionVector::from_entries(&[(1, seq - 1)]);
        store.insert_revision(&revision).unwrap();
    }
    let mut peer_revision = example_revision();
    peer_revision.id = RevisionId {
        replica: 2,
        seq: u64::MAX,
    };
    peer_revision.context = VersionVector::from_entries(&[(2, u64::MAX - 1)]);
    store.insert_revision(&peer_revision).unwrap();

    assert_eq!(store.initialize_replica(1).unwrap(), (1, 10));
    drop(store);
    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.initialize_replica(1).unwrap(), (1, 10));
}

#[test]
fn replica_initialization_preserves_the_largest_u64_sequence() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let mut revision = example_revision();
    revision.id.seq = u64::MAX;
    revision.context = VersionVector::from_entries(&[(1, u64::MAX - 1)]);
    store.insert_revision(&revision).unwrap();

    assert_eq!(store.initialize_replica(1).unwrap(), (1, u64::MAX));
    drop(store);
    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.initialize_replica(1).unwrap(), (1, u64::MAX));
}

#[test]
fn invalid_existing_sequence_does_not_initialize_the_replica() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    // Deliberately damage a stored sequence to check setup failure and retry.
    store
        .connection
        .execute(
            "INSERT INTO revisions (replica, seq, path, blob_id)
         VALUES (1, 'broken', 'notes.txt', ?1)",
            [BlobStore::id_for(b"notes")],
        )
        .unwrap();

    assert!(matches!(
        store.initialize_replica(1),
        Err(rusqlite::Error::FromSqlConversionFailure(..))
    ));
    let count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM local_replica", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);

    store
        .connection
        .execute("UPDATE revisions SET seq = '1'", [])
        .unwrap();
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 1));
}

#[test]
fn local_commits_continue_with_the_next_sequence_after_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    store.initialize_replica(1).unwrap();
    let first = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"first notes"),
            VersionVector::new(),
        )
        .unwrap();
    assert_eq!(first.id, RevisionId { replica: 1, seq: 1 });
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.initialize_replica(1).unwrap(), (1, 1));
    let second = reopened
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"updated notes"),
            VersionVector::from_entries(&[(1, 1)]),
        )
        .unwrap();
    assert_eq!(second.id, RevisionId { replica: 1, seq: 2 });
    assert!(second.supersedes(&first));
    drop(reopened);

    let mut reopened_again = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened_again.initialize_replica(1).unwrap(), (1, 2));
    let loaded = reopened_again.load_revisions().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.contains(&first));
    assert!(loaded.contains(&second));
}

#[test]
fn failed_local_context_insert_preserves_history_and_counter() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    store.initialize_replica(1).unwrap();
    let first = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"first"),
            VersionVector::new(),
        )
        .unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER fail_local_context
         BEFORE INSERT ON revision_context WHEN NEW.known_replica = 2
         BEGIN
             SELECT RAISE(ABORT, 'test local context failure');
         END;",
        )
        .unwrap();

    // The first context row succeeds before the second row fails.
    let context = VersionVector::from_entries(&[(1, 1), (2, 1)]);
    let result = store.commit_local_revision(
        String::from("notes.txt"),
        BlobStore::id_for(b"second"),
        context.clone(),
    );
    assert!(result.is_err());
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 1));
    assert_eq!(store.load_revisions().unwrap(), vec![first]);
    let context_count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM revision_context", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(context_count, 0);

    store
        .connection
        .execute_batch("DROP TRIGGER fail_local_context;")
        .unwrap();
    let second = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"second"),
            context,
        )
        .unwrap();
    assert_eq!(second.id, RevisionId { replica: 1, seq: 2 });
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 2));
    assert_eq!(store.load_revisions().unwrap().len(), 2);
}

#[test]
fn failed_counter_update_also_rolls_back_the_new_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    store.initialize_replica(1).unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER fail_counter_update
         BEFORE UPDATE ON local_replica
         BEGIN
             SELECT RAISE(ABORT, 'test counter failure');
         END;",
        )
        .unwrap();

    assert!(store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"notes"),
            VersionVector::new(),
        )
        .is_err());
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 0));
    assert!(store.load_revisions().unwrap().is_empty());

    store
        .connection
        .execute_batch("DROP TRIGGER fail_counter_update;")
        .unwrap();
    let saved = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"notes"),
            VersionVector::new(),
        )
        .unwrap();
    assert_eq!(saved.id, RevisionId { replica: 1, seq: 1 });
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 1));
}

#[test]
fn stale_or_future_local_context_cannot_advance_the_counter() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    store.initialize_replica(1).unwrap();
    let first = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"first"),
            VersionVector::new(),
        )
        .unwrap();

    for context in [VersionVector::new(), VersionVector::from_entries(&[(1, 2)])] {
        let error = store
            .commit_local_revision(
                String::from("notes.txt"),
                BlobStore::id_for(b"second"),
                context,
            )
            .unwrap_err();
        assert_eq!(
            error,
            "local revision context does not match the saved sequence"
        );
    }
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 1));
    assert_eq!(store.load_revisions().unwrap(), vec![first]);
}

#[test]
fn exhausted_local_counter_cannot_wrap_or_save_a_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let mut boundary = example_revision();
    boundary.id.seq = u64::MAX;
    boundary.context = VersionVector::from_entries(&[(1, u64::MAX - 1)]);
    store.insert_revision(&boundary).unwrap();
    store.initialize_replica(1).unwrap();

    let error = store
        .commit_local_revision(
            String::from("notes.txt"),
            BlobStore::id_for(b"cannot allocate"),
            VersionVector::from_entries(&[(1, u64::MAX)]),
        )
        .unwrap_err();
    assert_eq!(error, "revision sequence exhausted");
    assert_eq!(store.initialize_replica(1).unwrap(), (1, u64::MAX));
    assert_eq!(store.load_revisions().unwrap(), vec![boundary]);
}

#[test]
fn deletion_flag_and_counter_survive_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let original = example_revision();
    store.insert_revision(&original).unwrap();
    store.initialize_replica(1).unwrap();
    let deletion = store
        .commit_local_deletion(
            original.path.clone(),
            original.blob_id.clone(),
            VersionVector::from_entries(&[(1, 3), (2, 1)]),
        )
        .unwrap();
    assert!(deletion.is_deleted);
    assert_eq!(deletion.id, RevisionId { replica: 1, seq: 4 });
    assert!(deletion.supersedes(&original));
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    let loaded = reopened.load_revisions().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.contains(&original));
    assert!(loaded.contains(&deletion));
    assert_eq!(reopened.initialize_replica(1).unwrap(), (1, 4));
}

#[test]
fn failed_deletion_context_insert_rolls_back_the_tombstone_and_counter() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let mut store = MetadataStore::open(&path).unwrap();
    let original = example_revision();
    store.insert_revision(&original).unwrap();
    store.initialize_replica(1).unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER fail_delete_context
         BEFORE INSERT ON revision_context WHEN NEW.known_replica = 2
         BEGIN SELECT RAISE(ABORT, 'test deletion failure'); END;",
        )
        .unwrap();
    assert!(store
        .commit_local_deletion(
            original.path.clone(),
            original.blob_id.clone(),
            VersionVector::from_entries(&[(1, 3), (2, 1)]),
        )
        .is_err());
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 3));
    assert_eq!(store.load_revisions().unwrap(), vec![original]);
}

#[test]
fn opening_upgrades_old_schema_without_losing_files_or_context() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.sqlite");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE revisions (
            replica INTEGER NOT NULL, seq TEXT NOT NULL,
            path TEXT NOT NULL, blob_id TEXT NOT NULL,
            PRIMARY KEY (replica, seq)
         );
         CREATE TABLE revision_context (
            revision_replica INTEGER NOT NULL, revision_seq TEXT NOT NULL,
            known_replica INTEGER NOT NULL, known_seq TEXT NOT NULL,
            PRIMARY KEY (revision_replica, revision_seq, known_replica),
            FOREIGN KEY (revision_replica, revision_seq) REFERENCES revisions (replica, seq)
         );
         INSERT INTO revisions VALUES (1, '1', 'notes.txt', 'first-blob');
         INSERT INTO revisions VALUES (1, '2', 'notes.txt', 'second-blob');
         INSERT INTO revision_context VALUES (1, '2', 1, '1');",
        )
        .unwrap();
    drop(connection);

    let mut store = MetadataStore::open(&path).unwrap();
    let mut loaded = store.load_revisions().unwrap();
    loaded.sort_by_key(|revision| revision.id.seq);
    assert_eq!(loaded.len(), 2);
    assert!(!loaded[0].is_deleted);
    assert!(!loaded[1].is_deleted);
    assert_eq!(loaded[0].blob_id, "first-blob");
    assert_eq!(loaded[1].blob_id, "second-blob");
    assert_eq!(loaded[1].context.entries(), vec![(1, 1)]);
    assert_eq!(store.initialize_replica(1).unwrap(), (1, 2));
    let foreign_key_errors: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(foreign_key_errors, 0);
    drop(store);

    let mut reopened = MetadataStore::open(&path).unwrap();
    assert_eq!(reopened.load_revisions().unwrap().len(), 2);
    assert_eq!(reopened.initialize_replica(1).unwrap(), (1, 2));
}
