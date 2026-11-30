import { useEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowDownToLine,
  ArrowRight,
  Bell,
  Check,
  CheckCheck,
  ChevronRight,
  CircleHelp,
  Cloud,
  CloudOff,
  CloudUpload,
  FilePlus2,
  Folder,
  FolderOpen,
  Grid2X2,
  HardDrive,
  Laptop,
  List,
  Menu,
  Moon,
  Pause,
  Play,
  RefreshCw,
  Search,
  Settings2,
  ShieldCheck,
  Sun,
  Trash2,
  TriangleAlert,
  X,
} from "lucide-react";
import { useWorkspace } from "./useWorkspace";
import { api } from "./lib/api";
import {
  basename,
  conflicted,
  decodeText,
  deleted,
  download,
  foldersWithin,
  headsOf,
  kindLabel,
  parentPath,
  relativeTime,
  versionLabel,
} from "./lib/files";
import { droppedFiles, planUploads } from "./lib/uploads";
import type { UploadFile, UploadPlan } from "./lib/uploads";
import type {
  CloudFile,
  FileResponse,
  Revision,
  RevisionId,
  View,
} from "./types";
import {
  EmptyState,
  FileGlyph,
  FileMenu,
  FolderGlyph,
  Modal,
  UploadMenu,
} from "./components/Primitives";
import { Detail, WelcomePanel } from "./components/Detail";
import { Editor, type EditorDocument } from "./components/Editor";
import { UploadDialog, VersionsDialog } from "./components/Transfers";

