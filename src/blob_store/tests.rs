use super::BlobStore;
use std::fs;
use std::io;
use std::sync::{Arc, Barrier};
use std::thread;

#[test]
fn storage_can_be_created_and_reopened_without_losing_blobs() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let root = temporary_directory.path().join("nested").join("blobs");
    let store = BlobStore::new(root.clone()).unwrap();
    assert!(root.is_dir());
    assert_eq!(store.root(), root.as_path());
    let blob_id = store.put(b"saved contents").unwrap();
    drop(store);

    let reopened = BlobStore::new(root).unwrap();
    assert_eq!(reopened.get(&blob_id).unwrap(), b"saved contents".to_vec());
}

#[test]
fn blob_ids_match_sha256_and_depend_on_contents() {
    assert_eq!(
        BlobStore::id_for(b"hello world"),
        "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
    );
    assert_eq!(BlobStore::id_for(b"same"), BlobStore::id_for(b"same"));
    assert_ne!(BlobStore::id_for(b"same"), BlobStore::id_for(b"changed"));
}

#[test]
fn binary_contents_round_trip_without_text_conversion() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();
    let contents = [0u8, 255, 128, b'\n', 1];

    let blob_id = store.put(&contents).unwrap();

    assert_eq!(blob_id, BlobStore::id_for(&contents));
    assert_eq!(store.get(&blob_id).unwrap(), contents.to_vec());
}

#[test]
fn empty_contents_can_be_stored_and_read() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();

    let blob_id = store.put(b"").unwrap();

    assert_eq!(blob_id.len(), 64);
    assert!(store.get(&blob_id).unwrap().is_empty());
}

#[test]
fn repeated_put_reuses_the_blob_without_leaving_temporary_files() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();

    let first_id = store.put(b"same contents").unwrap();
    let second_id = store.put(b"same contents").unwrap();

    assert_eq!(first_id, second_id);
    assert_eq!(store.get(&first_id).unwrap(), b"same contents".to_vec());
    assert_eq!(fs::read_dir(store.root()).unwrap().count(), 1);
}

#[test]
fn concurrent_writers_can_store_the_same_blob() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = Arc::new(BlobStore::new(temporary_directory.path().to_path_buf()).unwrap());
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();

    for _ in 0..2 {
        let writer_store = Arc::clone(&store);
        let writer_barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            // Both writers reach this point before either starts storing.
            writer_barrier.wait();
            writer_store.put(b"concurrent contents")
        }));
    }

    let expected_id = BlobStore::id_for(b"concurrent contents");
    for handle in handles {
        let returned_id = handle.join().unwrap().unwrap();
        assert_eq!(returned_id, expected_id);
    }
    assert_eq!(
        store.get(&expected_id).unwrap(),
        b"concurrent contents".to_vec()
    );
    assert_eq!(fs::read_dir(store.root()).unwrap().count(), 1);
}

#[test]
fn malformed_blob_ids_are_rejected_before_file_lookup() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();
    let invalid_ids = [
        String::new(),
        String::from("../outside"),
        String::from("/tmp/outside"),
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
        "é".repeat(32),
        // This traversal string has exactly 64 bytes, so length alone is not enough.
        format!("../{}", "a".repeat(61)),
    ];

    for blob_id in invalid_ids {
        let error = store.get(&blob_id).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn valid_but_missing_blob_returns_not_found() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();
    let missing_id = BlobStore::id_for(b"not stored");

    let error = store.get(&missing_id).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn reading_corrupted_contents_returns_an_error() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();
    let blob_id = store.put(b"original contents").unwrap();
    // Deliberately damage the stored file to check the read verification.
    fs::write(store.root().join(&blob_id), b"damaged contents").unwrap();

    let error = store.get(&blob_id).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn put_refuses_to_overwrite_conflicting_existing_contents() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(temporary_directory.path().to_path_buf()).unwrap();
    let contents = b"intended contents";
    let blob_id = BlobStore::id_for(contents);
    let path = store.root().join(&blob_id);
    fs::write(&path, b"unexpected existing contents").unwrap();

    let error = store.put(contents).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        fs::read(path).unwrap(),
        b"unexpected existing contents".to_vec()
    );
    assert_eq!(fs::read_dir(store.root()).unwrap().count(), 1);
}
