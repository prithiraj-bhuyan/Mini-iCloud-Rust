# Mini iCloud

A Rust file storage and sync project inspired by iCloud Drive. The goal is to
keep a folder in sync between two clients through one server, while preserving
conflicting edits and preventing incomplete uploads from becoming visible.

The backend now stores immutable blobs and revision metadata, serves file
operations over HTTP, and synchronizes independent stores while preserving
conflicts. Local edits and imported batches are committed atomically in SQLite.
Clients can sync manually or run a Tokio background worker with pause/resume
controls. Linked working folders import native edits and apply received files
with checkpoints and recovery archives. The browser demo is still to come.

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
on one computer using a server process and two client folders. Server replication
and accounts are outside the initial scope. A browser demo will be added after
the Rust backend is complete and tested.

## Planned browser demo

Build the full Rust backend first, continuing one small piece at a time. Add a
basic HTML/CSS/JavaScript interface at the end. The interface will use the same
backend operations as the command-line clients; storage, conflict handling, and
sync rules will stay in Rust.

The demo should support uploads, file and folder views, text editing, deletion,
and drag-and-drop where practical. Two tabs will represent separate clients,
with separate local folders, revision histories, and sync state. They must show
actual synchronization rather than two views of the same server state.

Design backend operations so both interfaces can list files and revisions,
read content, save edits, delete files, resolve conflicts, and inspect sync status.
Provide per-client pause/resume controls and activity events so the demo can show
offline edits, catch-up, and conflict resolution. The backend file operations,
status, and pause/resume controls are implemented. The browser interactions and
activity feed remain to be built. Folder upload is a sequence of file operations,
not a folder-wide transaction.

## Current structure

```text
Mini iCloud Project/
    Cargo.toml       Package name, Rust edition, and future dependencies
    README.md        Scope, build order, and run instructions
    .gitignore       Generated files and local runtime data to exclude from Git
    src/
        blob_store.rs  Content-based IDs, staged writes, and verified reads
        blob_store/
            tests.rs  Storage, validation, corruption, and concurrent-write tests
        local_store.rs  Shared local storage setup and recovery
        local_store/
            tests.rs  Recovery, reads, conflicts, and damaged-blob tests
        cli.rs       Local terminal commands
        protocol.rs  HTTP request and response types
        server.rs    Tokio HTTP server and conditional edits
        server/
            tests.rs  Real-network, concurrency, failure, and timeout tests
        network_client.rs  Reusable asynchronous HTTP client
        network_cli.rs  Server, remote, sync, and node commands
        sync.rs      Causal push/pull exchange and sync controls
        sync/
            tests.rs  Multi-store convergence, retries, batching, and controls
        node.rs      HTTP service plus a background sync worker
        folder.rs    Working-folder reconciliation and explicit choices
        folder/
            tests.rs  Native files, recovery, containment, and background clients
        folder_fs.rs Directory handles, scans, and recovery archives
        folder_state.rs Persistent checkpoints and apply journal
        main.rs      Program entry point
        revision.rs  Origin and sequence number identifying a revision
        metadata_store.rs  SQLite connection and revision tables
        file_path.rs  Validation of relative file names
        file_path/
            tests.rs  Accepted and rejected file names
        file_index.rs  In-memory revision history and duplicate checks
        file_index/
            tests.rs  Duplicate handling and current-version selection tests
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

Expected output with a fresh database:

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
Context entry: client 1, sequence 2
Context entry: client 2, sequence 1
New file revision supersedes earlier revision: true
Stored revisions: 2
Inserted duplicate revision: false
Current revisions for notes.txt: 1
Current revision ID: RevisionId { replica: 1, seq: 3 }
Local storage demo:
Created sample revision: true
Stored file: notes.txt
Current sample revision: RevisionId { replica: 1, seq: 1 }
Read sample bytes: 11
```

The first examples demonstrate version vectors and revision selection in memory.
Their placeholder blob IDs are never persisted. The final local-storage demo uses
`LocalStore` to open `data/`, create `notes.txt` only if missing, and read its bytes.
It uses the saved client ID and allocates revision sequences in SQLite.

