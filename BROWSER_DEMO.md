V# Cirrus browser demo

Cirrus is the React interface for Mini iCloud. Each browser tab connects to the
Rust node serving that page. Tabs on ports 7201 and 7202 use separate stores and
sync through the hub. Tabs on the same port share one store.

## Run the demo

From the project root, use three terminals:

```sh
# Terminal 1: hub
cargo run -- serve data/folder-hub 300 127.0.0.1:7200
```

```sh
# Terminal 2: first device
cargo run -- node data/folder-a 31 127.0.0.1:7201 http://127.0.0.1:7200 demo-folders/a
```

```sh
# Terminal 3: second device
cargo run -- node data/folder-b 32 127.0.0.1:7202 http://127.0.0.1:7200 demo-folders/b
```

Open <http://127.0.0.1:7201> and <http://127.0.0.1:7202> side by side.
The page starts empty when the store is empty. No sample files are added to it.
The built interface is included in the Rust binary, so Node.js is not needed to
run the demo. Restart a node after rebuilding its embedded interface.

## Things to show

1. Create `notes/hello.md` on the first device. Save it and watch it appear on the
   second device. Single-click to preview; double-click to edit text.
2. Upload files or drop in a folder. Paths are kept. Empty folders are not stored.
   Each file must fit the 1 MiB limit. Replacement uploads ask for confirmation.
3. Pause sync on both devices. Wait for any current sync to finish, then make
   different edits to the same file. Resume both devices. Open **Needs attention**,
   read each version, and choose which one to keep.
4. Leave an editor open while saving elsewhere. Incoming changes never replace
   the draft. A stale save keeps the draft and asks you to reload or download it.
5. Delete a file, then restore its saved contents from **Recently deleted**.
6. Edit a file inside `demo-folders/a` using another app. Watch it appear in both
   browser tabs. Folder conflicts offer explicit choices in **Needs attention**.
7. Stop the second node, save elsewhere, and restart it with the same command.
   Its saved identity and history let it catch up.

**Devices** lists replica IDs seen in history, not a list of currently online
peers. **Activity** records only changes observed by this browser tab and keeps
up to 80 entries in session storage. A device nickname and theme stay in that
browser. No dates, file sizes, storage quotas, or peer availability are invented.

## Edit the frontend

Use Node.js 24 or newer. From the project root:

```sh
cd frontend
npm ci
npm test
npm run build
```

The build updates `web/`. Commit that folder with the frontend source so a fresh
Rust checkout can build without Node.js. For live frontend edits while a Rust
node is running on port 7201:

```sh
cd frontend
npm run dev
```

Open the Vite address it prints. Its `/api` requests are forwarded to port 7201.
For the other node, start a second Vite process on another port:

```sh
MINI_ICLOUD_PROXY=http://127.0.0.1:7202 npm run dev -- --port 5174
```

## Checks

```sh
# Project root, after building the frontend
cargo fmt
cargo test
cargo clippy --all-targets
```

Frontend tests cover exact u64 wire values, upload preconditions, path checks,
text encoding, and keeping drafts when saves fail. Rust tests cover the new
catalog and node info, plus embedded page and asset delivery.

There is a separate, explicit browser QA fixture:

```sh
# frontend/, terminal 1
npm run test:fixture
# frontend/, terminal 2
MINI_ICLOUD_PROXY=http://127.0.0.1:4318 npm run dev
```

That fixture shows **PREVIEW DATA · TEST BACKEND**. It is only for checking the
interface without launching Rust, does not simulate multi-node sync, and is
never used as a fallback by the shipped page.

## Scope

The browser uses the existing version-checked Rust operations. Saves, deletions,
restores, uploads, and conflict choices include the heads the user reviewed.
A changed head set is rejected instead of silently replacing newer work.
Uploads are atomic per file, not across an entire folder. A stopped upload lets
the current request finish; completed files remain saved.

Text editing supports UTF-8 and preserves a UTF-8 BOM and CRLF line endings.
Markdown is shown without raw HTML or embedded remote images. Raster image
previews use local blob URLs. Other formats can be downloaded. SVG and HTML
files are shown as text rather than executed. Deleted files retain the bytes
referenced by their current tombstones; this is not a complete file-history UI.

Public deployment is a later step. The server still binds to loopback and has no
accounts, authorization, TLS setup, or public hosting configuration. The current
build is a local course demo, not a public storage service.
