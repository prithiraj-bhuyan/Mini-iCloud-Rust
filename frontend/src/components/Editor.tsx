import { useEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  Check,
  Code,
  Download,
  Eye,
  LoaderCircle,
  RefreshCw,
  Save,
  TriangleAlert,
} from "lucide-react";
import { Modal } from "./Primitives";
import { ApiError } from "../lib/api";
import {
  basename,
  encodeText,
  headsKey,
  validatePath,
  formatBytes,
  download,
  extension,
} from "../lib/files";
import type { RevisionId, Revision } from "../types";

export interface EditorDocument {
  path: string;
  text: string;
  expected: RevisionId[];
  bom: boolean;
  crlf: boolean;
  isNew?: boolean;
}
export interface EditorProps {
  document: EditorDocument;
  currentHeads: RevisionId[];
  maxBytes: number;
  onClose: () => void;
  onSave: (
    path: string,
    contents: number[],
    expected: RevisionId[],
  ) => Promise<Revision>;
  onReload: (path: string) => Promise<EditorDocument>;
}

export function Markdown({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        skipHtml
        components={{
          img: () => (
            <span className="subtle">[Image omitted in document preview]</span>
          ),
          a: (props) => (
            <a {...props} target="_blank" rel="noreferrer noopener" />
          ),
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
}

export function Editor({
  document: initial,
  currentHeads,
  maxBytes,
  onClose,
  onSave,
  onReload,
}: EditorProps) {
  const [path, setPath] = useState(initial.path),
    [text, setText] = useState(initial.text),
    [saved, setSaved] = useState(initial.text);
  const [expected, setExpected] = useState(initial.expected),
    [format, setFormat] = useState({ bom: initial.bom, crlf: initial.crlf });
  const [isNew, setIsNew] = useState(!!initial.isNew),
    [mode, setMode] = useState<"write" | "preview">("write");
  const [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [confirm, setConfirm] = useState<"close" | "reload" | null>(null);
  const [lastSaved, setLastSaved] = useState(false);
  const textArea = useRef<HTMLTextAreaElement>(null),
    gutter = useRef<HTMLPreElement>(null);
  const dirty = text !== saved || isNew;
  const bytes = encodeText(text, format.bom, format.crlf),
    oversized = bytes.length > maxBytes;
  const changedElsewhere =
    !isNew && headsKey(expected) !== headsKey(currentHeads);
  const lines = text.split("\n").length;

  async function save() {
    if (busy || (!dirty && !isNew)) return;
    const invalid = validatePath(path);
    if (invalid) {
      setError(invalid);
      return;
    }
    if (oversized) {
      setError(`This document exceeds the ${formatBytes(maxBytes)} limit.`);
      return;
    }
    setBusy(true);
    setError("");
    setLastSaved(false);
    try {
      const revision = await onSave(path, bytes, expected);
      setExpected([revision.id]);
      setSaved(text);
      setIsNew(false);
      setLastSaved(true);
    } catch (error) {
      setError(
        error instanceof ApiError && error.status === 412
          ? "A newer version arrived. Your draft is safe. Download it or reload the latest version before editing again."
          : error instanceof Error
            ? error.message
            : "Could not save. Your draft is still here.",
      );
    } finally {
      setBusy(false);
    }
  }
  async function reload() {
    setBusy(true);
    setError("");
    setConfirm(null);
    try {
      const next = await onReload(path);
      setText(next.text);
      setSaved(next.text);
      setExpected(next.expected);
      setFormat({ bom: next.bom, crlf: next.crlf });
      setLastSaved(false);
    } catch (error) {
      setError(
        error instanceof Error
          ? error.message
          : "Could not load this document.",
      );
    } finally {
      setBusy(false);
    }
  }
  function close() {
    if (busy) return;
    if (dirty) setConfirm("close");
    else onClose();
  }
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  });
  useEffect(() => {
    const handler = (event: BeforeUnloadEvent) => {
      if (dirty) {
        event.preventDefault();
        event.returnValue = "";
      }
    };
    window.addEventListener("beforeunload", handler);
    return () => window.removeEventListener("beforeunload", handler);
  }, [dirty]);
  return (
    <>
      <Modal
        open
        onOpenChange={(open) => {
          if (!open) close();
        }}
        title={isNew ? "A new document" : basename(path)}
        description={isNew ? "A little space for your next idea." : path}
        className="editor-modal"
        closeDisabled={busy}
      >
        <div className="editor-toolbar">
          <div className="segmented">
            <button
              className={mode === "write" ? "active" : ""}
              onClick={() => setMode("write")}
            >
              <Code size={15} />
              Write
            </button>
            <button
              className={mode === "preview" ? "active" : ""}
              onClick={() => setMode("preview")}
            >
              <Eye size={15} />
              Preview
            </button>
          </div>
          <div className="editor-tools">
            <span className={`save-state ${dirty ? "unsaved" : ""}`}>
              {busy ? (
                <>
                  <LoaderCircle className="spin" size={13} />
                  Saving
                </>
              ) : dirty ? (
                "Unsaved changes"
              ) : lastSaved ? (
                <>
                  <Check size={13} />
                  Saved
                </>
              ) : (
                "Up to date"
              )}
            </span>
            <button
              className="button primary small"
              onClick={() => void save()}
              disabled={busy || !dirty || oversized}
            >
              <Save size={15} />
              {busy ? "Saving…" : "Save changes"}
            </button>
          </div>
        </div>
        {isNew && (
          <label className="name-field">
            <span>File name</span>
            <input
              aria-label="File name"
              disabled={busy}
              value={path}
              onChange={(event) => setPath(event.target.value)}
              placeholder="notes/ideas.md"
            />
            <small>
              Use a path like notes/ideas.md to add it inside a folder.
            </small>
          </label>
        )}
        {(error || changedElsewhere) && (
          <div className="editor-alert" role="alert">
            <TriangleAlert size={18} />
            <div>
              {error ||
                "This file has changed since you opened it. Your draft has not been replaced."}
            </div>
            <button
              className="text-button"
              disabled={busy}
              onClick={() => (dirty ? setConfirm("reload") : void reload())}
            >
              <RefreshCw size={14} />
              Reload latest
            </button>
          </div>
        )}
        <div className="editor-body">
          {mode === "write" ? (
            <div className="code-surface">
              <pre ref={gutter} className="line-numbers" aria-hidden>
                {lines <= 5000
                  ? Array.from({ length: lines }, (_, i) => i + 1).join("\n")
                  : ""}
              </pre>
              <textarea
                ref={textArea}
                aria-label="Document contents"
                spellCheck={false}
                value={text}
                placeholder="Start writing something good…"
                onChange={(event) => {
                  setText(event.target.value);
                  setLastSaved(false);
                }}
                onScroll={() => {
                  if (gutter.current && textArea.current)
                    gutter.current.scrollTop = textArea.current.scrollTop;
                }}
              />
            </div>
          ) : (
            <div className="editor-render">
              {["md", "markdown"].includes(extension(path)) ? (
                <Markdown text={text} />
              ) : (
                <pre className="plain-preview">
                  {text || "This document is empty."}
                </pre>
              )}
            </div>
          )}
        </div>
        <div className="editor-footer">
          <span>
            {lines.toLocaleString()} {lines === 1 ? "line" : "lines"}
            <i />
            UTF-8{format.bom ? " with BOM" : ""}
            <i />
            {format.crlf ? "CRLF" : "LF"}
          </span>
          <span className={oversized ? "danger" : ""}>
            {formatBytes(bytes.length)} / {formatBytes(maxBytes)}
          </span>
          <button
            className="text-button"
            onClick={() => download(bytes, path || "draft.txt")}
          >
            <Download size={14} />
            Download draft
          </button>
          <kbd>⌘ S</kbd>
        </div>
      </Modal>
      <Modal
        open={confirm !== null}
        onOpenChange={(open) => {
          if (!open) setConfirm(null);
        }}
        title="Discard this draft?"
        description="Your unsaved changes will be lost. You can download the draft first."
        className="compact-modal"
      >
        <div className="modal-actions">
          <button className="button" onClick={() => setConfirm(null)}>
            Keep editing
          </button>
          <button
            className="button danger-fill"
            onClick={() => (confirm === "reload" ? void reload() : onClose())}
          >
            {confirm === "reload" ? "Reload latest" : "Discard draft"}
          </button>
        </div>
      </Modal>
    </>
  );
}
