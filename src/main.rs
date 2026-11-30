mod blob_store;
mod cli;
mod file_index;
mod file_path;
mod file_revision;
mod folder;
mod folder_fs;
mod folder_state;
mod local_store;
mod metadata_store;
mod network_cli;
mod network_client;
mod node;
mod protocol;
mod revision;
mod server;
mod sync;
mod version_vector;
mod web;

use std::path::Path;

use crate::file_index::FileIndex;
use crate::file_revision::FileRevision;
use crate::local_store::LocalStore;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

#[tokio::main]
async fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(command) = arguments.first() {
        if command == "serve"
            || command == "remote"
            || command == "sync"
            || command == "node"
            || command == "folder"
            || command == "folder-sync"
            || command == "folder-adopt"
            || command == "folder-accept"
        {
            return network_cli::run(&arguments).await;
        }
        return tokio::task::spawn_blocking(move || cli::run(&arguments))
            .await
            .map_err(|error| error.to_string())?;
    }
    tokio::task::spawn_blocking(run_demo)
        .await
        .map_err(|error| error.to_string())?
}

fn run_demo() -> Result<(), String> {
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

    println!(
        "Our history covers peer before merge: {}",
        known_revisions.covers(&peer_version)
    );
    println!(
        "Peer history covers ours before merge: {}",
        peer_version.covers(&known_revisions)
    );

    known_revisions.merge(&peer_version);
    println!("After merge, client 1 sequence: {}", known_revisions.get(1));
    println!("After merge, client 2 sequence: {}", known_revisions.get(2));
    println!(
        "Our history covers peer after merge: {}",
        known_revisions.covers(&peer_version)
    );

    println!(
        "Knows the example revision: {}",
        known_revisions.contains(example_revision)
    );
    let missing_revision = RevisionId { replica: 2, seq: 2 };
    println!(
        "Knows client 2 revision 2: {}",
        known_revisions.contains(missing_revision)
    );

    // Capture the writer's history before allocating the new revision's ID.
    let context = known_revisions.clone();
    let file_seq = known_revisions.increment(1);
    let file_revision = FileRevision {
        is_deleted: false,
        id: RevisionId {
            replica: 1,
            seq: file_seq,
        },
        path: String::from("notes.txt"),
        blob_id: String::from("example-blob"),
        context,
    };

    println!("File: {}", file_revision.path);
    println!("File revision: {:?}", file_revision.id);
    println!("Blob: {}", file_revision.blob_id);
    println!(
        "Based on client 1 sequence: {}",
        file_revision.context.get(1)
    );
    for (replica, seq) in file_revision.context.entries() {
        println!("Context entry: client {}, sequence {}", replica, seq);
    }

    let earlier_revision = FileRevision {
        is_deleted: false,
        id: example_revision,
        path: String::from("notes.txt"),
        blob_id: String::from("earlier-example-blob"),
        context: VersionVector::new(),
    };
    println!(
        "New file revision supersedes earlier revision: {}",
        file_revision.supersedes(&earlier_revision)
    );

    let mut file_index = FileIndex::new();
    file_index.add_revision(earlier_revision)?;
    file_index.add_revision(file_revision.clone())?;
    let inserted_duplicate = file_index.add_revision(file_revision)?;
    println!("Stored revisions: {}", file_index.len());
    println!("Inserted duplicate revision: {}", inserted_duplicate);

    let current_revisions = file_index.current_revisions("notes.txt");
    println!(
        "Current revisions for notes.txt: {}",
        current_revisions.len()
    );
    for revision in current_revisions {
        println!("Current revision ID: {:?}", revision.id);
    }

    println!("Local storage demo:");
    let mut store = LocalStore::open(Path::new("data"), 1)?;
    let mut created_sample_revision = false;
    if store.current_revisions("notes.txt").is_empty() {
        store.write("notes.txt", b"hello world")?;
        created_sample_revision = true;
    }
    println!("Created sample revision: {}", created_sample_revision);
    for path in store.list() {
        println!("Stored file: {}", path);
    }

    for revision in store.current_revisions("notes.txt") {
        println!("Current sample revision: {:?}", revision.id);
        if revision.is_deleted {
            println!("Sample has a deletion revision.");
        }
    }
    if store.list().contains(&String::from("notes.txt")) {
        let contents = store.read("notes.txt")?;
        println!("Read sample bytes: {}", contents.len());
    } else {
        println!("Sample is deleted; keeping its saved history.");
    }

    Ok(())
}
