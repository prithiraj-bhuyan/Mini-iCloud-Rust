// Explicit browser QA fixture, never bundled or used as an API fallback.
import http from "node:http";
import crypto from "node:crypto";
const blobs = new Map(),
  files = new Map();
let seq = 10,
  paused = false;
function rev(path, text, replica = 31, is_deleted = false) {
  const contents = [...Buffer.from(text)],
    blob_id = crypto
      .createHash("sha256")
      .update(Buffer.from(contents))
      .digest("hex");
  blobs.set(blob_id, contents);
  return {
    id: { replica, seq: ++seq },
    path,
    blob_id,
    is_deleted,
    context: [],
  };
}
for (const [path, text] of [
  [
    "Documents/Welcome.md",
    "# A little space, in sync.\n\nWelcome to **Cirrus**, your Mini iCloud demo.\n\n- Save a thought\n- Share it between devices\n- Keep both versions when ideas meet\n",
  ],
  [
    "Documents/Project brief.md",
    "# Mini iCloud\n\nBuilt with Rust, Tokio, SQLite, and CRDT metadata.\n",
  ],
  ["Notes/Weekend ideas.txt", "A quiet place for a few good ideas.\n"],
  ["Code/config.toml", "[sync]\ninterval = 2\nenabled = true\n"],
  [
    "Getting started.md",
    "# Make yourself at home\n\nCreate a document or open another device.\n\nThis is clearly marked preview data for browser QA.\n",
  ],
  [
    "Reading list.txt",
    "The Rust Book\nDesigning Data-Intensive Applications\n",
  ],
])
  files.set(path, { path, versions: [rev(path, text)] });
const path = "Notes/Shared idea.md";
files.set(path, {
  path,
  versions: [
    rev(path, "# A morning walk\n\nMeet by the river.\n"),
    rev(path, "# A morning walk\n\nMeet at the park.\n", 32),
  ],
});
files.set("Old draft.txt", {
  path: "Old draft.txt",
  versions: [rev("Old draft.txt", "An idea worth keeping.\n", 31, true)],
});
function err(status, message) {
  throw { status, message };
}
function execute(r) {
  const f = files.get(r.path);
  const key = (a) =>
    a
      .map((v) => `${v.replica}:${v.seq}`)
      .sort()
      .join("|");
  function check() {
    if (key(r.expected || []) !== key(f?.versions.map((v) => v.id) || []))
      err(412, "File versions changed; reload before editing.");
  }
  switch (r.action) {
    case "info":
      return {
        kind: "info",
        info: {
          replica: 31,
          max_file_bytes: 1048576,
          sync_enabled: true,
          folder_linked: true,
          test_fixture: true,
        },
      };
    case "catalog":
    case "list":
      return {
        kind: "files",
        files: [...files.values()].filter(
          (f) =>
            r.action === "catalog" || f.versions.some((v) => !v.is_deleted),
        ),
      };
    case "summary":
      return {
        kind: "summary",
        known: [
          [31, seq],
          [32, 1],
        ],
      };
    case "sync_status":
    case "sync_now":
    case "set_sync_paused":
      if (r.action === "set_sync_paused") paused = r.paused;
      return {
        kind: "sync_status",
        status: {
          paused,
          in_progress: false,
          last_report: {
            more: false,
            pushed: 2,
            pulled: 1,
            uploaded_blobs: 1,
            downloaded_blobs: 1,
          },
          last_error: null,
          folder: {
            last_report: {
              imported: 0,
              applied: 0,
              removed: 0,
              adopted: 0,
              blocked: [],
            },
            last_error: null,
          },
        },
      };
    case "versions":
      return { kind: "versions", revisions: f?.versions || [] };
    case "get_blob":
      if (!blobs.has(r.blob_id)) err(404, "Blob missing.");
      return {
        kind: "blob",
        blob_id: r.blob_id,
        contents: blobs.get(r.blob_id),
      };
    case "read": {
      if (!f) err(404, "File missing.");
      if (!r.version && f.versions.length > 1) err(409, "Choose a version.");
      const v = r.version
        ? f.versions.find((v) => key([v.id]) === key([r.version]))
        : f.versions[0];
      if (!v || v.is_deleted) err(404, "Version missing.");
      return { kind: "file", revision: v, contents: blobs.get(v.blob_id) };
    }
    case "write":
    case "delete":
    case "resolve": {
      check();
      let contents = r.contents,
        is_deleted = false;
      if (r.action === "delete") {
        contents = blobs.get(f.versions[0].blob_id);
        is_deleted = true;
      }
      if (r.action === "resolve") {
        const choice = f.versions.find((v) => key([v.id]) === key([r.chosen]));
        if (!choice) err(404, "Version missing.");
        contents = blobs.get(choice.blob_id);
        is_deleted = choice.is_deleted;
      }
      const blob_id = crypto
        .createHash("sha256")
        .update(Buffer.from(contents))
        .digest("hex");
      blobs.set(blob_id, contents);
      const revision = {
        id: { replica: 31, seq: ++seq },
        path: r.path,
        blob_id,
        is_deleted,
        context: [],
      };
      files.set(r.path, { path: r.path, versions: [revision] });
      return { kind: "committed", revision };
    }
    default:
      err(400, "Unsupported fixture action.");
  }
}
http
  .createServer(async (req, res) => {
    try {
      if (req.url === "/health") {
        res.setHeader("Content-Type", "application/json");
        res.end('{"status":"ok","protocol":1}');
        return;
      }
      let body = "";
      for await (const b of req) body += b;
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(execute(JSON.parse(body))));
    } catch (e) {
      res.writeHead(e.status || 500, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ code: "fixture_error", message: e.message }));
    }
  })
  .listen(4318, "127.0.0.1", () =>
    console.log("Browser QA fixture at http://127.0.0.1:4318"),
  );
