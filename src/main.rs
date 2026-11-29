mod blob_store;
mod file_index;
mod file_revision;
mod metadata_store;
mod revision;
mod version_vector;

use std::path::{Path, PathBuf};

use crate::blob_store::BlobStore;
use crate::file_index::FileIndex;
use crate::file_revision::FileRevision;
use crate::metadata_store::MetadataStore;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

fn main() -> Result<(), String> {
    println!("Mini iCloud: project setup is ready.");

    let mut known_revisions = VersionVector::new();
    let seq = known_revisions.increment(1);
    let example_revision = RevisionId { replica: 1, seq };
    println!("Example revision: {:?}", example_revision);
    println!("Known sequence for client 1: {}", known_revisions.get(1));

    let mut peer_version = VersionVector::new();
    peer_version.increment(1);
    peer_version.increment(1);
    peer_version.increment(2);

    println!("Our history covers peer before merge: {}", known_revisions.covers(&peer_version));
    println!("Peer history covers ours before merge: {}", peer_version.covers(&known_revisions));

    known_revisions.merge(&peer_version);
    println!("After merge, client 1 sequence: {}", known_revisions.get(1));
    println!("After merge, client 2 sequence: {}", known_revisions.get(2));
    println!("Our history covers peer after merge: {}", known_revisions.covers(&peer_version));

    println!("Knows the example revision: {}", known_revisions.contains(example_revision));
    let missing_revision = RevisionId { replica: 2, seq: 2 };
    println!("Knows client 2 revision 2: {}", known_revisions.contains(missing_revision));

    // Capture the writer's history before allocating the new revision's ID.
    let context = known_revisions.clone();
    let file_seq = known_revisions.increment(1);
    let file_revision = FileRevision {
        id: RevisionId { replica: 1, seq: file_seq },
        path: String::from("notes.txt"),
        blob_id: String::from("example-blob"),
        context,
    };

    println!("File: {}", file_revision.path);
    println!("File revision: {:?}", file_revision.id);
    println!("Blob: {}", file_revision.blob_id);
    println!("Based on client 1 sequence: {}", file_revision.context.get(1));
    for (replica, seq) in file_revision.context.entries() {
        println!("Context entry: client {}, sequence {}", replica, seq);
    }

    let earlier_revision = FileRevision {
        id: example_revision,
        path: String::from("notes.txt"),
        blob_id: String::from("earlier-example-blob"),
        context: VersionVector::new(),
    };
    println!("New file revision supersedes earlier revision: {}", file_revision.supersedes(&earlier_revision));

    let mut file_index = FileIndex::new();
    file_index.add_revision(earlier_revision)?;
    file_index.add_revision(file_revision.clone())?;
    let inserted_duplicate = file_index.add_revision(file_revision)?;
    println!("Stored revisions: {}", file_index.len());
    println!("Inserted duplicate revision: {}", inserted_duplicate);

    let current_revisions = file_index.current_revisions("notes.txt");
    println!("Current revisions for notes.txt: {}", current_revisions.len());
    for revision in current_revisions {
        println!("Current revision ID: {:?}", revision.id);
    }

    let blob_store = match BlobStore::new(PathBuf::from("data/blobs")) {
        Ok(store) => store,
        Err(error) => return Err(error.to_string()),
    };
    println!("Blob storage directory: {}", blob_store.root().display());

    let example_contents = b"hello world";
    let example_blob_id = BlobStore::id_for(example_contents);
    println!("Content-based blob ID: {}", example_blob_id);

    let stored_blob_id = match blob_store.put(example_contents) {
        Ok(blob_id) => blob_id,
        Err(error) => return Err(error.to_string()),
    };
    println!("Stored blob ID: {}", stored_blob_id);

    let read_contents = match blob_store.get(&stored_blob_id) {
        Ok(contents) => contents,
        Err(error) => return Err(error.to_string()),
    };
    println!("Read blob bytes: {}", read_contents.len());
    println!("Read matches original: {}", read_contents.as_slice() == example_contents);

    let metadata_store = match MetadataStore::open(Path::new("data/metadata.sqlite")) {
        Ok(store) => store,
        Err(error) => return Err(error.to_string()),
    };
    let saved_revisions = match metadata_store.revision_count() {
        Ok(count) => count,
        Err(error) => return Err(error.to_string()),
    };
    println!("Saved revisions in database: {}", saved_revisions);

    Ok(())
}