On a fresh database the sample revision is `(1, 1)`. On another run,
`Created sample revision` is false and the same revision is read. Existing file
contents are preserved, and conflicted files return an error rather than being
overwritten. The sample output assumes the initial `hello world` contents.

The command creates `data/blobs` and `data/metadata.sqlite` relative to the working
directory. `/data/` is excluded from Git. No server is started and no user folders
are read or synced. Dependencies and server/client commands will be documented
as they are added.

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

## In-memory file index

`FileIndex` keeps a vector of immutable revision records, including old and
concurrent revisions. `len` counts the full history, not the number of paths or
current versions. `current_revisions(path)` borrows the records for that path
that no stored revision supersedes. A missing path returns an empty vector.
Multiple results mean concurrent edits, so no version is silently chosen over
another. Result order follows stored history and does not rank revisions.
This query does not delete old records or access file contents.

`add_revision` returns `Ok(true)` for a new record and `Ok(false)` for an identical
record already stored. Reusing an ID with different metadata returns an error
without changing the index. Sequence zero and a context that includes its own
revision are also rejected. These checks do not yet validate paths, blob
existence, or the completeness of the revision's dependencies.

Adding a record does not update a version vector or write any file. Sync code
will manage applied-history prefixes separately, so receiving a later record
alone cannot make the client claim it has received all earlier revisions.

Eight file-index tests in `src/file_index/tests.rs` cover duplicate delivery,
reused IDs, invalid metadata, out-of-order records, concurrent edits, resolution,
and separate file paths. The index can store records out of order, but this does
not mark their dependencies as received or their blobs as available. The sync
and publication layers still need to enforce those requirements. There are now
24 metadata unit tests across those three modules.

## Blob storage

`BlobStore` owns the path to its storage directory. Its constructor creates
missing directories and returns an I/O error if initialization fails. Opening
an existing directory does not clear or rewrite it.

`BlobStore::id_for` borrows a byte slice and returns its SHA-256 digest as a
64-character lowercase hexadecimal string, using the `sha2` crate. The ID depends
on the contents, not the original filename or client. This computes a name only;
it does not save a blob. The example hashes `hello world` in memory. Cargo will
fetch the new dependency and update `Cargo.lock` when it is next built.

`put` stages bytes in a `tempfile::NamedTempFile` inside the blob directory,
writes them completely, and calls `sync_all` on the staged file. It then creates
a hard link at the final hash-based name. A hard link adds a second name for the
same file; it does not copy bytes or replace an existing destination. This keeps
incomplete writes out of the final name and handles competing writers through
the filesystem operation rather than a check-then-create sequence.

If the destination already exists, its bytes must match exactly. A mismatch
returns an error without overwriting the existing blob. The temporary name is
removed, then the containing directory is synchronized before returning the ID.
An error after linking may leave a valid final blob; retries remain safe. A
process crash can leave an unused temporary file, which is not a published blob.

This implementation targets trusted local macOS/Linux directories on filesystems
that support hard links and directory synchronization. It currently takes all
bytes in memory and does blocking I/O; a future async server must run it outside
its async worker threads. Directory initialization durability, cleanup of crash
leftovers, revision publication, and crash tests still need separate work.
Storing a blob does not commit any metadata or make it a current file revision.

`get(blob_id)` accepts exactly 64 lowercase hexadecimal characters before
joining an ID to the storage root. This rejects absolute paths, separators,
and parent-directory traversal in the supplied ID. The storage directory itself
is assumed to be trusted, not modified by other applications or untrusted users.
It reads the bytes and verifies their SHA-256 digest before returning them.
Malformed IDs return `InvalidInput`, missing files return `NotFound`, and changed
contents return `InvalidData`. Binary data stays a `Vec<u8>`; it is not decoded
as text. Reads currently load the entire blob into memory.

