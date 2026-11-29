# Mini iCloud

A Rust file storage and sync project inspired by iCloud Drive. The goal is to
keep a folder in sync between two clients through one server, while preserving
conflicting edits and preventing incomplete uploads from becoming visible.

This project is being built step by step. The current code checks that
the Rust project is set up and prints an example revision ID. Storage, synchronization, and networking are not
implemented yet.

## What we will build

- One server that stores complete file contents and their revision metadata.
- Two command-line clients, each using its own local folder.
- Tokio tasks for client connections and file transfers.
- CRDT revision metadata to identify edits made independently and keep both
  versions until the user resolves the conflict.
- Atomic publication: readers see a complete committed revision, never a
  partially uploaded file.
- Persistent state so a restart does not reuse revision identities or forget
  accepted changes.

Files will be stored as immutable blobs. A separate metadata record will say
which revisions belong to each path. We will keep that metadata in SQLite
transactions and store each blob completely before publishing a reference to it.
The file storage and database are separate, so their ordering and crash recovery
need explicit handling.

If two clients edit the same file offline, the CRDT metadata will preserve both
revisions. We will report the conflict rather than silently discard a revision.
File contents such as PDFs and videos will not be merged automatically. Local
edits can happen offline; publishing them to the server requires a connection.

## Build order

1. Set up the Cargo package and entry point.
2. Define file revisions, replica IDs, and version-vector behavior.
3. Store and read immutable blobs locally.
4. Add persistent metadata and atomic revision publication.
5. Add the Tokio server and a client with explicit upload and download commands.
6. Add folder synchronization and conflict handling.
7. Test concurrent edits, interrupted transfers, and restart recovery.
8. Add automatic folder monitoring or chunked transfers if time permits.

We will start with manual sync and whole-file transfers. The first demo can run
on one computer using a server process and two client folders. Server replication,
accounts, and a graphical interface are outside the initial scope.

## Current structure

```text
Mini iCloud Project/
    Cargo.toml       Package name, Rust edition, and future dependencies
    README.md        Scope, build order, and run instructions
    .gitignore       Generated files and local runtime data to exclude from Git
    src/
        main.rs      Program entry point
        revision.rs  Origin and sequence number identifying a revision
```

New modules will be added when we implement them, rather than creating empty
files in advance. Code will use explicit types, simple control flow, and small
functions. Shared helpers and abstractions will be introduced only when useful.

## Run the current code

Install the Rust toolchain if it is not already available. In a terminal:

```bash
cd '/Users/prithirajbhuyan/Desktop/Projects/Rust/Mini iCloud Project'
cargo run
```

Expected output:

```text
Mini iCloud: project setup is ready.
Example revision: RevisionId { replica: 1, seq: 1 }
```

The example ID is hard-coded for this setup step. Revision allocation and persistent
client identities will be added later.

No server is started and no user files are read or synced by this command yet.
Dependencies and server/client commands will be documented as they are added.
