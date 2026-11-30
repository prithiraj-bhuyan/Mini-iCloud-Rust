# Working folders

A storage root contains blobs and SQLite state. A working folder contains the
real files opened by editors or Finder. Keep them separate; neither may be
inside the other. Each store binds to one working folder and its filesystem
identity. Independent clients need separate storage and working folders.

## Three-terminal demo

From the project folder, start these processes in separate terminals:

```bash
# Hub
cargo run -- serve data/folder-hub 300 127.0.0.1:7200

# Client A
cargo run -- node data/folder-a 31 127.0.0.1:7201 http://127.0.0.1:7200 demo-folders/a

# Client B
cargo run -- node data/folder-b 32 127.0.0.1:7202 http://127.0.0.1:7200 demo-folders/b
```

Open `demo-folders/a` and `demo-folders/b` in Finder or your editor. Create a text
file in A, wait a few cycles, and look for it in B. Edit or delete it in either
folder and check the other folder. A file rename is a delete plus a create;
there is no multi-file rename transaction. Empty directories are not synced.
The `data/` and `demo-folders/` directories are excluded from Git.

The worker polls once a second. It imports disk changes before syncing, then
applies received changes afterward. Downloaded bytes update the checkpoint so
they do not become another local edit on the next scan.

## Manual commands

Without a background node, reconcile once:

```bash
cargo run -- folder data/manual-a 41 demo-folders/manual-a
```

This imports local files and applies changes already in that store. It does not
contact a peer. To import, sync, and apply in one command:

```bash
cargo run -- folder-sync data/manual-a 41 demo-folders/manual-a http://127.0.0.1:7200
```

Do not run these commands against a storage root already owned by a running
node. Use that node's HTTP API instead. All regular files under the selected
folder are considered, including hidden files, except the reserved recovery
directory. There is no general ignore-file parser yet.

## Conflicts and explicit choices

A normal CRDT conflict leaves the working file unchanged. Inspect and resolve
the store versions through the existing API; after resolution, an unchanged
working copy is updated to the chosen contents.

A different case occurs when both the disk file and its store version changed
since the last checkpoint. The adapter preserves the native file and reports it
as blocked rather than silently publishing it over an unseen store update.
The first attach also blocks different existing disk/store contents.

Stop the node before making a manual choice:

```bash
# Keep the current disk contents, or its absence, as a new store decision.
cargo run -- folder-adopt data/manual-a 41 demo-folders/manual-a notes.txt

# Keep the store's single version, archiving any different native file.
cargo run -- folder-accept data/manual-a 41 demo-folders/manual-a notes.txt
```

`folder-adopt` can resolve a conflict with newly supplied disk bytes or choose
deletion if the native file is absent. `folder-accept` requires an unambiguous
store result; resolve an ordinary CRDT conflict first.

A running linked node exposes the same choices over HTTP. First fetch current
IDs with `versions`, then supply those IDs as `expected`:

```json
{"action":"folder_adopt","path":"notes.txt","expected":[{"replica":31,"seq":2}]}
{"action":"folder_accept","path":"notes.txt","expected":[{"replica":31,"seq":2}]}
```

Use actual returned IDs. A stale choice returns HTTP 412 before touching the
file. Both actions run under the folder and store locks in the same order.
The browser demo can use these endpoints directly.

## Status and pause

```bash
cargo run -- remote http://127.0.0.1:7201 '{"action":"sync_status"}'
cargo run -- remote http://127.0.0.1:7201 '{"action":"set_sync_paused","paused":true}'
cargo run -- remote http://127.0.0.1:7201 '{"action":"set_sync_paused","paused":false}'
```

`status.folder.last_report` counts imports, applied updates, removals, and adopted
checkpoints. Its `blocked` list names files needing attention. A successful sync
report does not mean every blocked native file was imported. Folder-wide errors
are recorded separately in `status.folder.last_error`.

Pausing stops new network cycles, while disk scanning and local store operations
continue. A running cycle may finish. To demonstrate independent offline edits,
pause both nodes and wait until neither is in progress, edit the same file in
both folders, then resume. Both CRDT versions will remain until resolved.

## Recovery files and journal

The adapter creates `.mini-icloud/` inside the working folder. It contains an
owner marker and recovery directories. An operation's `info.json` records the
logical path and intended update; `original` retains the previous native file.
These originals are not automatically deleted. The control directory is reserved
and is never imported as user data. Do not edit its internal files.

`folder.sqlite` in the storage root records each path's last disk hash and store
heads. It also journals planned filesystem updates. A plan is saved before the
old file is archived. New bytes are written and synced privately, then installed
with a no-clobber hard link. Checkpoint completion and journal removal share a
SQLite transaction. On restart, a completed install can be recognized without
creating a duplicate revision. An interrupted archive/install can resume.

The native filesystem and SQLite are separate systems. Moving the old file and
installing the new one can briefly leave the path absent; the HTTP store remains
readable from immutable blobs. Other programs do not participate in our locks.
If a file changes during application, it is retained or archived and the adapter
stops that path for an explicit choice. An editor still holding an old file open
may write into its archived inode; those bytes stay in recovery but are not
automatically imported. This is not a transaction across arbitrary native apps.

A removed, moved, or replaced working root is not interpreted as deleting all
its files. The saved device/inode identity must match, including after restart.
Restore the original folder to its original path to continue. Automatic rebinding
is not implemented. Keep the state and recovery directory when backing up the
workspace; do not delete them to clear an error.

## Scope and limits

- macOS and Linux filesystems with hard-link support.
- Regular UTF-8-named files up to the current 1 MiB transfer limit.
- Symlinks and special entries are blocked, not followed or replaced.
- Case, Unicode-normalization, and file/directory name collisions are blocked.
- Scans stop at 10,000 entries or depth 64 without inferring deletions.
- Contents and paths are synced; permissions, ownership, extended attributes,
  and executable flags are not. Newly materialized files use mode 0600 on Unix.
- Empty directories, instant filesystem notifications, rebinding, and automatic
  backup cleanup are outside this section.

The control-directory name is reserved in store paths too, so HTTP writes and
sync imports cannot publish files into it. Mounted subdirectories on another
filesystem may be blocked because archive renames and hard links require the
same filesystem.

Directory operations use `cap-std` handles to keep them within the selected root.
Parent directories and regular files are opened without following symlinks on
Unix. Name checks are conservative across clients; logical store names remain
unchanged. A failed scan never becomes evidence for deleting unseen files.

## Checks

```bash
cargo fmt
cargo test folder::tests
cargo test
cargo clippy --all-targets
```

Folder tests cover native edits, nested binary files, deletes, conflict choices,
recovery at interrupted phases, failed checkpoints, symlinks, namespace collisions,
size limits, root replacement, two background clients, and stale HTTP choices.
Interrupted-phase tests are not a hardware power-loss test.

References: [directory handles](https://docs.rs/cap-std/latest/cap_std/fs/struct.Dir.html)
and [Unicode normalization](https://docs.rs/unicode-normalization/latest/unicode_normalization/).