Ten blob-store tests in `src/blob_store/tests.rs` use isolated temporary
directories. They cover reopening storage, a known SHA-256 digest, binary and
empty data, repeated writes, two concurrent writers, invalid IDs, missing blobs,
corrupted reads, and refusing to overwrite unexpected existing contents. There
are now 128 tests in total, including the version-vector entry snapshot test. The concurrent-write test uses two threads and a
barrier to begin their writes together. These tests do not simulate process
crashes or power loss; those remain separate work.

## Persistent metadata

`MetadataStore::open` creates or opens `data/metadata.sqlite`. The demo initializes
the data directory through `BlobStore` first. SQLite is provided through the
`rusqlite` crate with its bundled feature, so no separate database server is needed.

The tables are created together in a transaction. `revisions` holds each revision's
ID, path, and blob ID. `revision_context` holds one row per entry in its history
vector, linked back to the revision with a foreign key. A revision ID is unique
across all paths. Sequence numbers use decimal text because SQLite integers are
signed, while our revision sequences are `u64`. Save/load code
converts these values explicitly; SQL text order is not revision order.

`revision_count` is a test helper for checking the number of saved rows.
Opening an existing database does not clear it. The demo now saves and loads one
sample revision; the earlier in-memory examples are not persisted. Persistent
replica identities, local commits, networking, and working folders are implemented.
Database calls run outside Tokio's async workers. Recovery tests cover interrupted
application phases; hardware power-loss testing remains outside the current checks.

`VersionVector::entries()` returns an owned vector of `(replica, sequence)` pairs
in replica-ID order. The database save code will use these pairs to write the
context rows. Modifying the returned vector does not change the original
history. A focused unit test covers that isolation and the ordering.

The metadata-store tests check that revisions and their contexts survive reopening,
duplicate IDs cannot overwrite records, and a failed context insert rolls back the
whole revision. The rollback test uses a temporary SQLite trigger to force an error
on the second context entry, then removes it and checks that a retry succeeds.

`VersionVector::from_entries` rebuilds a vector from saved `(replica, sequence)`
pairs. It keeps the largest sequence for each replica and omits zeros. These
pairs describe already known prefixes; this method does not check whether the
corresponding revision records are present. Tests cover duplicate entries, zeros,
and restoring the full `u64` range without repeated increments.

`MetadataStore::load_revisions` reads all saved revisions and rebuilds each
context with `VersionVector::from_entries`. A read transaction keeps the revision
rows and context rows in one consistent snapshot. Invalid sequence text returns
an error instead of being replaced with zero. The returned records have no
guaranteed causal order; rebuilding the file index will use its order-independent
revision logic. This method loads metadata only, not file bytes or a sync clock.

Loading tests compare complete revisions after reopening, including empty and
nonempty contexts. They cover the largest replica and sequence numbers and
malformed sequence text in both tables. After repairing deliberately damaged
values, a later read must succeed with the original records.

At startup the example now loads saved metadata and passes each record through
`FileIndex::add_revision` to rebuild a separate index. Its checks reject zero
sequences and contexts containing their own revision ID. Current versions are
then derived from the restored history, keeping concurrent edits. A test checks
that two concurrent edits remain current after closing and reopening the database.
`LocalStore::open` verifies all referenced blobs and rebuilds the known version
vector from complete histories. The demo reads `notes.txt` through this store.

When `notes.txt` is missing, the demo uses the initialized local owner to commit a
revision for `notes.txt`, pointing to the already stored `hello world` blob.
For a fresh owner this revision is `(1, 1)`. The revision, context, and local
counter are saved together before the record is added to the live index. If
metadata insertion fails, the live index is unchanged; the complete unreferenced
blob may remain.
This ordering avoids publishing metadata before its blob has been stored. The
blob and database are separate storage operations, not one shared transaction.

On a second run, `Created sample revision` is false and the same current sample
revision is printed. The demo uses the persistent allocator rather than a fixed
revision ID.

A storage integration test saves a blob and its revision, closes both stores,
reopens them, and rebuilds the file index. It then reads the original bytes using
the blob ID recovered from the current revision. This checks normal restart
recovery across both stores; it does not simulate a crash or power loss.

