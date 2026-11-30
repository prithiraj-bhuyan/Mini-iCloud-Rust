use serde::{Deserialize, Serialize};

use crate::file_revision::FileRevision;
use crate::revision::RevisionId;

// Limits apply to encoded JSON, including the numeric array used for file bytes.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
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
