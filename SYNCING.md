# Syncing

Each client has its own storage root and replica ID. A hub stores revisions from
all clients. Sync preserves original IDs and contexts, so an offline edit stays
an edit from its original client. Receiving it does not allocate another ID.
Use distinct IDs for independent stores. A replacement copy may recover its own
old history only when the original writer is no longer used.

## One sync cycle

1. Ask the peer for its known version vector.
2. Export missing local revisions in causal batches of at most 64 records.
3. Ask which referenced blobs the peer lacks and upload only those blobs.
4. Import the revision batch and wait for its committed acknowledgment.
5. Pull missing peer revisions, download their missing blobs, and import them.

A receiver checks IDs, paths, consecutive sequences, causal dependencies, and
blob hashes. Contexts must include the dependencies of every revision they
claim to have seen. Reusing an ID with different metadata is rejected when
that record is offered for import. Independent stores must never share an ID;
version-vector summaries rely on that global identity rule.

Blobs are stored before their revisions. A batch is validated against copies of
the index and clock, then committed in one SQLite transaction. Memory changes
only after commit. A failed batch cannot advance the advertised clock. Complete
unreferenced blobs may remain and can be reused on retry.

Identical records can arrive again without changing state. If an acknowledgment
is lost, the next summary reveals committed prefixes; repeated records also
remain harmless. A push or pull is a sequence of batch commits, not one
transaction covering an entire multi-client sync.

## Manual two-client demo

Start the hub in one terminal:

```bash
cargo run -- serve data/hub 100 127.0.0.1:7000
```

In another terminal, create independent edits before either client syncs:

```bash
cargo run -- local data/client-a 1 write notes.txt "Alice's notes"
cargo run -- local data/client-b 2 write notes.txt "Bob's notes"
cargo run -- sync data/client-a 1 http://127.0.0.1:7000
cargo run -- sync data/client-b 2 http://127.0.0.1:7000
cargo run -- sync data/client-a 1 http://127.0.0.1:7000
cargo run -- local data/client-a 1 versions notes.txt
cargo run -- local data/client-b 2 versions notes.txt
```

With fresh folders both clients show `(1, 1)` and `(2, 1)`. A normal read returns
a conflict. Choose Bob's version and distribute that resolution:

```bash
cargo run -- local data/client-a 1 resolve notes.txt 2 1
cargo run -- sync data/client-a 1 http://127.0.0.1:7000
cargo run -- sync data/client-b 2 http://127.0.0.1:7000
cargo run -- local data/client-b 2 read notes.txt
```

Use actual IDs from `versions` when reusing existing folders. To try deletion:

```bash
cargo run -- local data/client-a 1 delete notes.txt
cargo run -- sync data/client-a 1 http://127.0.0.1:7000
cargo run -- sync data/client-b 2 http://127.0.0.1:7000
cargo run -- local data/client-b 2 list
```

The file disappears from the normal list, but its tombstone and older records
remain. Restarting the clients keeps that state. A later explicit write recreates
the file with a context that includes its deletion.

One cycle pushes this client's changes before pulling the peer's. A different
client must sync again to see edits uploaded after its last cycle. Background
nodes perform these cycles repeatedly.

## Background nodes

For a separate live demo, use three terminals:

```bash
# Terminal 1: hub
cargo run -- serve data/live-hub 200 127.0.0.1:7100

# Terminal 2: client A
cargo run -- node data/node-a 11 127.0.0.1:7101 http://127.0.0.1:7100

# Terminal 3: client B
cargo run -- node data/node-b 12 127.0.0.1:7102 http://127.0.0.1:7100
```

Each node exposes the normal HTTP file API and syncs with the hub every second.
Both tasks share one store and one mutex. Local operations and imports are
serialized, but no store lock is held while waiting for a network response.
Filesystem and SQLite work runs on Tokio's blocking pool.

Use a fourth terminal to edit A and then inspect B:

```bash
cargo run -- remote http://127.0.0.1:7101 '{"action":"write","path":"demo.txt","contents":[104,105],"expected":[]}'
cargo run -- remote http://127.0.0.1:7102 '{"action":"read","path":"demo.txt"}'
```

The bytes spell `hi`. Allow a few cycles before reading B. For an existing path,
use the current IDs from `versions` as the expected set, as in NETWORKING.md.
Do not run a second process against a node's storage root while it is serving;
use its HTTP API for edits.

## Pause, resume, and status

```bash
cargo run -- remote http://127.0.0.1:7101 '{"action":"set_sync_paused","paused":true}'
cargo run -- remote http://127.0.0.1:7101 '{"action":"sync_status"}'
cargo run -- remote http://127.0.0.1:7101 '{"action":"set_sync_paused","paused":false}'
cargo run -- remote http://127.0.0.1:7101 '{"action":"sync_now"}'
```

Pause prevents new cycles; an already running cycle may finish. Local edits still
work while paused. Resume wakes the worker immediately. `sync_now` wakes it too,
but does not override pause or wait for completion. Poll `sync_status` for the
paused/running flags, last report, and last error. A hub has no background worker
and reports a null status.

The report counts newly imported revisions and transferred blobs in each
direction. Repeated file contents use one blob. An idle cycle transfers no blob
contents or revision records, though it still exchanges small summaries. A cycle
processes at most 128 batches per direction; `more: true` means a later cycle
should continue.

Outages leave local edits stored. A background node records the error and tries
again on the next interval, without accumulating missed timer ticks. Manual
`sync` returns the error so it can be retried. Ctrl+C shuts down the HTTP server
and stops its background loop. An in-flight blocking commit may still finish;
it remains atomic and can be recognized on the next run.

## Sync requests

| Action | Purpose |
| --- | --- |
| `summary` | Read the complete known-prefix vector |
| `changes` | Export a causal batch after a supplied `known` vector |
| `missing_blobs` | Check a batch of referenced blob IDs |
| `get_blob` | Fetch complete verified bytes |
| `put_blob` | Store bytes only if their hash matches the supplied ID |
| `import` | Atomically import a causal revision batch |
| `sync_status` | Inspect the background worker |
| `set_sync_paused` | Pause or resume future cycles |
| `sync_now` | Request a cycle without changing pause state |

Known vectors are arrays of `[replica, sequence]` pairs. The network's 1 MiB blob
and 8 MiB JSON message limits still apply. This implementation keeps full history
and uses simple in-memory scans, not a compacted or indexed sync log. It transfers
whole files. Working-folder import and materialization are described in [FOLDERS.md](FOLDERS.md).
The Cirrus browser UI is described in [BROWSER_DEMO.md](BROWSER_DEMO.md).

## Checks

```bash
cargo fmt
cargo test sync::tests
cargo test
cargo clippy --all-targets
```

Tests cover independent edits, conflicts, resolution, deletion, recreation,
130-revision catch-up, blob deduplication, restart recovery, peer outages,
HTTP pause/resume, invalid batches, bad hashes, rollback, and causal ordering.

Linked nodes can append a working-folder argument to the `node` command. Their
background task scans local edits before sync and applies received revisions
afterward, even while network sync is paused. See [FOLDERS.md](FOLDERS.md).
