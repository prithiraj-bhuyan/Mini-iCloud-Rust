export type Sequence = number | bigint;
export interface RevisionId {
  replica: number;
  seq: Sequence;
}
export interface Revision {
  id: RevisionId;
  path: string;
  blob_id: string;
  is_deleted: boolean;
  context: [number, Sequence][];
}
export interface CloudFile {
  path: string;
  versions: Revision[];
}
export interface NodeInfo {
  replica: number;
  max_file_bytes: number;
  sync_enabled: boolean;
  folder_linked: boolean;
  test_fixture?: boolean;
}
export interface FolderIssue {
  path: string;
  reason: string;
}
export interface FolderReport {
  imported: number;
  applied: number;
  removed: number;
  adopted: number;
  blocked: FolderIssue[];
}
export interface SyncReport {
  more: boolean;
  pushed: number;
  pulled: number;
  uploaded_blobs: number;
  downloaded_blobs: number;
}
export interface SyncStatus {
  paused: boolean;
  in_progress: boolean;
  last_report: SyncReport | null;
  last_error: string | null;
  folder: {
    last_report: FolderReport | null;
    last_error: string | null;
  } | null;
}
export interface FileResponse {
  kind: "file";
  revision: Revision;
  contents: number[];
}
export interface ActivityItem {
  id: string;
  time: number;
  title: string;
  detail: string;
  path?: string;
  kind: "save" | "sync" | "delete" | "restore" | "conflict" | "connection";
}
export type View = "files" | "attention" | "trash" | "activity" | "devices";
export type ApiRequest =
  | {
      action:
        "info" | "catalog" | "list" | "summary" | "sync_status" | "sync_now";
    }
  | { action: "versions"; path: string }
  | { action: "read"; path: string; version?: RevisionId }
  | {
      action: "write";
      path: string;
      contents: number[];
      expected: RevisionId[];
    }
  | { action: "delete"; path: string; expected: RevisionId[] }
  | {
      action: "resolve";
      path: string;
      chosen: RevisionId;
      expected: RevisionId[];
    }
  | { action: "get_blob"; blob_id: string }
  | { action: "set_sync_paused"; paused: boolean }
  | {
      action: "folder_adopt" | "folder_accept";
      path: string;
      expected: RevisionId[];
    };
