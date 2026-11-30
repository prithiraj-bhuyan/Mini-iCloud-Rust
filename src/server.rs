use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{rejection::JsonRejection, DefaultBodyLimit, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response as HttpResponse};
use axum::routing::{get, post};
use axum::{Json, Router};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::blob_store::BlobStore;
use crate::file_path;
use crate::file_revision::FileRevision;
use crate::folder::{FolderChoiceError, FolderWorker};
use crate::local_store::{ImportError, LocalStore};
use crate::protocol::{
    ApiError, ErrorCode, FileSummary, Health, Request, Response, MAX_FILE_BYTES, MAX_MESSAGE_BYTES,
    MAX_SYNC_BATCH,
};
use crate::revision::{ReplicaId, RevisionId};
use crate::sync::SyncControl;

#[derive(Clone)]
struct ServerState {
    store: Arc<Mutex<LocalStore>>,
    // Bound queued disk operations instead of spawning unlimited blocked workers.
    requests: Arc<Semaphore>,
    sync: Option<SyncControl>,
    folder: Option<FolderWorker>,
}

struct Failure {
    status: StatusCode,
    error: ApiError,
}

impl Failure {
    fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            error: ApiError {
                code,
                message: message.into(),
            },
        }
    }

    fn storage(message: String) -> Self {
        eprintln!("storage request failed: {}", message);
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::StorageError,
            "storage operation failed",
        )
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> HttpResponse {
        (self.status, Json(self.error)).into_response()
    }
}

pub fn router(store: LocalStore) -> Router {
    router_shared(Arc::new(Mutex::new(store)), None)
}

pub fn router_shared(store: Arc<Mutex<LocalStore>>, sync: Option<SyncControl>) -> Router {
    router_linked(store, sync, None)
}

pub fn router_linked(
    store: Arc<Mutex<LocalStore>>,
    sync: Option<SyncControl>,
    folder: Option<FolderWorker>,
) -> Router {
    let state = ServerState {
        store,
        requests: Arc::new(Semaphore::new(16)),
        sync,
        folder,
    };
    Router::new()
        .route("/", get(crate::web::index))
        .route("/favicon.svg", get(crate::web::favicon))
        .route("/assets/{*path}", get(crate::web::asset))
        .route("/health", get(health))
        .route("/api", post(handle))
        .layer(DefaultBodyLimit::max(MAX_MESSAGE_BYTES))
        .with_state(state)
}

async fn health() -> Json<Health> {
    Json(Health {
        status: String::from("ok"),
        protocol: 1,
    })
}

async fn handle(
    State(state): State<ServerState>,
    request: Result<Json<Request>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let Json(request) = request.map_err(|error| {
        let code = if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ErrorCode::MessageTooLarge
        } else {
            ErrorCode::InvalidRequest
        };
        Failure::new(error.status(), code, error.body_text())
    })?;
    let permit = state.requests.clone().try_acquire_owned().map_err(|_| {
        Failure::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Busy,
            "server is busy; try again later",
        )
    })?;
    let body = tokio::task::spawn_blocking(move || {
        // Keep the slot until disk work finishes, even if the HTTP caller disconnects.
        let _permit = permit;
        let response = match request {
            Request::FolderAdopt { path, expected } => {
                folder_choice(&state, &path, expected, true)?
            }
            Request::FolderAccept { path, expected } => {
                folder_choice(&state, &path, expected, false)?
            }
            request => {
                let mut store = state.store.lock().map_err(|_| {
                    Failure::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        ErrorCode::Internal,
                        "storage lock is unavailable",
                    )
                })?;
                if matches!(&request, Request::Info) {
                    Response::Info {
                        info: crate::protocol::NodeInfo {
                            replica: store.replica_id(),
                            max_file_bytes: MAX_FILE_BYTES,
                            sync_enabled: state.sync.is_some(),
                            folder_linked: state.folder.is_some(),
                        },
                    }
                } else {
                    execute(&mut store, request, state.sync.as_ref())?
                }
            }
        };
        let body = serde_json::to_vec(&response).map_err(|_| {
            Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::Internal,
                "cannot encode response",
            )
        })?;
        if body.len() > MAX_MESSAGE_BYTES {
            return Err(Failure::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorCode::MessageTooLarge,
                "response exceeds message limit",
            ));
        }
        Ok(body)
    })
    .await
    .map_err(|_| {
        Failure::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "storage worker failed",
        )
    })??;
    Ok(([(header::CONTENT_TYPE, "application/json")], body))
}

fn validate_path(path: &str) -> Result<(), Failure> {
    file_path::validate(path).map_err(|message| {
        Failure::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, message)
    })
}

fn versions(store: &LocalStore, path: &str) -> Vec<FileRevision> {
    let mut result = Vec::new();
    for revision in store.current_revisions(path) {
        result.push(revision.clone());
    }
    result.sort_by_key(|revision| revision.id);
    result
}