The `local_replica` table holds this database owner's replica ID and last
committed local sequence. Its `singleton` key must be 1, so only one owner row
can exist. `last_seq` is text to preserve the full `u64` range. Initialization
accounts for existing demo revisions rather than resetting their sequence.
A local commit saves its revision and advances `last_seq` in the same transaction,
so a failed edit does not consume a sequence number. Each client
will use its own database and a distinct replica ID.

`MetadataStore::initialize_replica(initial_replica)` returns the saved owner and
last local sequence. The supplied ID is used only when the owner row is absent;
a later call preserves the stored ID. First setup parses sequences of existing
revisions from that replica and saves their numeric maximum, or zero if none
exist. Other replicas do not affect this local counter. An immediate transaction
serializes this setup with other writers. The counter is not a sync version
vector and does not prove that earlier records are present. The demo now calls
this method before publishing its sample. Existing databases with the old sample
revision initialize at sequence 1 rather than reusing that ID.

Replica-initialization tests cover preserving the owner after reopening, numeric
sequence ordering (`10` is newer than `9`), ignoring other replicas' sequences,
and preserving `u64::MAX`. A malformed saved sequence must leave the owner table
empty so setup can be retried after repair. Large sequences in these tests are
boundary fixtures, not evidence that the earlier revision records are present.

`commit_local_revision(path, blob_id, context)` allocates the next local ID,
saves the revision and its context, and advances `last_seq` in one immediate
transaction. It returns the revision only after commit. An error rolls back the
metadata and counter together. A stale local context or exhausted `u64` counter
is rejected. The caller must initialize the owner, store the blob first, and
supply an accurate known history; this method does not check blob availability
or verify the existence of all revisions summarized by the context.

`commit_local_revision` uses `insert_revision_rows`, a private helper that writes
rows without committing. The tests also use it through a fixture-only
`insert_revision` method, compiled only for tests. Fixture insertion does not
update the local counter. The demo updates its in-memory index only after
`commit_local_revision` succeeds. A separate receive path will be added for sync.

Local-commit tests check consecutive IDs across reopening, context-insert and
counter-update failures, stale or future local context, and sequence exhaustion.
Failed writes must leave the saved history and counter unchanged, and retries
must use the same next sequence. These tests exercise metadata transactions;
blob availability remains the caller's responsibility.

## Local file operations

`LocalStore` owns the blob store, metadata connection, revision index, and saved
replica ID. `LocalStore::open(root, initial_replica)` creates or opens `blobs/`
and `metadata.sqlite` under that root. It loads all revision records, checks
that each referenced blob exists and matches its hash, rebuilds the index, and
initializes or recovers the saved owner. Errors stop opening the store rather
than silently dropping damaged records. Verification currently reads whole
blobs, including older revisions.

The demo now uses `LocalStore` for its real storage operations. Opening also
rebuilds a version vector from complete per-replica histories and checks that
saved contexts are covered by those histories.

`LocalStore::read(path)` returns the bytes of the single current revision. A
missing path returns a file-not-found error; concurrent current revisions return
a conflict error. It does not choose a conflict winner. The blob read checks
the content hash again, so damage after opening the store is also detected.
Paths are looked up in revision metadata, not joined to a filesystem directory.

Local-store tests cover empty storage, saved owner recovery, binary reads of the
latest revision, concurrent-version errors, missing blobs, and damage after the
store is opened. Recovery fixtures save metadata directly; write tests use the local write operation. Run them with `cargo test local_store::tests`.

`LocalStore::write(path, contents)` stores the blob, commits a revision using the
current known history, then updates the in-memory index and version vector. It
creates a new file or replaces its single current version. Empty paths and
conflicted files return errors before storing bytes. Conflict resolution is
an explicit operation. Paths are logical metadata names. Working-folder mapping
adds directory-handle checks, collision detection, and recovery journals.

Opening sorts records by replica and numeric sequence and requires each replica's
history to begin at 1 with no gaps. Only those verified prefixes become the known
version vector. Contexts must be covered by the saved histories, and the owner's
counter must match its restored prefix. Failed metadata commits leave memory
unchanged; a complete unreferenced blob may remain. The caller should use one
LocalStore owner for a storage root; coordination between independent processes
and stale browser edits is not implemented by this operation.

