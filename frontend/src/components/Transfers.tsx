import { useRef, useState } from "react";
import { Check, Upload, AlertCircle, GitBranch, Download } from "lucide-react";
import { Modal, FileGlyph } from "./Primitives";
import { api } from "../lib/api";
import {
  basename,
  decodeText,
  download,
  formatBytes,
  headsKey,
  headsOf,
  versionLabel,
} from "../lib/files";
import { Markdown } from "./Editor";
import type { UploadPlan } from "../lib/uploads";
import type { CloudFile, Revision } from "../types";

export function UploadDialog({
  plans,
  onClose,
  onCommit,
}: {
  plans: UploadPlan[];
  onClose: () => void;
  onCommit: (r: Revision) => void;
}) {
  const [results, setResults] = useState<Record<number, string>>({}),
    [busy, setBusy] = useState(false),
    [started, setStarted] = useState(false);
  const stop = useRef(false);
  async function run() {
    setBusy(true);
    setStarted(true);
    stop.current = false;
    for (let i = 0; i < plans.length; i++) {
      if (stop.current) break;
      const p = plans[i];
      if (p.error) continue;
      setResults((old) => ({ ...old, [i]: "Uploading…" }));
      try {
        const contents = Array.from(new Uint8Array(await p.file.arrayBuffer()));
        const result = await api<{ revision: Revision }>(
          { action: "write", path: p.path, contents, expected: p.expected },
          "committed",
        );
        onCommit(result.revision);
        setResults((old) => ({ ...old, [i]: "Uploaded" }));
      } catch (e) {
        setResults((old) => ({
          ...old,
          [i]: e instanceof Error ? e.message : "Upload failed",
        }));
      }
    }
    setBusy(false);
  }
  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      closeDisabled={busy}
      title={started ? "Your upload" : "Bring your files along"}
      description={`${plans.length} files · ${formatBytes(plans.reduce((n, p) => n + p.file.size, 0))}. Existing files are replaced only if their versions still match.`}
    >
      <div className="upload-summary">
        <Upload size={24} />
        <div>
          <strong>
            {plans.filter((p) => p.replacing && !p.error).length} existing files
            will be replaced
          </strong>
          <p>
            Files with a conflict or an invalid name will be skipped. Empty
            folders are not stored.
          </p>
        </div>
      </div>
      <div className="transfer-list">
        {plans.map((p, i) => (
          <div className="transfer-row" key={i}>
            <FileGlyph path={p.path} />
            <div>
              <strong>{p.path}</strong>
              <small className={p.error ? "danger" : ""}>
                {p.error ||
                  results[i] ||
                  `${formatBytes(p.file.size)}${p.replacing ? " · replaces existing file" : ""}`}
              </small>
            </div>
            {results[i] === "Uploaded" && <Check size={18} className="green" />}
          </div>
        ))}
      </div>
      <div className="modal-actions">
        {busy ? (
          <button
            className="button"
            onClick={() => {
              stop.current = true;
            }}
          >
            Stop after current file
          </button>
        ) : started ? (
          <button className="button primary" onClick={onClose}>
            Done
          </button>
        ) : (
          <>
            <button className="button" onClick={onClose}>
              Cancel
            </button>
            <button
              className="button primary"
              disabled={!plans.some((p) => !p.error)}
              onClick={() => void run()}
            >
              <Upload size={16} />
              Upload {plans.filter((p) => !p.error).length} files
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

export function VersionsDialog({
  file,
  current,
  onClose,
  onCommit,
  restore = false,
}: {
  file: CloudFile;
  current?: CloudFile;
  onClose: () => void;
  onCommit: (r: Revision) => void;
  restore?: boolean;
}) {
  const [captured, setCaptured] = useState(file),
    [chosen, setChosen] = useState<Revision | null>(null),
    [bytes, setBytes] = useState<number[] | null>(null),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false),
    [loading, setLoading] = useState(false);
  const generation = useRef(0);
  const stale = headsKey(headsOf(current)) !== headsKey(headsOf(captured));
  async function select(r: Revision) {
    const token = ++generation.current;
    setChosen(r);
    setBytes(null);
    setError("");
    setLoading(true);
    try {
      const result = await api<{ contents: number[] }>(
        { action: "get_blob", blob_id: r.blob_id },
        "blob",
      );
      if (token === generation.current) setBytes(result.contents);
    } catch (e) {
      if (token === generation.current) setError((e as Error).message);
    } finally {
      if (token === generation.current) setLoading(false);
    }
  }
  async function apply() {
    if (!chosen || busy) return;
    setBusy(true);
    setError("");
    try {
      const result = restore
        ? await api<{ revision: Revision }>(
            {
              action: "write",
              path: captured.path,
              contents: bytes!,
              expected: headsOf(captured),
            },
            "committed",
          )
        : await api<{ revision: Revision }>(
            {
              action: "resolve",
              path: captured.path,
              chosen: chosen.id,
              expected: headsOf(captured),
            },
            "committed",
          );
      onCommit(result.revision);
      onClose();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  }
  const text = bytes ? decodeText(bytes, captured.path) : null;
  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      closeDisabled={busy}
      title={restore ? "Restore a file" : "Every version has a story"}
      description={`${captured.path} · ${restore ? "Choose which saved contents to bring back." : "Review the current versions before making a choice."}`}
      className="versions-modal"
    >
      {stale && (
        <div className="notice warning">
          <AlertCircle size={17} />
          Versions changed while this panel was open.
          <button
            className="text-button"
            onClick={() => {
              if (current) {
                ++generation.current;
                setCaptured(current);
                setChosen(null);
                setBytes(null);
                setLoading(false);
                setError("");
              }
            }}
          >
            Reload versions
          </button>
        </div>
      )}
      <div className="version-layout">
        <div className="version-list">
          {captured.versions.map((r) => (
            <button
              disabled={busy}
              key={versionLabel(r.id)}
              className={`version-card ${chosen === r ? "selected" : ""}`}
              onClick={() => void select(r)}
            >
              <GitBranch size={18} />
              <strong>{versionLabel(r.id)}</strong>
              <small>
                {r.is_deleted ? "Deleted version" : "Saved contents"}
              </small>
              <code>{r.blob_id.slice(0, 12)}</code>
            </button>
          ))}
        </div>
        <div className="version-preview">
          {loading ? (
            <p>Loading version…</p>
          ) : chosen ? (
            <>
              {chosen.is_deleted && (
                <div className="notice">
                  {restore
                    ? "Showing the contents retained by this deleted version."
                    : "This version deletes the file. Choosing it keeps the file deleted."}
                </div>
              )}
              {text ? (
                <pre className="plain-preview">{text.text || "Empty file"}</pre>
              ) : bytes ? (
                <div className="binary-preview">
                  <FileGlyph path={captured.path} large />
                  <p>{formatBytes(bytes.length)} · Binary file</p>
                  <button
                    className="button"
                    onClick={() => download(bytes, captured.path)}
                  >
                    <Download size={16} />
                    Download version
                  </button>
                </div>
              ) : null}
            </>
          ) : (
            <div className="binary-preview">
              <GitBranch size={32} />
              <p>Select a version to see what changed.</p>
            </div>
          )}
        </div>
      </div>
      {error && (
        <div className="notice warning" role="alert">
          {error}
        </div>
      )}
      <div className="modal-actions">
        <button className="button" disabled={busy} onClick={onClose}>
          Cancel
        </button>
        <button
          className="button primary"
          disabled={
            !chosen ||
            busy ||
            loading ||
            stale ||
            (restore && !bytes) ||
            (!restore && captured.versions.length < 2)
          }
          onClick={() => void apply()}
        >
          {busy
            ? "Saving…"
            : restore
              ? "Restore this version"
              : chosen?.is_deleted
                ? "Keep deletion"
                : "Keep this version"}
        </button>
      </div>
    </Modal>
  );
}