// This check and the following mutation run under the same store lock.
fn check_expected(current: &[FileRevision], mut expected: Vec<RevisionId>) -> Result<(), Failure> {
    let supplied_count = expected.len();
    expected.sort();
    expected.dedup();
    if supplied_count != expected.len() {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "expected versions contain duplicates",
        ));
    }
    let mut actual = Vec::new();
    for revision in current {
        actual.push(revision.id);
    }
    actual.sort();
    if actual != expected {
        return Err(Failure::new(
            StatusCode::PRECONDITION_FAILED,
            ErrorCode::StaleVersions,
            "file versions changed; reload before editing",
        ));
    }
    Ok(())
}

fn ensure_live(current: &[FileRevision]) -> Result<(), Failure> {
    for revision in current {
        if !revision.is_deleted {
            return Ok(());
        }
    }
    Err(Failure::new(
        StatusCode::NOT_FOUND,
        ErrorCode::NotFound,
        "file not found",
    ))
}

fn ensure_single(current: &[FileRevision]) -> Result<(), Failure> {
    ensure_live(current)?;
    if current.len() != 1 {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            "file has conflicting versions",
        ));
    }
    Ok(())
}

fn folder_choice(
    state: &ServerState,
    path: &str,
    expected: Vec<RevisionId>,
    keep_disk: bool,
) -> Result<Response, Failure> {
    let worker = state.folder.as_ref().ok_or_else(|| {
        Failure::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "server has no linked working folder",
        )
    })?;
    let report = worker
        .choose(path, expected, keep_disk)
        .map_err(|error| match error {
            FolderChoiceError::Stale => Failure::new(
                StatusCode::PRECONDITION_FAILED,
                ErrorCode::StaleVersions,
                "file versions changed; reload before choosing",
            ),
            FolderChoiceError::Invalid(message) => {
                Failure::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, message)
            }
            FolderChoiceError::Blocked(message) => {
                Failure::new(StatusCode::CONFLICT, ErrorCode::Conflict, message)
            }
            FolderChoiceError::Failed(message) => Failure::storage(message),
        })?;
    if let Some(control) = &state.sync {
        control
            .folder_finished(Ok(report.clone()))
            .map_err(Failure::storage)?;
    }
    Ok(Response::Folder { report })
}

fn blob_failure(error: std::io::Error) -> Failure {
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            Failure::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, "blob not found")
        }
        std::io::ErrorKind::InvalidInput => Failure::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "invalid blob ID",
        ),
        _ => Failure::storage(error.to_string()),
    }
}

fn active_sync(sync: Option<&SyncControl>) -> Result<&SyncControl, Failure> {
    sync.ok_or_else(|| {
        Failure::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "server has no background sync worker",
        )
    })
}