Local-write tests cover binary and empty files, updates, global sequences across
paths, and continuing after reopening. Failed blob writes and failed metadata
commits must preserve the live index, known history, and counter. Recovery tests
reject initial or middle gaps, missing context history, and inconsistent owner
counters. Conflicted writes and empty paths must fail before storing new blobs.

`LocalStore::current_revisions(path)` exposes borrowed metadata for the current
versions without allowing callers to change the stored records. The demo uses
this to check whether its sample exists and print the saved revision ID. The
blob directory accessor and raw metadata count are compiled only for tests,
where they support storage assertions.

`LocalStore::list()` returns sorted file paths, with each path appearing once.
The index gathers the paths, sorts them, and removes adjacent duplicates. Older
revisions and concurrent versions do not produce duplicate file entries. A
conflicted file remains visible; `current_revisions(path)` exposes its versions.
The demo prints each returned path as `Stored file: ...`.

The listing test starts with an empty store, adds concurrent versions and local
updates, then checks that paths are sorted and unique before and after reopening.
The conflicted file stays visible with both current versions.

`read_version(path, id)` reads one current version so a caller can inspect each
side of a conflict. IDs that are absent, superseded, or belong to another path
return an error. `resolve(path, chosen_id)` requires a conflicted file and a
current choice. It saves a new revision with the chosen bytes and the complete
known history as its context. That revision supersedes all versions currently
known for the path; the older records and blobs remain stored.

Normal writes and resolution share the private `save_contents` publication
method, keeping blob storage, metadata commit, and in-memory updates in one
place. Resolution currently selects existing bytes; manually combining versions
and checking a browser's previously displayed revision set will be added when
the user-facing editing flow is implemented.

Conflict-resolution tests choose either side and check recovery after reopening.
They verify that old records remain stored while only the new resolution stays
current. Invalid choices, failed commits, and damaged chosen blobs must preserve
the conflict and local counter. A retry after a failed commit uses the same next
revision ID.

File paths use slash-separated relative names, such as `notes.txt` or
`photos/trip.jpg`. `file_path::validate` rejects empty names, absolute paths,
empty components, `.` and `..`, backslashes, colons, and control characters.
Spaces, hidden names, and Unicode are accepted without rewriting their spelling.
Local writes validate before storing bytes; recovery validates saved paths too.
These are name checks only. The working-folder adapter separately blocks
symlinks, file/directory conflicts, and ambiguous filesystem names. The reserved
`.mini-icloud` control directory cannot be used as a logical file path.

Path tests cover accepted relative names and rejected traversal, absolute names,
empty components, unsupported separators, and control characters. Store tests
check that invalid writes create no blobs or revisions and consume no sequence.
Recovery rejects an invalid saved path without silently rewriting its record.

## Deletion revisions

`FileRevision::is_deleted` distinguishes a normal file revision from a deletion
record, also called a tombstone. Existing revisions set it to false. SQLite
stores the flag as 0 or 1. Opening an older database adds the column with a
default of 0, preserving its saved files. The new flag is saved and loaded with
the rest of the metadata. Delete operations, reads, listing, recreation, and
conflict resolution now use the flag.

A deletion retains the previous file's blob reference and records the writer's
current causal context. It marks the file as deleted without removing stored
bytes or history.
Keeping that history lets an offline peer distinguish a deletion from a file
it has not received yet. Blob cleanup is outside the initial scope.

`LocalStore::delete(path)` creates a tombstone and advances the local sequence
in the same transaction. Missing files, invalid paths, and conflicted files are
rejected. Repeating a delete returns file-not-found and consumes no sequence.
Read and list hide files whose current revisions are all tombstones. Metadata
inspection still returns those revisions for later synchronization.

A concurrent deletion and edit remain a visible conflict. `resolve` can choose
the edit or the deletion, saving a new revision that supersedes both. Two
concurrent deletions both mean the file is absent. A later explicit `write`
can recreate a deleted file and includes the tombstones in its context.
The original setup demo preserves deleted samples instead of recreating them.

