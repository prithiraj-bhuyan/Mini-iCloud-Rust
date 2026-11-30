# Networking

This section exposes the local store over HTTP. A remote write creates a
revision belonging to the server's saved replica. The sync protocol separately
transfers original revision IDs instead of replaying remote writes as new edits.
See [SYNCING.md](SYNCING.md) for the multi-store protocol and background nodes.

## Run the server

In one terminal, from the project folder:

```bash
cargo run -- serve data/server 100 127.0.0.1:7000
```

The first startup saves replica ID 100. Later starts keep the stored owner.
Use Ctrl+C to stop accepting requests and finish in-flight work. Use one server
process per storage root, and do not open that root with local commands while
the server is running. The server maintains a live in-memory index.

The current server binds only to loopback addresses. It has no login system or
server-side HTTPS. The Cirrus browser demo uses the same API.

## Try requests

In another terminal:

```bash
cargo run -- remote http://127.0.0.1:7000 '{"action":"list"}'
cargo run -- remote http://127.0.0.1:7000 '{"action":"write","path":"notes.txt","contents":[104,101,108,108,111],"expected":[]}'
cargo run -- remote http://127.0.0.1:7000 '{"action":"read","path":"notes.txt"}'
cargo run -- remote http://127.0.0.1:7000 '{"action":"versions","path":"notes.txt"}'
```

The byte array spells `hello`. Binary files use the same representation.
Version-vector contexts use arrays of numeric pairs, such as `[[1,3],[2,1]]`,
so replica IDs are values rather than JSON object keys. Empty contexts are `[]`.
Requests and responses are JSON. `GET /health` reports the protocol version;
file operations use `POST /api`. The remote command prints the JSON response.

An `expected` array names every current head that the caller saw. For a fresh
path it is empty. For existing paths, copy the IDs from `versions` or `list`.
Deleted paths still have tombstone heads, so recreating them also requires IDs.

For a fresh server with the revision `(100, 1)`, delete and recreate it with:

```bash
cargo run -- remote http://127.0.0.1:7000 '{"action":"delete","path":"notes.txt","expected":[{"replica":100,"seq":1}]}'
cargo run -- remote http://127.0.0.1:7000 '{"action":"write","path":"notes.txt","contents":[110,101,119],"expected":[{"replica":100,"seq":2}]}'
```

Use actual returned IDs if the store already contains edits. Repeating an old
write or delete returns a stale-version error rather than consuming a sequence.

## Operations

| Action | Required fields | Result |
| --- | --- | --- |
| `list` | none | Visible paths and all their current versions |
| `versions` | `path` | Current metadata, including tombstones; empty for an unknown path |
| `read` | `path`, optional `version` ID | File metadata and bytes |
| `write` | `path`, `contents`, `expected` IDs | New file revision |
| `delete` | `path`, `expected` IDs | New tombstone |
| `resolve` | `path`, `chosen` ID, `expected` IDs | New revision keeping the chosen file or deletion |

`read` without a version rejects conflicts. With a version it reads one current
live side. A deletion has metadata but no readable file bytes. Resolution must
name one current version and the entire expected head set. A newly arrived
head makes an old resolution request stale too.

## Concurrent edits

All requests share one store protected by a mutex. The server checks expected
heads and performs the edit while holding that same mutex. If two requests
both try to replace revision `(100, 1)`, one can commit `(100, 2)`; the other
then sees different heads and is rejected. It cannot silently replace the first
request's new contents. Expected head order does not matter; duplicates are
invalid. This check protects HTTP edits through this one server process.

SQLite and filesystem operations run in `spawn_blocking`. The lock is never
held across an await. Up to 16 storage operations may be running or waiting for
the lock; further requests get a busy response. Each metadata commit still saves
the revision, context, and counter together before changing the live index.

## Errors and limits

| Status | Meaning |
| --- | --- |
| 400 | Invalid path or duplicate expected IDs |
| 404 | No readable file or selected current version |
| 409 | Conflict needs explicit resolution, or there is no conflict to resolve |
| 412 | Expected versions are stale |
| 413 | File or encoded message exceeds the limit |
| 415 / 422 | Wrong content type or a JSON request with invalid fields |
| 500 | Storage or worker failure |
| 503 | All storage request slots are occupied |

API errors include `code` and `message`. JSON syntax errors also return a
structured error. Internal storage details are logged in the server terminal.

For this first in-memory transport, file reads and writes are limited to 1 MiB,
and encoded JSON messages to 8 MiB. Byte arrays add JSON overhead. Large listings
can also reach the message limit; pagination and streaming are future work.
The local Rust storage API has not acquired this network file-size limit.

The Rust client reuses connections, has a 3-second connection timeout and a
10-second total timeout, and bounds response buffering. Redirects and automatic
retries are disabled. A timeout or lost response does not prove a write failed:
the blocking worker may still finish committing. Reload versions before deciding
what to do next. There are no cross-request transactions or exactly-once retry
receipts in this API. Sync uses stable revision IDs for idempotent transfers.

## Checks

```bash
cargo fmt
cargo test server::tests
cargo test
cargo clippy --all-targets
```

Networking tests bind real loopback TCP ports. They cover binary round trips,
restart recovery, simultaneous edits, stale preconditions, conflicts, malformed
requests, size limits, storage failures, busy admission, and client timeouts.
The tests choose temporary folders and ports, so they leave the demo data alone.

Implementation references: [Axum serving](https://docs.rs/axum/0.8.9/axum/fn.serve.html),
[Tokio blocking work](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html),
and [Reqwest](https://docs.rs/reqwest/0.13.5/reqwest/).

Background `node` processes expose the same API as `serve` and additionally
support `sync_status`, `set_sync_paused`, and `sync_now`. Sync also adds summary,
change-batch, and blob-transfer requests; see [SYNCING.md](SYNCING.md). File edit
preconditions are still checked under the same mutex used for sync imports.

A node with a linked working folder additionally accepts `folder_adopt` and
`folder_accept`, each with `path` and the current `expected` ID set. These choices
run under the folder and store locks and reject stale requests. `sync_status`
includes a separate folder report/error. See [FOLDERS.md](FOLDERS.md).


## Browser endpoints

Each node also serves the embedded Cirrus page at `/`, its icon at `/favicon.svg`,
and built assets at `/assets/`. The page and icon revalidate; hashed assets can
be cached. Uploaded files are never served as executable web pages.

`{"action":"info"}` returns the replica ID, per-file byte limit, and whether sync
and a native folder are configured. `{"action":"catalog"}` returns current heads
for every path, including deletions. `list` keeps its original live-only behavior.
The catalog supports the browser's Recently deleted view. Existing version checks
still apply to every browser mutation. See [BROWSER_DEMO.md](BROWSER_DEMO.md).
