import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./lib/api";
import { conflicted, deleted, headsKey, headsOf, latest } from "./lib/files";
import type {
  ActivityItem,
  CloudFile,
  NodeInfo,
  Revision,
  Sequence,
  SyncStatus,
} from "./types";

interface Snapshot {
  catalog: CloudFile[];
  info: NodeInfo | null;
  status: SyncStatus | null;
  known: [number, Sequence][];
  connected: boolean;
  loading: boolean;
  error: string | null;
  updatedAt: number;
}
const initial: Snapshot = {
  catalog: [],
  info: null,
  status: null,
  known: [],
  connected: false,
  loading: true,
  error: null,
  updatedAt: 0,
};
function storedEvents(): ActivityItem[] {
  try {
    return JSON.parse(sessionStorage.getItem("cirrus-activity") || "[]").slice(
      0,
      80,
    );
  } catch {
    return [];
  }
}

export function useWorkspace() {
  const [snapshot, setSnapshot] = useState(initial);
  const snapshotRef = useRef(snapshot);
  snapshotRef.current = snapshot;
  const [activity, setActivity] = useState<ActivityItem[]>(storedEvents);
  const seen = useRef(new Set(activity.map((item) => item.id)));
  const previous = useRef<Map<string, string> | null>(null);
  const generation = useRef(0),
    inFlight = useRef(false),
    mounted = useRef(true);
  const controller = useRef<AbortController | null>(null);

  const record = useCallback((event: Omit<ActivityItem, "time">) => {
    if (seen.current.has(event.id)) return;
    seen.current.add(event.id);
    setActivity((old) => [{ ...event, time: Date.now() }, ...old].slice(0, 80));
  }, []);

  useEffect(() => {
    try {
      sessionStorage.setItem("cirrus-activity", JSON.stringify(activity));
    } catch {
      /* Private browsing may disable storage. */
    }
  }, [activity]);

  const refresh = useCallback(
    async (force = false) => {
      if (inFlight.current && !force) return;
      controller.current?.abort();
      const abort = new AbortController();
      controller.current = abort;
      const token = ++generation.current;
      inFlight.current = true;
      try {
        const [catalog, info, status, summary] = await Promise.all([
          api<{ kind: "files"; files: CloudFile[] }>(
            { action: "catalog" },
            "files",
            abort.signal,
          ),
          api<{ kind: "info"; info: NodeInfo }>(
            { action: "info" },
            "info",
            abort.signal,
          ),
          api<{ kind: "sync_status"; status: SyncStatus | null }>(
            { action: "sync_status" },
            "sync_status",
            abort.signal,
          ),
          api<{ kind: "summary"; known: [number, Sequence][] }>(
            { action: "summary" },
            "summary",
            abort.signal,
          ),
        ]);
        if (!mounted.current || token !== generation.current) return;
        if (!snapshotRef.current.connected)
          record({
            id: `connected:${Date.now()}`,
            kind: "connection",
            title: "Device connected",
            detail: `Device ${info.info.replica} is available at ${location.host}.`,
          });
        const next = new Map<string, string>();
        for (const file of catalog.files) {
          const digest = `${file.path}|${headsKey(headsOf(file))}`;
          next.set(file.path, digest);
          if (previous.current && previous.current.get(file.path) !== digest) {
            const source = latest(file).id.replica;
            record({
              id: `heads:${digest}`,
              path: file.path,
              kind: deleted(file)
                ? "delete"
                : conflicted(file)
                  ? "conflict"
                  : "sync",
              title: deleted(file)
                ? "File deleted"
                : conflicted(file)
                  ? "Versions need a choice"
                  : "File updated",
              detail: `${file.path} · version from Device ${source}`,
            });
          } else if (!previous.current) seen.current.add(`heads:${digest}`);
        }
        previous.current = next;
        const value = {
          catalog: catalog.files,
          info: info.info,
          status: status.status,
          known: summary.known,
          connected: true,
          loading: false,
          error: null,
          updatedAt: Date.now(),
        };
        snapshotRef.current = value;
        setSnapshot(value);
      } catch (error) {
        if (
          !mounted.current ||
          token !== generation.current ||
          abort.signal.aborted
        )
          return;
        if (snapshotRef.current.connected)
          record({
            id: `offline:${Date.now()}`,
            kind: "connection",
            title: "Connection interrupted",
            detail: "Your open draft is still here. Waiting for this device.",
          });
        setSnapshot((old) => ({
          ...old,
          connected: false,
          loading: false,
          error:
            error instanceof Error
              ? error.message
              : "Cannot reach this device.",
        }));
      } finally {
        if (token === generation.current) inFlight.current = false;
      }
    },
    [record],
  );

  useEffect(() => {
    mounted.current = true;
    void refresh(true);
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, 1500);
    const focus = () => {
      if (document.visibilityState === "visible") void refresh(true);
    };
    document.addEventListener("visibilitychange", focus);
    window.addEventListener("online", focus);
    return () => {
      mounted.current = false;
      ++generation.current;
      controller.current?.abort();
      clearInterval(timer);
      document.removeEventListener("visibilitychange", focus);
      window.removeEventListener("online", focus);
    };
  }, [refresh]);

  const committed = useCallback(
    (
      revision: Revision,
      title: string,
      kind: ActivityItem["kind"] = "save",
    ) => {
      const digest = `${revision.path}|${headsKey([revision.id])}`;
      record({
        id: `heads:${digest}`,
        path: revision.path,
        kind,
        title,
        detail: revision.path,
      });
      setSnapshot((old) => {
        const files = old.catalog.filter((file) => file.path !== revision.path);
        files.push({ path: revision.path, versions: [revision] });
        return { ...old, catalog: files, updatedAt: Date.now() };
      });
      void refresh(true);
    },
    [record, refresh],
  );

  return {
    ...snapshot,
    activity,
    refresh,
    committed,
    record,
    clearActivity: () => setActivity([]),
  };
}