Deletion tests cover save/reopen/recreate, old revisions arriving after deletes,
concurrent edits and deletes, failed transactions, damaged retained blobs, and
upgrading an older database. All referenced blobs remain required during recovery;
there is no history compaction or garbage collection yet.

## Local terminal commands

Run without arguments for the original setup demo. To use the local storage API:

```bash
cargo run -- local data 1 list
cargo run -- local data 1 write notes.txt "hello world"
cargo run -- local data 1 read notes.txt
cargo run -- local data 1 versions notes.txt
cargo run -- local data 1 delete notes.txt
cargo run -- local data 1 write notes.txt "restored notes"
```

Each command opens and recovers the store, so separate invocations also exercise
normal restart recovery. The number after the storage folder is the initial
replica ID; an existing store keeps its saved owner. `read` prints raw bytes
without adding a newline. `write` currently takes text from a terminal argument;
the Rust API accepts arbitrary bytes.

For a conflicted path, inspect the versions and use an origin and sequence from
that output:

```bash
cargo run -- local data 1 read-version notes.txt 2 7
cargo run -- local data 1 resolve notes.txt 2 7
```

These example IDs must match an actual current version. A deletion has no readable
file bytes but can be selected by `resolve`. Files from different replicas are exchanged by the separate `sync` and `node`
commands; local commands do not sync by themselves.

## Section checkpoints

After each section, run the checks, then commit before starting the next section:

```bash
cargo fmt
cargo test
cargo clippy --all-targets
```

The local storage section now includes reads, writes, listing, deletion,
recreation, and explicit conflict resolution. Networking now exposes these operations through a Tokio HTTP server and reusable
Rust client. Sync now exchanges verified blobs and causal revision batches,
with retries, catch-up, and pause/resume. Working-folder integration is also implemented. The browser demo comes next.

## HTTP networking

The networking section adds a Tokio server, a reusable asynchronous Rust client,
conditional writes and deletes, graceful shutdown, and ten networking tests.
See [NETWORKING.md](NETWORKING.md) for the two-terminal demo, protocol, limits,
and concurrency behavior. The initial Cargo run will fetch the new dependencies
and update `Cargo.lock`.

Run `cargo run -- serve data/server 100 127.0.0.1:7000` to start a server.
Remote calls use `cargo run -- remote <server-url> '<JSON-request>'`.
The original no-argument demo and `local` commands remain available.
Networking and sync are implemented. See [SYNCING.md](SYNCING.md) for manual and
background multi-client demos. Working-folder integration is implemented; see [FOLDERS.md](FOLDERS.md).

Version vectors use arrays of `(replica, sequence)` pairs on the network, rather
than JSON objects with numeric keys. This also decodes correctly inside tagged
response enums. The in-memory map and SQLite rows are unchanged.

## Store synchronization

Sync preserves original revision IDs, verifies blob contents, and publishes
causal batches atomically. Duplicate transfers do not allocate new IDs. Imported
peer edits do not advance the receiver's own sequence; recovering its own older
origin does advance that counter safely. Full prefix and causal-context checks
prevent missing dependencies from being advertised as received.

Use `cargo run -- sync <folder> <replica> <server-url>` for one exchange, or
`cargo run -- node <folder> <replica> <IP:port> <server-url>` for an HTTP API with
background syncing. [SYNCING.md](SYNCING.md) explains conflicts, offline edits,
restart recovery, limits, and the pause/resume controls.

## Real working folders

Nodes accept an optional working-folder argument and reconcile it before and
after network sync. Native changes become local revisions; received changes
are materialized without a feedback loop. Blocked files remain untouched until
resolved, and replaced/deleted native files are retained in a recovery archive.
See [FOLDERS.md](FOLDERS.md) for the three-terminal demo, manual commands, HTTP
choices, safety limits, and recovery behavior. Folder and storage roots must be
separate. This section adds `cap-std`, Unicode normalization, and Unix flags;
Cargo will update the lockfile when the checks are run.
