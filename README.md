# Mini iCloud

A Rust file storage and sync project inspired by iCloud Drive. The goal is to
keep a folder in sync between two clients through one server, while preserving
conflicting edits and preventing incomplete uploads from becoming visible.

This project is being built step by step. The current code checks that
the Rust project is set up and allocates an example revision ID by advancing
a version vector. It also demonstrates merging knowledge from a peer and building
a file revision record. Storage,
synchronization, and networking are not implemented yet.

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
        file_revision.rs  File path, blob reference, and revision history
        file_revision/
            tests.rs  Replacement and concurrent-edit tests
        version_vector.rs  Known revision sequences for each replica
        version_vector/
            tests.rs  Version-vector behavior and merge-law tests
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
Known sequence for client 1: 1
Our history covers peer before merge: false
Peer history covers ours before merge: true
After merge, client 1 sequence: 2
After merge, client 2 sequence: 1
Our history covers peer after merge: true
Knows the example revision: true
Knows client 2 revision 2: false
File: notes.txt
File revision: RevisionId { replica: 1, seq: 3 }
Blob: example-blob
Based on client 1 sequence: 2
New file revision supersedes earlier revision: true
```

The example uses client ID 1 and allocates its next sequence in memory. Persistent
client identities and revision storage will be added later. The version vector now
supports creating an empty value, reading entries, incrementing a sequence, and
merging known prefixes with a maximum per replica, and checking whether a revision
is covered by a known prefix. Revision sequences start at 1; sequence zero is
not a valid revision. The peer example starts with
client 1 at sequence 2 and client 2 at sequence 1. Merging summaries does not
transfer file contents or revision records; the later sync layer must ensure
those revisions are available before advertising them as known. Restarting this
setup example resets its in-memory state; it must not be used as a persistent
revision allocator yet.

No server is started and no user files are read or synced by this command yet.
Dependencies and server/client commands will be documented as they are added.

## Comparing histories

`contains` checks one revision ID. `covers` checks whether one vector includes
every revision summarized by another. If both vectors cover each other, they
represent the same history. If neither covers the other, the histories are
concurrent. Later, revisions of the same file will carry history information so
we can distinguish a later edit from a concurrent edit. Comparing two clients'
current histories alone does not establish that a particular file has a conflict.

## Tests

Run all unit tests with:

```bash
cargo test
```

The ten tests cover empty histories, independent sequences, merging newer and
older information, merge order and grouping, duplicate delivery, revision
membership, history comparison, and sequence exhaustion. Tests live in
`src/version_vector/tests.rs` and use Rust's built-in test tools. The sequence
exhaustion test intentionally expects a panic instead of allowing ID reuse.

Six more tests in `src/file_revision/tests.rs` check later edits by the same or
another client, independent edits, different file paths, duplicate revisions,
and a new edit that resolves two conflicting revisions. These tests compare
metadata only; they do not perform storage or network operations.

## File revision records

A `FileRevision` identifies a revision, its relative file path, the blob containing
its bytes, and the history the writer knew before the edit. The `context` excludes
the revision's own ID. Later, it will tell us whether an edit knew about an earlier
revision of the same file, or whether the revisions were made independently.

The current example uses `notes.txt` and a placeholder blob ID, `example-blob`.
It does not read or write that file, create a blob, or publish the revision.
Path validation and blob storage will be added before accepting real uploads.

`FileRevision::supersedes` checks whether an edit replaces an earlier revision:
both must use the same path, and the edit's context must include the earlier ID.
For example, a `notes.txt` revision (1, 3) with context {1: 2} supersedes revision
(1, 1) of `notes.txt`, but does not replace a revision of another file. This only
compares metadata; it does not remove records or blobs. Independent revisions of
the same path must both be retained when neither supersedes the other.
