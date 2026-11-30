import { useEffect, useState } from "react";
import {
  Download,
  Pencil,
  X,
  GitBranch,
  ShieldCheck,
  Cloud,
  ArrowUpRight,
} from "lucide-react";
import { api } from "../lib/api";
import {
  basename,
  blobFor,
  conflicted,
  decodeText,
  deleted,
  download,
  extension,
  fileKind,
  formatBytes,
  headsKey,
  headsOf,
  kindLabel,
  versionLabel,
} from "../lib/files";
import { FileGlyph } from "./Primitives";
import { Markdown } from "./Editor";
import type { CloudFile, FileResponse } from "../types";
export function Detail({
  file,
  connected,
  onClose,
  onEdit,
  onVersions,
}: {
  file: CloudFile;
  connected: boolean;
  onClose: () => void;
  onEdit: () => void;
  onVersions: () => void;
}) {
  const [loaded, setLoaded] = useState<FileResponse | null>(null),
    [error, setError] = useState(""),
    [image, setImage] = useState("");
  const key = headsKey(headsOf(file));
  useEffect(() => {
    setLoaded(null);
    setError("");
    if (conflicted(file) || deleted(file)) return;
    const abort = new AbortController();
    api<FileResponse>({ action: "read", path: file.path }, "file", abort.signal)
      .then(setLoaded)
      .catch((e) => {
        if (!abort.signal.aborted) setError(e.message);
      });
    return () => abort.abort();
  }, [file.path, key]);
  useEffect(() => {
    if (!loaded || fileKind(file.path) !== "image") {
      setImage("");
      return;
    }
    const url = URL.createObjectURL(blobFor(loaded.contents, file.path));
    setImage(url);
    return () => URL.revokeObjectURL(url);
  }, [loaded, file.path]);
  const text = loaded ? decodeText(loaded.contents, file.path) : null;
  return (
    <aside className="detail-panel">
      <div className="panel-top">
        <span>FILE DETAILS</span>
        <button
          className="icon-button"
          aria-label="Close details"
          onClick={onClose}
        >
          <X size={17} />
        </button>
      </div>
      <div className="detail-cover">
        <FileGlyph path={file.path} large />
        <h3>{basename(file.path)}</h3>
        <p>
          {kindLabel(file.path)}
          {loaded ? ` · ${formatBytes(loaded.contents.length)}` : ""}
        </p>
      </div>
      <div className="detail-buttons">
        {conflicted(file) || deleted(file) ? (
          <button
            className="button primary"
            disabled={!connected}
            onClick={onVersions}
          >
            <GitBranch size={15} />
            {deleted(file) ? "Restore file" : "Review versions"}
          </button>
        ) : (
          <>
            <button
              className="button primary"
              disabled={!loaded || !text || !connected}
              onClick={onEdit}
            >
              <Pencil size={15} />
              Edit
            </button>
            <button
              className="button"
              disabled={!loaded}
              onClick={() => loaded && download(loaded.contents, file.path)}
            >
              <Download size={15} />
              Download
            </button>
          </>
        )}
      </div>
      <div className="detail-section">
        <h4>Preview</h4>
        <div className="mini-preview">
          {error ? (
            <p className="danger">{error}</p>
          ) : conflicted(file) ? (
            <p>
              Changes arrived from different devices. Both versions are safe.
              Choose one to continue.
            </p>
          ) : deleted(file) ? (
            <p>
              This file is deleted. Its saved contents can still be restored.
            </p>
          ) : !loaded ? (
            <p>Loading preview…</p>
          ) : image ? (
            <img src={image} alt={basename(file.path)} />
          ) : text ? (
            ["md", "markdown"].includes(extension(file.path)) ? (
              <Markdown text={text.text} />
            ) : (
              <pre>{text.text || "Empty file"}</pre>
            )
          ) : (
            <p>This file can be downloaded to view in another app.</p>
          )}
        </div>
      </div>
      <div className="detail-section">
        <h4>About this file</h4>
        <dl>
          <dt>Location</dt>
          <dd className="wrap">{file.path}</dd>
          <dt>Current versions</dt>
          <dd>{file.versions.length}</dd>
          {file.versions.length === 1 && (
            <>
              <dt>Written by</dt>
              <dd>{versionLabel(file.versions[0].id)}</dd>
            </>
          )}
        </dl>
        <button className="text-button" onClick={onVersions}>
          Inspect current versions
          <ArrowUpRight size={14} />
        </button>
      </div>
      <div className="integrity-note">
        <ShieldCheck size={17} />
        <span>
          Contents are checked by SHA-256. Changes keep their own version
          history.
        </span>
      </div>
    </aside>
  );
}
export function WelcomePanel() {
  return (
    <aside className="detail-panel welcome-panel">
      <div className="panel-top">
        <span>A LITTLE PEACE OF MIND</span>
        <Cloud size={17} />
      </div>
      <div className="cloud-illustration">
        <div className="cloud-ring one" />
        <div className="cloud-ring two" />
        <div className="cloud-mark">
          <Cloud size={57} strokeWidth={1.3} />
          <span>
            <ShieldCheck size={19} />
          </span>
        </div>
        <span className="floating-file first">Aa</span>
        <span className="floating-file second">
          <GitBranch size={19} />
        </span>
      </div>
      <h3>
        Your files.
        <br />A little more connected.
      </h3>
      <p>
        One place to work. Every device gets a copy. Open a file to take a
        closer look.
      </p>
      <div className="feature-line">
        <ShieldCheck size={18} />
        <div>
          <strong>Changes stay safe</strong>
          <small>Concurrent edits keep both versions until you choose.</small>
        </div>
      </div>
      <div className="feature-line">
        <Cloud size={18} />
        <div>
          <strong>Built to come back online</strong>
          <small>Saved edits can catch up when a device reconnects.</small>
        </div>
      </div>
      <div className="welcome-foot">MADE WITH RUST. SHARED WITH CARE.</div>
    </aside>
  );
}
