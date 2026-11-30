use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use tokio::sync::{Mutex as AsyncMutex, Notify};

use crate::blob_store::BlobStore;
use crate::file_revision::FileRevision;
use crate::folder::FolderReport;
use crate::local_store::LocalStore;
use crate::network_client::NetworkClient;
use crate::protocol::FolderStatus;
use crate::protocol::{Request, Response, SyncReport, SyncStatus, MAX_FILE_BYTES, MAX_SYNC_BATCH};

#[derive(Clone)]
pub struct SyncControl {
    status: Arc<Mutex<SyncStatus>>,
    wake: Arc<Notify>,
}

impl SyncControl {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(SyncStatus::default())),
            wake: Arc::new(Notify::new()),
        }
    }

    pub fn status(&self) -> Result<SyncStatus, String> {
        self.status
            .lock()
            .map(|status| status.clone())
            .map_err(|_| String::from("sync status lock failed"))
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.status
            .lock()
            .map_err(|_| String::from("sync status lock failed"))?
            .paused = paused;
        self.wake.notify_one();
        Ok(())
    }

    pub fn request_now(&self) {
        self.wake.notify_one();
    }

    pub async fn notified(&self) {
        self.wake.notified().await;
    }

    pub fn started(&self) -> Result<bool, String> {
        let mut status = self
            .status
            .lock()
            .map_err(|_| String::from("sync status lock failed"))?;
        if status.paused {
            return Ok(false);
        }
        status.in_progress = true;
        Ok(true)
    }

    pub fn folder_finished(&self, result: Result<FolderReport, String>) -> Result<(), String> {
        let mut status = self
            .status
            .lock()
            .map_err(|_| String::from("sync status lock failed"))?;
        let folder = status.folder.get_or_insert_with(FolderStatus::default);
        match result {
            Ok(report) => {
                folder.last_report = Some(report);
                folder.last_error = None;
            }
            Err(error) => folder.last_error = Some(error),
        }
        Ok(())
    }

    pub fn finished(&self, result: Result<SyncReport, String>) -> Result<(), String> {
        let mut status = self
            .status
            .lock()
            .map_err(|_| String::from("sync status lock failed"))?;
        status.in_progress = false;
        match result {
            Ok(report) => {
                status.last_report = Some(report);
                status.last_error = None;
            }
            Err(error) => status.last_error = Some(error),
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct Synchronizer {
    store: Arc<Mutex<LocalStore>>,
    peer: NetworkClient,
    // Only one exchange cycle for this peer runs at a time.
    cycle: Arc<AsyncMutex<()>>,
}

impl Synchronizer {
    pub fn new(store: Arc<Mutex<LocalStore>>, peer: NetworkClient) -> Self {
        Self {
            store,
            peer,
            cycle: Arc::new(AsyncMutex::new(())),
        }
    }

    // Keep disk operations off async workers. No store lock crosses an await.
    async fn local<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut LocalStore) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || {
            let mut store = store
                .lock()
                .map_err(|_| String::from("local store lock failed"))?;
            work(&mut store)
        })
        .await
        .map_err(|error| error.to_string())?
    }

    async fn request(&self, request: &Request) -> Result<Response, String> {
        self.peer
            .request(request)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn sync_once(&self) -> Result<SyncReport, String> {
        let _cycle = self.cycle.lock().await;
        let mut report = SyncReport::default();
        self.push(&mut report).await?;
        self.pull(&mut report).await?;
        Ok(report)
    }

    async fn push(&self, report: &mut SyncReport) -> Result<(), String> {
        let mut peer_known = match self.request(&Request::Summary).await? {
            Response::Summary { known } => known,
            _ => return Err(String::from("peer returned an invalid summary")),
        };
        // A busy writer must not keep one cycle running forever.
        for batch_index in 0..128 {
            let known = peer_known.clone();
            let (revisions, more) = self
                .local(move |store| store.changes_since(&known, MAX_SYNC_BATCH))
                .await?;
            if revisions.is_empty() {
                return Ok(());
            }
            let blob_ids = blob_ids(&revisions);
            let missing = match self
                .request(&Request::MissingBlobs {
                    blob_ids: blob_ids.clone(),
                })
                .await?
            {
                Response::MissingBlobs { blob_ids } => blob_ids,
                _ => return Err(String::from("peer returned an invalid missing-blob list")),
            };
            for blob_id in missing {
                if !blob_ids.contains(&blob_id) {
                    return Err(String::from("peer requested an unrelated blob"));
                }
                let id = blob_id.clone();
                let contents = self
                    .local(move |store| store.get_blob(&id).map_err(|error| error.to_string()))
                    .await?;
                match self
                    .request(&Request::PutBlob {
                        blob_id: blob_id.clone(),
                        contents,
                    })
                    .await?
                {
                    Response::BlobStored { blob_id: stored } if stored == blob_id => {
                        report.uploaded_blobs += 1
                    }
                    _ => return Err(String::from("peer did not confirm the uploaded blob")),
                }
            }
            match self
                .request(&Request::Import {
                    revisions: revisions.clone(),
                })
                .await?
            {
                Response::Imported { added, known } => {
                    if added > revisions.len() || !known.covers(&peer_known) {
                        return Err(String::from(
                            "peer returned an invalid import acknowledgment",
                        ));
                    }
                    for revision in &revisions {
                        if !known.contains(revision.id) {
                            return Err(String::from(
                                "peer did not acknowledge the imported history",
                            ));
                        }
                    }
                    report.pushed += added;
                    peer_known = known;
                }
                _ => return Err(String::from("peer returned an invalid import response")),
            }
            if !more {
                return Ok(());
            }
            if batch_index == 127 {
                report.more = true;
            }
        }
        Ok(())
    }

    async fn pull(&self, report: &mut SyncReport) -> Result<(), String> {
        for batch_index in 0..128 {
            let known = self.local(|store| Ok(store.known())).await?;
            let (revisions, more) = match self
                .request(&Request::Changes {
                    known,
                    limit: MAX_SYNC_BATCH,
                })
                .await?
            {
                Response::Changes { revisions, more } => (revisions, more),
                _ => return Err(String::from("peer returned an invalid change batch")),
            };
            if revisions.len() > MAX_SYNC_BATCH || (more && revisions.is_empty()) {
                return Err(String::from("peer returned an invalid change batch size"));
            }
            for blob_id in blob_ids(&revisions) {
                let id = blob_id.clone();
                let exists = self
                    .local(move |store| match store.get_blob(&id) {
                        Ok(_) => Ok(true),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                        Err(error) => Err(error.to_string()),
                    })
                    .await?;
                if exists {
                    continue;
                }
                let contents = match self
                    .request(&Request::GetBlob {
                        blob_id: blob_id.clone(),
                    })
                    .await?
                {
                    Response::Blob {
                        blob_id: returned,
                        contents,
                    } if returned == blob_id => contents,
                    _ => return Err(String::from("peer returned an unrelated blob")),
                };
                if contents.len() > MAX_FILE_BYTES {
                    return Err(String::from(
                        "downloaded blob exceeds network transfer limit",
                    ));
                }
                if BlobStore::id_for(&contents) != blob_id {
                    return Err(String::from("downloaded blob hash does not match its ID"));
                }
                self.local(move |store| {
                    store
                        .put_blob(&contents)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
                .await?;
                report.downloaded_blobs += 1;
            }
            let added = self
                .local(move |store| store.import(&revisions).map_err(|error| error.to_string()))
                .await?;
            report.pulled += added;
            if !more {
                return Ok(());
            }
            if batch_index == 127 {
                report.more = true;
            }
        }
        Ok(())
    }
}

fn blob_ids(revisions: &[FileRevision]) -> Vec<String> {
    let mut unique = BTreeSet::new();
    for revision in revisions {
        unique.insert(revision.blob_id.clone());
    }
    let mut result = Vec::new();
    for id in unique {
        result.push(id);
    }
    result
}

#[cfg(test)]
mod tests;