const nav = [
  { id: "files", label: "All files", icon: FolderOpen },
  { id: "attention", label: "Needs attention", icon: TriangleAlert },
  { id: "trash", label: "Recently deleted", icon: Trash2 },
  { id: "activity", label: "Activity", icon: Activity },
  { id: "devices", label: "Devices", icon: Laptop },
] as const;
const titles = {
  files: "Your space, in sync.",
  attention: "A few things to look at.",
  trash: "Gone, but not forgotten.",
  activity: "The little updates.",
  devices: "Better, together.",
};
function stored(key: string, fallback: string) {
  try {
    return localStorage.getItem(key) || fallback;
  } catch {
    return fallback;
  }
}
export default function App() {
  const w = useWorkspace();
  const [view, setView] = useState<View>("files"),
    [prefix, setPrefix] = useState(""),
    [query, setQuery] = useState(""),
    [layout, setLayout] = useState<"list" | "grid">("list"),
    [sort, setSort] = useState("name"),
    [selected, setSelected] = useState("");
  const [editor, setEditor] = useState<EditorDocument | null>(null),
    [versions, setVersions] = useState<{
      file: CloudFile;
      restore: boolean;
    } | null>(null),
    [remove, setRemove] = useState<CloudFile | null>(null),
    [uploads, setUploads] = useState<UploadPlan[] | null>(null),
    [help, setHelp] = useState(false),
    [settings, setSettings] = useState(false),
    [sidebar, setSidebar] = useState(false),
    [drag, setDrag] = useState(false);
  const [theme, setTheme] = useState(() => stored("cirrus-theme", "light")),
    [label, setLabel] = useState(() => stored("cirrus-label", "")),
    [otherUrl, setOtherUrl] = useState("http://127.0.0.1:7202"),
    [toast, setToast] = useState(""),
    [busy, setBusy] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null),
    folderInput = useRef<HTMLInputElement>(null),
    search = useRef<HTMLInputElement>(null),
    dragDepth = useRef(0);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("cirrus-theme", theme);
    } catch {}
  }, [theme]);
  useEffect(() => {
    try {
      localStorage.setItem("cirrus-label", label);
    } catch {}
  }, [label]);
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(""), 6500);
    return () => clearTimeout(timer);
  }, [toast]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "k") {
        e.preventDefault();
        search.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const live = w.catalog.filter((f) => !deleted(f)),
    trash = w.catalog.filter(deleted),
    conflicts = live.filter(conflicted),
    issues = w.status?.folder?.last_report?.blocked || [];
  const folders = foldersWithin(live, prefix).filter(
    (f) => !query || f.name.toLowerCase().includes(query.toLowerCase()),
  );
  const files = (
    view === "trash" ? trash : view === "attention" ? conflicts : live
  )
    .filter((f) =>
      query
        ? f.path.toLowerCase().includes(query.toLowerCase())
        : view !== "files" || parentPath(f.path) === prefix,
    )
    .sort((a, b) =>
      sort === "type"
        ? kindLabel(a.path).localeCompare(kindLabel(b.path)) ||
          a.path.localeCompare(b.path)
        : a.path.localeCompare(b.path),
    );
  const chosen = w.catalog.find((f) => f.path === selected),
    device = label || `Device ${w.info?.replica ?? "—"}`,
    max = w.info?.max_file_bytes || 1048576;
  const syncLabel = !w.connected
    ? "Device offline"
    : !w.info?.sync_enabled
      ? "Local storage"
      : w.status?.paused
        ? "Sync paused"
        : w.status?.in_progress
          ? "Syncing changes"
          : w.status?.last_error
            ? "Waiting to reconnect"
            : "Sync is on";
  async function perform(fn: () => Promise<void>) {
    setBusy(true);
    try {
      await fn();
    } catch (e) {
      setToast((e as Error).message);
    } finally {
      setBusy(false);
    }
  }
  async function loadDocument(path: string): Promise<EditorDocument> {
    const r = await api<FileResponse>({ action: "read", path }, "file");
    const text = decodeText(r.contents, path);
    if (!text)
      throw new Error(
        "This file cannot be edited as UTF-8 text. Use Download to open it.",
      );
    return { path, ...text, expected: [r.revision.id] };
  }
  function open(file: CloudFile) {
    setSelected(file.path);
    if (conflicted(file)) {
      setVersions({ file, restore: false });
      return;
    }
    if (deleted(file)) {
      setVersions({ file, restore: true });
      return;
    }
    void perform(async () => {
      try {
        setEditor(await loadDocument(file.path));
      } catch (e) {
        if ((e as Error).message.includes("cannot be edited")) return;
        throw e;
      }
    });
  }
  async function save(
    path: string,
    contents: number[],
    expected: RevisionId[],
  ) {
    const r = await api<{ revision: Revision }>(
      { action: "write", path, contents, expected },
      "committed",
    );
    w.committed(r.revision, "Document saved");
    setEditor((old) => (old ? { ...old, path } : old));
    return r.revision;
  }
  function prepare(items: UploadFile[]) {
    setUploads(planUploads(items, w.catalog, prefix, max));
  }
  function navigate(v: View) {
    setView(v);
    setQuery("");
    setSelected("");
    setSidebar(false);
  }
  async function downloadFile(f: CloudFile) {
    if (conflicted(f)) {
      setVersions({ file: f, restore: false });
      return;
    }
    const r = await api<FileResponse>({ action: "read", path: f.path }, "file");
    download(r.contents, f.path);
  }
  function fileActions(f: CloudFile) {
    return (
      <FileMenu
        file={f}
        onOpen={() => open(f)}
        onDownload={() => void perform(() => downloadFile(f))}
        onDelete={() => setRemove(f)}
        onVersions={() => setVersions({ file: f, restore: deleted(f) })}
        onRestore={
          deleted(f) ? () => setVersions({ file: f, restore: true }) : undefined
        }
        disabled={!w.connected || busy}
      />
    );
  }
  async function folderChoice(path: string, keepDisk: boolean) {
    const current = w.catalog.find((f) => f.path === path);
    if (
      !window.confirm(
        `${keepDisk ? "Keep this computer’s file" : "Use the synced file"} for “${path}”? ${keepDisk ? "This records the current file or deletion as your choice." : "The folder worker will archive the current disk entry before replacing it."}`,
      )
    )
      return;
    await perform(async () => {
      await api(
        {
          action: keepDisk ? "folder_adopt" : "folder_accept",
          path,
          expected: headsOf(current),
        },
        "folder",
      );
      await w.refresh(true);
      setToast("Folder choice saved.");
    });
  }
  return (
    <div
      className="app-shell"
      onDragEnter={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          dragDepth.current++;
          setDrag(true);
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) e.preventDefault();
      }}
      onDragLeave={(e) => {
        e.preventDefault();
        if (--dragDepth.current <= 0) {
          dragDepth.current = 0;
          setDrag(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        dragDepth.current = 0;
        setDrag(false);
        if (!w.connected || uploads) return;
        void droppedFiles(e.dataTransfer.items, e.dataTransfer.files)
          .then(prepare)
          .catch((e) => setToast(e.message));
      }}
    >
      {sidebar && (
        <button
          className="sidebar-scrim"
          aria-label="Close navigation"
          onClick={() => setSidebar(false)}
        />
      )}
      <aside className={`sidebar ${sidebar ? "mobile-open" : ""}`}>
        <a
          href="#"
          className="brand"
          onClick={(e) => {
            e.preventDefault();
            navigate("files");
            setPrefix("");
          }}
        >
          <span className="brand-icon">
            <Cloud size={25} strokeWidth={1.8} />
            <i />
          </span>
          cirrus<span className="brand-dot">.</span>
        </a>
        <span className="workspace-label">YOUR PERSONAL CLOUD</span>
        <nav>
          {nav.map((item) => (
            <button
              key={item.id}
              className={view === item.id ? "active" : ""}
              onClick={() => navigate(item.id)}
            >
              <item.icon size={19} />
              <span>{item.label}</span>
              {item.id === "attention" &&
              conflicts.length + issues.length > 0 ? (
                <b className="nav-count warning-count">
                  {conflicts.length + issues.length}
                </b>
              ) : item.id === "files" ? (
                <b className="nav-count">{live.length}</b>
              ) : null}
            </button>
          ))}
        </nav>
        <div className="sidebar-bottom">
          <div className={`sync-card ${w.status?.paused ? "paused" : ""}`}>
            <div className="sync-card-heading">
              <span className="status-pulse" />
              <strong>{syncLabel}</strong>
              {w.status?.in_progress && (
                <RefreshCw size={14} className="spin" />
              )}
            </div>
            <p>
              {!w.connected
                ? "Your device will be here when it returns."
                : w.status?.paused
                  ? "New edits stay here until you resume."
                  : w.status?.last_error
                    ? "Your edits are saved here. Sync will retry."
                    : w.info?.sync_enabled
                      ? "A little change here. A little update everywhere."
                      : "Files are stored on this node."}
            </p>
            {w.info?.sync_enabled && (
              <button
                className="text-button"
                disabled={!w.connected || busy}
                onClick={() =>
                  void perform(async () => {
                    await api(
                      { action: "set_sync_paused", paused: !w.status?.paused },
                      "sync_status",
                    );
                    await w.refresh(true);
                  })
                }
              >
                {w.status?.paused ? <Play size={13} /> : <Pause size={13} />}{" "}
                {w.status?.paused ? "Resume sync" : "Pause sync"}
              </button>
            )}
          </div>
          <button className="sidebar-link" onClick={() => setHelp(true)}>
            <CircleHelp size={18} />A quick look around
            <ArrowRight size={15} />
          </button>
          <div className="sidebar-user">
            <span className="avatar">
              <Laptop size={18} />
            </span>
            <div>
              <strong>{device}</strong>
              <small>{location.host}</small>
            </div>
            <button
              className="icon-button"
              aria-label="Device settings"
              onClick={() => setSettings(true)}
            >
              <Settings2 size={17} />
            </button>
          </div>
        </div>
      </aside>
      <div className="app-main">
        <header className="topbar">
          <button
            className="icon-button mobile-toggle"
            aria-label="Open navigation"
            onClick={() => setSidebar(true)}
          >
            <Menu size={21} />
          </button>
          <div className="search-box">
            <Search size={17} />
            <input
              ref={search}
              aria-label="Search files"
              placeholder="Find something in your cloud…"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                if (!["files", "trash", "attention"].includes(view))
                  setView("files");
              }}
            />
            {query ? (
              <button
                className="icon-button"
                aria-label="Clear search"
                onClick={() => setQuery("")}
              >
                <X size={14} />
              </button>
            ) : (
              <kbd>⌘ K</kbd>
            )}
          </div>
          <div className="topbar-right">
            <span className={`device-pill ${w.connected ? "" : "offline"}`}>
              <span />
              {device}
            </span>
            <button
              className="icon-button"
              aria-label={
                theme === "light" ? "Use dark theme" : "Use light theme"
              }
              onClick={() => setTheme(theme === "light" ? "dark" : "light")}
            >
              {theme === "light" ? <Moon size={18} /> : <Sun size={18} />}
            </button>
            <button
              className="icon-button"
              aria-label="View activity"
              onClick={() => navigate("activity")}
            >
              <Bell size={18} />
            </button>
            <button
              className="avatar small-avatar"
              aria-label="Open device settings"
              onClick={() => setSettings(true)}
            >
              {String(w.info?.replica ?? "C").slice(-2)}
            </button>
          </div>
        </header>
        <main className="main-content">
          <div className="page-eyebrow">
            <span className="tiny-cloud">
              <Cloud size={14} />
            </span>{" "}
            A HOME FOR YOUR FILES
            {w.info?.test_fixture && (
              <b className="fixture-badge">PREVIEW DATA · TEST BACKEND</b>
            )}
          </div>
          <div className="page-heading">
            <div>
              <h1>{titles[view]}</h1>
              <p>
                {view === "files"
                  ? "Pick up where you left off. Your files will follow."
                  : view === "attention"
                    ? "Some changes need your say. Everything is kept until you choose."
                    : view === "trash"
                      ? "Restore a file with the contents saved before its deletion."
                      : view === "activity"
                        ? "Changes observed by this browser tab."
                        : "Devices known from the shared revision history."}
              </p>
            </div>
            {view === "files" && (
              <div className="heading-actions">
                <button
                  className="button"
                  disabled={!w.connected}
                  onClick={() =>
                    setEditor({
                      path: prefix + "untitled.md",
                      text: "",
                      expected: [],
                      bom: false,
                      crlf: false,
                      isNew: true,
                    })
                  }
                >
                  <FilePlus2 size={16} />
                  New document
                </button>
                <UploadMenu
                  files={() => fileInput.current?.click()}
                  folder={() => folderInput.current?.click()}
                  disabled={!w.connected || !!uploads}
                />
              </div>
            )}
          </div>
          {!w.connected && !w.loading && (
            <div className="notice warning">
              <CloudOff size={18} />
              <div>
                <strong>We can’t reach this device.</strong>
                <p>{w.error} Previously loaded files are shown below.</p>
              </div>
              <button
                className="button small"
                onClick={() => void w.refresh(true)}
              >
                Try again
              </button>
            </div>
          )}
          {w.status?.last_error && (
            <div className="notice warning">
              <TriangleAlert size={18} />
              <div>
                <strong>The peer is not available yet.</strong>
                <p>{w.status.last_error}</p>
              </div>
            </div>
          )}
          {w.status?.folder?.last_error && (
            <div className="notice warning">
              <TriangleAlert size={18} />
              <div>
                <strong>The linked folder needs attention.</strong>
                <p>{w.status.folder.last_error}</p>
              </div>
            </div>
          )}
          {view === "devices" ? (
            <div className="devices-grid">
              <div className="device-card current">
                <div className="device-icon">
                  <Laptop size={31} />
                </div>
                <span className="badge success">This device</span>
                <h2>{device}</h2>
                <p>{location.origin}</p>
                <dl>
                  <dt>Replica ID</dt>
                  <dd>{w.info?.replica ?? "—"}</dd>
                  <dt>Native folder</dt>
                  <dd>{w.info?.folder_linked ? "Linked" : "Not linked"}</dd>
                  <dt>Connection</dt>
                  <dd>{w.connected ? "Available" : "Offline"}</dd>
                </dl>
                <button className="button" onClick={() => setSettings(true)}>
                  Device settings
                  <ArrowRight size={15} />
                </button>
              </div>
              {w.known
                .filter(([id]) => id !== w.info?.replica)
                .map(([id, seq]) => (
                  <div className="device-card" key={id}>
                    <div className="device-icon">
                      <HardDrive size={29} />
                    </div>
                    <span className="badge">Seen in history</span>
                    <h2>Device {id}</h2>
                    <p>{String(seq)} revisions known here</p>
                    <p className="subtle">
                      History confirms this device has contributed changes. It
                      does not tell us if it is online now.
                    </p>
                  </div>
                ))}
              <button
                className="device-card add-device"
                onClick={() => setSettings(true)}
              >
                <span>＋</span>
                <h3>Open another device</h3>
                <p>See the same files from another node.</p>
              </button>
            </div>
          ) : view === "activity" ? (
            <section className="surface activity-surface">
              <div className="section-heading">
                <h2>This tab’s activity</h2>
                <button className="text-button" onClick={w.clearActivity}>
                  Clear history
                </button>
              </div>
              {!w.activity.length ? (
                <EmptyState
                  title="A quiet moment"
                  description="Changes will appear here as this tab sees them."
                  icon={<Activity size={32} />}
                />
              ) : (
                w.activity.map((item) => (
                  <div className="activity-row" key={item.id}>
                    <span className={`activity-icon ${item.kind}`}>
                      {item.kind === "delete" ? (
                        <Trash2 size={18} />
                      ) : item.kind === "connection" ? (
                        <Cloud size={18} />
                      ) : item.kind === "conflict" ? (
                        <TriangleAlert size={18} />
                      ) : (
                        <Check size={18} />
                      )}
                    </span>
                    <div>
                      <strong>{item.title}</strong>
                      <p>{item.detail}</p>
                    </div>
                    <time title={new Date(item.time).toLocaleString()}>
                      {relativeTime(item.time)}
                    </time>
                  </div>
                ))
              )}
            </section>
          ) : (
            <div className="workspace-columns">
              <div className="files-column">
                {view === "attention" && issues.length > 0 && (
                  <section className="surface folder-issues">
                    <div className="section-heading">
                      <h2>Linked folder</h2>
                      <span className="badge amber">
                        {issues.length} blocked
                      </span>
                    </div>
                    {issues.map((issue) => (
                      <div className="folder-issue" key={issue.path}>
                        <TriangleAlert size={19} />
                        <div>
                          <strong>{issue.path}</strong>
                          <p>{issue.reason}</p>
                          <div className="inline-actions">
                            <button
                              className="button small"
                              disabled={busy || !w.connected}
                              onClick={() =>
                                void folderChoice(issue.path, true)
                              }
                            >
                              Keep computer’s version
                            </button>
                            <button
                              className="button small"
                              disabled={busy || !w.connected}
                              onClick={() =>
                                void folderChoice(issue.path, false)
                              }
                            >
                              Use synced version
                            </button>
                          </div>
                        </div>
                      </div>
                    ))}
                  </section>
                )}
                {view === "files" && !query && folders.length > 0 && (
                  <section className="folders-section">
                    <div className="section-heading">
                      <h2>Folders</h2>
                      <span>{folders.length} in this space</span>
                    </div>
                    <div className="folder-grid">
                      {folders.map((folder) => (
                        <button
                          className="folder-card"
                          key={folder.path}
                          onClick={() => {
                            setPrefix(folder.path);
                            setSelected("");
                          }}
                        >
                          <div>
                            <FolderGlyph />
                            <span className="folder-arrow">
                              <ChevronRight size={17} />
                            </span>
                          </div>
                          <h3>{folder.name}</h3>
                          <p>
                            {folder.count}{" "}
                            {folder.count === 1 ? "file" : "files"}
                            {folder.conflicts > 0 && (
                              <span className="amber-text">
                                {" "}
                                · {folder.conflicts} to review
                              </span>
                            )}
                          </p>
                        </button>
                      ))}
                    </div>
                  </section>
                )}
                <section className="surface file-surface">
                  <div className="file-toolbar">
                    <div className="breadcrumbs">
                      <button
                        onClick={() => {
                          setPrefix("");
                          setQuery("");
                        }}
                      >
                        {view === "trash"
                          ? "Recently deleted"
                          : view === "attention"
                            ? "File conflicts"
                            : query
                              ? "Search results"
                              : "All files"}
                      </button>
                      {view === "files" &&
                        !query &&
                        prefix
                          .split("/")
                          .filter(Boolean)
                          .map((part, i, all) => (
                            <span key={i}>
                              <ChevronRight size={14} />
                              <button
                                onClick={() =>
                                  setPrefix(all.slice(0, i + 1).join("/") + "/")
                                }
                              >
                                {part}
                              </button>
                            </span>
                          ))}
                      <span className="item-count">{files.length}</span>
                    </div>
                    <div className="table-options">
                      <select
                        aria-label="Sort files"
                        value={sort}
                        onChange={(e) => setSort(e.target.value)}
                      >
                        <option value="name">Name</option>
                        <option value="type">Type</option>
                      </select>
                      <div className="segmented icon-segment">
                        <button
                          className={layout === "list" ? "active" : ""}
                          aria-label="List view"
                          onClick={() => setLayout("list")}
                        >
                          <List size={17} />
                        </button>
                        <button
                          className={layout === "grid" ? "active" : ""}
                          aria-label="Grid view"
                          onClick={() => setLayout("grid")}
                        >
                          <Grid2X2 size={16} />
                        </button>
                      </div>
                    </div>
                  </div>
                  {w.loading ? (
                    <div className="skeleton-list">
                      {[1, 2, 3, 4].map((i) => (
                        <div className="skeleton-row" key={i}>
                          <span />
                          <i />
                          <b />
                        </div>
                      ))}
                    </div>
                  ) : !files.length ? (
                    <EmptyState
                      title={
                        query
                          ? "Nothing by that name"
                          : view === "trash"
                            ? "Nothing in the bin"
                            : view === "attention"
                              ? "All clear here"
                              : folders.length
                                ? "A little room to grow"
                                : "Your cloud starts here"
                      }
                      description={
                        query
                          ? "Try a different name or part of a path."
                          : view === "trash"
                            ? "Deleted files will appear here when there are some to restore."
                            : view === "attention"
                              ? "Concurrent versions will appear here if they need a choice."
                              : "Drop in a file or create a document. We’ll take it from here."
                      }
                      icon={
                        view === "attention" ? (
                          <CheckCheck size={33} />
                        ) : view === "trash" ? (
                          <Trash2 size={32} />
                        ) : undefined
                      }
                    >
                      {view === "files" && !query && (
                        <button
                          className="button"
                          disabled={!w.connected}
                          onClick={() => fileInput.current?.click()}
                        >
                          <CloudUpload size={16} />
                          Choose your first file
                        </button>
                      )}
                    </EmptyState>
                  ) : layout === "list" ? (
                    <table className="file-table">
                      <thead>
                        <tr>
                          <th>Name</th>
                          <th>Type</th>
                          <th>Version</th>
                          <th>Status</th>
                          <th>
                            <span className="sr-only">Actions</span>
                          </th>
                        </tr>
                      </thead>
                      <tbody>
                        {files.map((f) => (
                          <tr
                            key={f.path}
                            className={selected === f.path ? "selected" : ""}
                            onClick={() => setSelected(f.path)}
                            onDoubleClick={() => open(f)}
                          >
                            <td>
                              <button
                                className="file-name"
                                onClick={() => setSelected(f.path)}
                              >
                                <FileGlyph path={f.path} />
                                <span>
                                  <strong>{basename(f.path)}</strong>
                                  {(query || view !== "files") && (
                                    <small>
                                      {parentPath(f.path) || "All files"}
                                    </small>
                                  )}
                                </span>
                              </button>
                            </td>
                            <td>{kindLabel(f.path)}</td>
                            <td>
                              {f.versions.length === 1 ? (
                                <span className="version-chip">
                                  {versionLabel(f.versions[0].id)}
                                </span>
                              ) : (
                                `${f.versions.length} versions`
                              )}
                            </td>
                            <td>
                              <span
                                className={`file-status ${conflicted(f) ? "conflict" : deleted(f) ? "deleted" : ""}`}
                              >
                                {conflicted(f) ? (
                                  <TriangleAlert size={13} />
                                ) : deleted(f) ? (
                                  <Trash2 size={13} />
                                ) : (
                                  <Check size={13} />
                                )}
                                {conflicted(f)
                                  ? "Needs a choice"
                                  : deleted(f)
                                    ? "Deleted"
                                    : "Saved"}
                              </span>
                            </td>
                            <td>{fileActions(f)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  ) : (
                    <div className="file-grid">
                      {files.map((f) => (
                        <div
                          key={f.path}
                          className={`file-card ${selected === f.path ? "selected" : ""}`}
                        >
                          <div className="file-card-top">
                            <span
                              className={`file-status ${conflicted(f) ? "conflict" : ""}`}
                            >
                              {conflicted(f)
                                ? "Needs a choice"
                                : deleted(f)
                                  ? "Deleted"
                                  : "Saved"}
                            </span>
                            {fileActions(f)}
                          </div>
                          <button
                            className="file-card-body"
                            onClick={() => setSelected(f.path)}
                            onDoubleClick={() => open(f)}
                          >
                            <FileGlyph path={f.path} large />
                            <strong>{basename(f.path)}</strong>
                            <small>{kindLabel(f.path)}</small>
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                  <div className="table-footer">
                    <span>
                      <ShieldCheck size={14} />
                      Your edits are versioned
                    </span>
                    <span>
                      {w.updatedAt
                        ? `Checked ${relativeTime(w.updatedAt).toLowerCase()}`
                        : "Connecting…"}
                    </span>
                  </div>
                </section>
                {view === "files" && (
                  <div className="drop-hint">
                    <CloudUpload size={17} />
                    <span>
                      A little less clicking.{" "}
                      <strong>Drop files or folders anywhere.</strong>
                    </span>
                    <kbd>drag & drop</kbd>
                  </div>
                )}
              </div>
              {chosen ? (
                <Detail
                  key={chosen.path}
                  file={chosen}
                  connected={w.connected}
                  onClose={() => setSelected("")}
                  onEdit={() => open(chosen)}
                  onVersions={() =>
                    setVersions({ file: chosen, restore: deleted(chosen) })
                  }
                />
              ) : (
                <WelcomePanel />
              )}
            </div>
          )}
          <footer className="app-footer">
            <span>
              <span
                className={`connection-dot ${w.connected ? "" : "offline"}`}
              />
              {device} · {w.connected ? "Connected" : "Disconnected"}
            </span>
            <span>
              Mini iCloud <span className="footer-divider">/</span> A
              distributed home for your files
            </span>
            <button
              className="text-button"
              disabled={!w.connected || !w.info?.sync_enabled || busy}
              onClick={() =>
                void perform(async () => {
                  await api({ action: "sync_now" }, "sync_status");
                  await w.refresh(true);
                  setToast("Sync requested.");
                })
              }
            >
              <RefreshCw
                size={13}
                className={w.status?.in_progress ? "spin" : ""}
              />
              Sync now
            </button>
          </footer>
        </main>
      </div>
      <input
        className="sr-only"
        ref={fileInput}
        type="file"
        multiple
        aria-label="Upload files"
        onChange={(e) => {
          prepare(
            Array.from(e.target.files || []).map((file) => ({
              file,
              path: file.name,
            })),
          );
          e.target.value = "";
        }}
      />
      <input
        className="sr-only"
        ref={folderInput}
        type="file"
        multiple
        {...{ webkitdirectory: "" }}
        aria-label="Upload folder"
        onChange={(e) => {
          prepare(
            Array.from(e.target.files || []).map((file) => ({
              file,
              path: file.webkitRelativePath || file.name,
            })),
          );
          e.target.value = "";
        }}
      />
      {drag && (
        <div className="drop-overlay">
          <div>
            <CloudUpload size={64} strokeWidth={1.3} />
            <h2>Make yourself at home.</h2>
            <p>Drop files or folders into {prefix || "All files"}.</p>
          </div>
        </div>
      )}
      {editor && (
        <Editor
          document={editor}
          currentHeads={headsOf(w.catalog.find((f) => f.path === editor.path))}
          maxBytes={max}
          onClose={() => setEditor(null)}
          onSave={save}
          onReload={loadDocument}
        />
      )}
      {uploads && (
        <UploadDialog
          plans={uploads}
          onClose={() => setUploads(null)}
          onCommit={(r) => w.committed(r, "File uploaded")}
        />
      )}
      {versions && (
        <VersionsDialog
          file={versions.file}
          current={w.catalog.find((f) => f.path === versions.file.path)}
          restore={versions.restore}
          onClose={() => setVersions(null)}
          onCommit={(r) =>
            w.committed(
              r,
              versions.restore ? "File restored" : "Versions resolved",
              versions.restore ? "restore" : "save",
            )
          }
        />
      )}
      <Modal
        open={!!remove}
        onOpenChange={(open) => {
          if (!open) setRemove(null);
        }}
        closeDisabled={busy}
        title="Move this file to Recently deleted?"
        description={
          remove
            ? `${remove.path} will be deleted from the shared store. It can be restored later.`
            : ""
        }
        className="compact-modal"
      >
        <div className="modal-actions">
          <button
            className="button"
            disabled={busy}
            onClick={() => setRemove(null)}
          >
            Keep file
          </button>
          <button
            className="button danger-fill"
            disabled={busy}
            onClick={() =>
              void perform(async () => {
                if (!remove) return;
                const r = await api<{ revision: Revision }>(
                  {
                    action: "delete",
                    path: remove.path,
                    expected: headsOf(remove),
                  },
                  "committed",
                );
                w.committed(r.revision, "File deleted", "delete");
                setRemove(null);
              })
            }
          >
            {busy ? "Deleting…" : "Delete file"}
          </button>
        </div>
      </Modal>
      <Modal
        open={settings}
        onOpenChange={setSettings}
        title="Make this space yours"
        description="A few settings for this browser and device."
        className="settings-modal"
      >
        <label className="name-field">
          <span>Device nickname</span>
          <input
            value={label}
            placeholder={`Device ${w.info?.replica ?? ""}`}
            maxLength={40}
            onChange={(e) => setLabel(e.target.value)}
          />
          <small>
            This name stays in this browser. The replica ID stays the same.
          </small>
        </label>
        <div className="settings-row">
          <div>
            <strong>Appearance</strong>
            <p>A brighter day or a quieter night.</p>
          </div>
          <button
            className="button"
            onClick={() => setTheme(theme === "light" ? "dark" : "light")}
          >
            {theme === "light" ? <Moon size={16} /> : <Sun size={16} />}
            {theme === "light" ? "Dark" : "Light"}
          </button>
        </div>
        <label className="name-field">
          <span>Open another device</span>
          <input
            value={otherUrl}
            type="url"
            onChange={(e) => setOtherUrl(e.target.value)}
          />
          <small>
            Use the address of another running Rust node, such as port 7202.
          </small>
        </label>
        <div className="modal-actions">
          <button
            className="button primary"
            onClick={() => {
              try {
                const url = new URL(otherUrl);
                if (!["http:", "https:"].includes(url.protocol))
                  throw new Error();
                window.open(url.href, "_blank", "noopener,noreferrer");
              } catch {
                setToast("Enter an http or https device address.");
              }
            }}
          >
            Open device
            <ArrowRight size={16} />
          </button>
        </div>
      </Modal>
      <Modal
        open={help}
        onOpenChange={setHelp}
        title="A small cloud. A few possibilities."
        description="Your browser is a window into a real Rust storage node."
        className="help-modal"
      >
        <div className="help-step">
          <span>01</span>
          <div>
            <h3>Give a file a home</h3>
            <p>
              Upload a file, drop in a folder, or create a text document. Select
              a file to preview it. Double-click to edit.
            </p>
          </div>
        </div>
        <div className="help-step">
          <span>02</span>
          <div>
            <h3>See it somewhere else</h3>
            <p>
              Open your second node in another tab, for example port 7202. A
              saved edit appears there after the nodes sync.
            </p>
          </div>
        </div>
        <div className="help-step">
          <span>03</span>
          <div>
            <h3>Let two ideas meet</h3>
            <p>
              Pause sync on both nodes and let any current sync finish. Edit the
              same file on each device, then resume both. Needs attention keeps
              both versions for you to review.
            </p>
          </div>
        </div>
        <div className="help-step">
          <span>04</span>
          <div>
            <h3>Come back later</h3>
            <p>
              Stop one node, save a change elsewhere, then restart it with the
              same data directory and replica ID. Its files catch up when it
              reconnects.
            </p>
          </div>
        </div>
        <div className="notice">
          <ShieldCheck size={18} />
          <p>
            Files are limited to 1 MB each. This demo has no sign-in. Run it on
            your own computer while we build toward deployment.
          </p>
        </div>
      </Modal>
      {toast && (
        <div className="toast" role="status">
          <Cloud size={18} />
          <span>{toast}</span>
          <button
            className="icon-button"
            aria-label="Dismiss notification"
            onClick={() => setToast("")}
          >
            <X size={16} />
          </button>
        </div>
      )}
    </div>
  );
}