fn execute(
    store: &mut LocalStore,
    request: Request,
    sync: Option<&SyncControl>,
) -> Result<Response, Failure> {
    match request {
        Request::Info | Request::FolderAdopt { .. } | Request::FolderAccept { .. } => {
            Err(Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::Internal,
                "request was not dispatched",
            ))
        }
        Request::Summary => Ok(Response::Summary {
            known: store.known(),
        }),
        Request::Changes { known, limit } => {
            if limit == 0 || limit > MAX_SYNC_BATCH {
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    ErrorCode::InvalidRequest,
                    "change limit must be between 1 and 64",
                ));
            }
            let (revisions, more) = store
                .changes_since(&known, limit)
                .map_err(Failure::storage)?;
            Ok(Response::Changes { revisions, more })
        }
        Request::MissingBlobs { blob_ids } => {
            if blob_ids.len() > MAX_SYNC_BATCH {
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    ErrorCode::InvalidRequest,
                    "too many blob IDs",
                ));
            }
            let mut missing = Vec::new();
            for id in blob_ids {
                match store.get_blob(&id) {
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => missing.push(id),
                    Err(error) => return Err(blob_failure(error)),
                }
            }
            Ok(Response::MissingBlobs { blob_ids: missing })
        }
        Request::GetBlob { blob_id } => {
            let contents = store.get_blob(&blob_id).map_err(blob_failure)?;
            if contents.len() > MAX_FILE_BYTES {
                return Err(Failure::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    ErrorCode::MessageTooLarge,
                    "blob exceeds network transfer limit",
                ));
            }
            Ok(Response::Blob { blob_id, contents })
        }
        Request::PutBlob { blob_id, contents } => {
            if contents.len() > MAX_FILE_BYTES {
                return Err(Failure::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    ErrorCode::MessageTooLarge,
                    "blob exceeds network transfer limit",
                ));
            }
            if BlobStore::id_for(&contents) != blob_id {
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    ErrorCode::InvalidRequest,
                    "blob contents do not match their ID",
                ));
            }
            store
                .put_blob(&contents)
                .map_err(|error| Failure::storage(error.to_string()))?;
            Ok(Response::BlobStored { blob_id })
        }
        Request::Import { revisions } => {
            if revisions.len() > MAX_SYNC_BATCH {
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    ErrorCode::InvalidRequest,
                    "import batch exceeds 64 records",
                ));
            }
            let added = store.import(&revisions).map_err(|error| match error {
                ImportError::Invalid(message) => {
                    Failure::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, message)
                }
                ImportError::Storage(message) => Failure::storage(message),
            })?;
            Ok(Response::Imported {
                added,
                known: store.known(),
            })
        }
        Request::SyncStatus => {
            let status = match sync {
                Some(control) => Some(control.status().map_err(Failure::storage)?),
                None => None,
            };
            Ok(Response::SyncStatus { status })
        }
        Request::SetSyncPaused { paused } => {
            let control = active_sync(sync)?;
            control.set_paused(paused).map_err(Failure::storage)?;
            Ok(Response::SyncStatus {
                status: Some(control.status().map_err(Failure::storage)?),
            })
        }
        Request::SyncNow => {
            let control = active_sync(sync)?;
            control.request_now();
            Ok(Response::SyncStatus {
                status: Some(control.status().map_err(Failure::storage)?),
            })
        }
        Request::List | Request::Catalog => {
            let paths = if matches!(request, Request::Catalog) {
                store.all_paths()
            } else {
                store.list()
            };
            let mut files = Vec::new();
            for path in paths {
                let current = versions(store, &path);
                files.push(FileSummary {
                    path,
                    versions: current,
                });
            }
            Ok(Response::Files { files })
        }
        Request::Versions { path } => {
            validate_path(&path)?;
            Ok(Response::Versions {
                revisions: versions(store, &path),
            })
        }
        Request::Read { path, version } => {
            validate_path(&path)?;
            let current = versions(store, &path);
            let revision = match version {
                Some(id) => {
                    let mut selected = None;
                    for revision in &current {
                        if revision.id == id && !revision.is_deleted {
                            selected = Some(revision.clone());
                            break;
                        }
                    }
                    selected.ok_or_else(|| {
                        Failure::new(
                            StatusCode::NOT_FOUND,
                            ErrorCode::NotFound,
                            "current readable version not found",
                        )
                    })?
                }
                None => {
                    ensure_single(&current)?;
                    current[0].clone()
                }
            };
            let contents = store
                .read_version(&path, revision.id)
                .map_err(Failure::storage)?;
            if contents.len() > MAX_FILE_BYTES {
                return Err(Failure::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    ErrorCode::MessageTooLarge,
                    "file exceeds network transfer limit",
                ));
            }
            Ok(Response::File { revision, contents })
        }
        Request::Write {
            path,
            contents,
            expected,
        } => {
            validate_path(&path)?;
            if contents.len() > MAX_FILE_BYTES {
                return Err(Failure::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    ErrorCode::MessageTooLarge,
                    "file exceeds network transfer limit",
                ));
            }
            let current = versions(store, &path);
            check_expected(&current, expected)?;
            let mut has_live = false;
            for revision in &current {
                if !revision.is_deleted {
                    has_live = true;
                }
            }
            if current.len() > 1 && has_live {
                return Err(Failure::new(
                    StatusCode::CONFLICT,
                    ErrorCode::Conflict,
                    "resolve the conflict before writing",
                ));
            }
            let revision = store.write(&path, &contents).map_err(Failure::storage)?;
            Ok(Response::Committed { revision })
        }
        Request::Delete { path, expected } => {
            validate_path(&path)?;
            let current = versions(store, &path);
            check_expected(&current, expected)?;
            ensure_single(&current)?;
            let revision = store.delete(&path).map_err(Failure::storage)?;
            Ok(Response::Committed { revision })
        }
        Request::Resolve {
            path,
            chosen,
            expected,
        } => {
            validate_path(&path)?;
            let current = versions(store, &path);
            check_expected(&current, expected)?;
            ensure_live(&current)?;
            if current.len() < 2 {
                return Err(Failure::new(
                    StatusCode::CONFLICT,
                    ErrorCode::Conflict,
                    "file has no conflict to resolve",
                ));
            }
            let mut found = false;
            for revision in &current {
                if revision.id == chosen {
                    found = true;
                }
            }
            if !found {
                return Err(Failure::new(
                    StatusCode::NOT_FOUND,
                    ErrorCode::NotFound,
                    "chosen current version not found",
                ));
            }
            let revision = store.resolve(&path, chosen).map_err(Failure::storage)?;
            Ok(Response::Committed { revision })
        }
    }
}

pub async fn run(root: PathBuf, replica: ReplicaId, address: SocketAddr) -> Result<(), String> {
    if !address.ip().is_loopback() {
        return Err(String::from(
            "this demo server must bind to a loopback address",
        ));
    }
    let store = tokio::task::spawn_blocking(move || LocalStore::open(&root, replica))
        .await
        .map_err(|error| error.to_string())??;
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| error.to_string())?;
    println!(
        "Listening at http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    axum::serve(listener, router(store))
        .with_graceful_shutdown(async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                eprintln!("shutdown signal failed: {}", error);
            }
        })
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
