use serde::{Deserialize, Serialize};

use crate::file_revision::FileRevision;
use crate::folder::FolderReport;
use crate::revision::RevisionId;
use crate::version_vector::VersionVector;

// Limits apply to encoded JSON, including the numeric array used for file bytes.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_SYNC_BATCH: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Info,
    Catalog,
    FolderAdopt {
        path: String,
        expected: Vec<RevisionId>,
    },
    FolderAccept {
        path: String,
        expected: Vec<RevisionId>,
    },
    Summary,
    Changes {
        known: VersionVector,
        limit: usize,
    },
    MissingBlobs {
        blob_ids: Vec<String>,
    },
    GetBlob {
        blob_id: String,
    },
    PutBlob {
        blob_id: String,
        contents: Vec<u8>,
    },
    Import {
        revisions: Vec<FileRevision>,
    },
    SyncStatus,
    SetSyncPaused {
        paused: bool,
    },
    SyncNow,
    List,
    Versions {
        path: String,
    },
    Read {
        path: String,
        version: Option<RevisionId>,
    },
    Write {
        path: String,
        contents: Vec<u8>,
        expected: Vec<RevisionId>,
    },
    Delete {
        path: String,
        expected: Vec<RevisionId>,
    },
    Resolve {
        path: String,
        chosen: RevisionId,
        expected: Vec<RevisionId>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileSummary {
    pub path: String,
    pub versions: Vec<FileRevision>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Info {
        info: NodeInfo,
    },
    Folder {
        report: FolderReport,
    },
    Summary {
        known: VersionVector,
    },
    Changes {
        revisions: Vec<FileRevision>,
        more: bool,
    },
    MissingBlobs {
        blob_ids: Vec<String>,
    },
    Blob {
        blob_id: String,
        contents: Vec<u8>,
    },
    BlobStored {
        blob_id: String,
    },
    Imported {
        added: usize,
        known: VersionVector,
    },
    SyncStatus {
        status: Option<SyncStatus>,
    },
    Files {
        files: Vec<FileSummary>,
    },
    Versions {
        revisions: Vec<FileRevision>,
    },
    File {
        revision: FileRevision,
        contents: Vec<u8>,
    },
    Committed {
        revision: FileRevision,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    NotFound,
    Conflict,
    StaleVersions,
    StorageError,
    Busy,
    MessageTooLarge,
    Internal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub protocol: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub more: bool,
    pub pushed: usize,
    pub pulled: usize,
    pub uploaded_blobs: usize,
    pub downloaded_blobs: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncStatus {
    pub folder: Option<FolderStatus>,
    pub paused: bool,
    pub in_progress: bool,
    pub last_report: Option<SyncReport>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FolderStatus {
    pub last_report: Option<FolderReport>,
    pub last_error: Option<String>,
}

/// Capabilities shown by the browser for the node it is connected to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeInfo {
    pub replica: crate::revision::ReplicaId,
    pub max_file_bytes: usize,
    pub sync_enabled: bool,
    pub folder_linked: bool,
}
