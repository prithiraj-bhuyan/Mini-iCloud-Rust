use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{routing::post, Json, Router};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use super::*;
use crate::node;
use crate::protocol::ErrorCode;
use crate::revision::RevisionId;
use crate::server;
use crate::version_vector::VersionVector;

struct Peer {
    client: NetworkClient,
    address: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

impl Peer {
    async fn hub(root: &Path) -> Self {
        Self::at(root, "127.0.0.1:0".parse().unwrap()).await
    }

    async fn at(root: &Path, address: SocketAddr) -> Self {
        let store = LocalStore::open(root, 100).unwrap();
        Self::app(server::router(store), address).await
    }

    async fn app(app: Router, address: SocketAddr) -> Self {
        let listener = TcpListener::bind(address).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (shutdown, receiver) = oneshot::channel();
        let task = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = receiver.await;
                })
                .await
        });
        Self {
            client: NetworkClient::new(&format!("http://{}", address)).unwrap(),
            address,
            shutdown: Some(shutdown),
            task: Some(task),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    async fn stop(mut self) {
        let _ = self.shutdown.take().unwrap().send(());
        tokio::time::timeout(Duration::from_secs(5), self.task.take().unwrap())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(());
        }
    }
}

async fn engine(root: &Path, replica: u32, url: &str) -> (Arc<Mutex<LocalStore>>, Synchronizer) {
    let store = node::open(root.to_path_buf(), replica).await.unwrap();
    let synchronizer = Synchronizer::new(Arc::clone(&store), NetworkClient::new(url).unwrap());
    (store, synchronizer)
}

#[tokio::test]
async fn independent_edits_converge_then_resolution_delete_and_recreation_propagate() {
    let hub_dir = tempfile::tempdir().unwrap();
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let hub = Peer::hub(hub_dir.path()).await;
    let (a, sync_a) = engine(a_dir.path(), 1, &hub.url()).await;
    let (b, sync_b) = engine(b_dir.path(), 2, &hub.url()).await;
    let alice = a.lock().unwrap().write("notes.txt", b"Alice").unwrap();
    let bob = b.lock().unwrap().write("notes.txt", b"Bob").unwrap();
    sync_a.sync_once().await.unwrap();
    sync_b.sync_once().await.unwrap();
    sync_a.sync_once().await.unwrap();
    for store in [&a, &b] {
        let store = store.lock().unwrap();
        assert_eq!(store.current_revisions("notes.txt").len(), 2);
        assert!(store.read("notes.txt").is_err());
        assert_eq!(store.read_version("notes.txt", alice.id).unwrap(), b"Alice");
        assert_eq!(store.read_version("notes.txt", bob.id).unwrap(), b"Bob");
    }
    a.lock().unwrap().resolve("notes.txt", bob.id).unwrap();
    sync_a.sync_once().await.unwrap();
    sync_b.sync_once().await.unwrap();
    assert_eq!(b.lock().unwrap().read("notes.txt").unwrap(), b"Bob");
    let deleted = a.lock().unwrap().delete("notes.txt").unwrap();
    sync_a.sync_once().await.unwrap();
    sync_b.sync_once().await.unwrap();
    assert!(b.lock().unwrap().list().is_empty());
    assert!(b.lock().unwrap().known().contains(deleted.id));
    let restored = b.lock().unwrap().write("notes.txt", b"restored").unwrap();
    assert_eq!(restored.id, RevisionId { replica: 2, seq: 2 });
    assert!(restored.context.contains(deleted.id));
    sync_b.sync_once().await.unwrap();
    sync_a.sync_once().await.unwrap();
    assert_eq!(a.lock().unwrap().read("notes.txt").unwrap(), b"restored");
    assert_eq!(a.lock().unwrap().known(), b.lock().unwrap().known());
    hub.stop().await;
}

#[tokio::test]
async fn multi_batch_sync_deduplicates_blobs_and_recovers_after_restart() {
    let hub_dir = tempfile::tempdir().unwrap();
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let hub = Peer::hub(hub_dir.path()).await;
    let (a, sync_a) = engine(a_dir.path(), 1, &hub.url()).await;
    for _ in 0..130 {
        a.lock().unwrap().write("notes.txt", b"same bytes").unwrap();
    }
    let report = sync_a.sync_once().await.unwrap();
    assert_eq!(report.pushed, 130);
    assert_eq!(report.uploaded_blobs, 1);
    assert!(!report.more);
    assert_eq!(sync_a.sync_once().await.unwrap(), SyncReport::default());
    let (b, sync_b) = engine(b_dir.path(), 2, &hub.url()).await;
    let report = sync_b.sync_once().await.unwrap();
    assert_eq!(report.pulled, 130);
    assert_eq!(report.downloaded_blobs, 1);
    assert_eq!(b.lock().unwrap().read("notes.txt").unwrap(), b"same bytes");
    drop(sync_b);
    drop(b);
    let (reopened, sync_reopened) = engine(b_dir.path(), 9, &hub.url()).await;
    let revision = reopened
        .lock()
        .unwrap()
        .write("other.txt", b"local")
        .unwrap();
    assert_eq!(revision.id, RevisionId { replica: 2, seq: 1 });
    sync_reopened.sync_once().await.unwrap();
    hub.stop().await;
}

#[tokio::test]
async fn failed_connection_can_be_retried_after_the_peer_restarts() {
    let hub_dir = tempfile::tempdir().unwrap();
    let a_dir = tempfile::tempdir().unwrap();
    let hub = Peer::hub(hub_dir.path()).await;
    let address = hub.address;
    let (a, synchronizer) = engine(a_dir.path(), 1, &hub.url()).await;
    synchronizer.sync_once().await.unwrap();
    hub.stop().await;
    a.lock().unwrap().write("notes.txt", b"offline").unwrap();
    assert!(synchronizer.sync_once().await.is_err());
    assert_eq!(a.lock().unwrap().known().get(1), 1);
    let hub = Peer::at(hub_dir.path(), address).await;
    assert_eq!(synchronizer.sync_once().await.unwrap().pushed, 1);
    assert_eq!(
        synchronizer.sync_once().await.unwrap(),
        SyncReport::default()
    );
    hub.stop().await;
}

#[tokio::test]
async fn background_sync_pause_resume_and_status_work_through_http() {
    let hub_dir = tempfile::tempdir().unwrap();
    let a_dir = tempfile::tempdir().unwrap();
    let hub = Peer::hub(hub_dir.path()).await;
    let (a, synchronizer) = engine(a_dir.path(), 1, &hub.url()).await;
    let control = SyncControl::new();
    control.set_paused(true).unwrap();
    let local = Peer::app(
        server::router_shared(a, Some(control.clone())),
        "127.0.0.1:0".parse().unwrap(),
    )
    .await;
    let (shutdown, receiver) = watch::channel(false);
    let background = tokio::spawn(node::background(
        synchronizer,
        control.clone(),
        Duration::from_millis(25),
        receiver,
    ));
    local
        .client
        .request(&Request::Write {
            path: String::from("notes.txt"),
            contents: b"paused edit".to_vec(),
            expected: vec![],
        })
        .await
        .unwrap();
    match local.client.request(&Request::SyncStatus).await.unwrap() {
        Response::SyncStatus {
            status: Some(status),
        } => {
            assert!(status.paused);
            assert!(!status.in_progress);
        }
        other => panic!("unexpected status: {:?}", other),
    }
    match hub.client.request(&Request::Summary).await.unwrap() {
        Response::Summary { known } => assert_eq!(known, VersionVector::new()),
        other => panic!("unexpected summary: {:?}", other),
    }
    local
        .client
        .request(&Request::SetSyncPaused { paused: false })
        .await
        .unwrap();
    local.client.request(&Request::SyncNow).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let response = hub.client.request(&Request::Summary).await.unwrap();
            if let Response::Summary { known } = response {
                if known.get(1) == 1 && control.status().unwrap().last_report.is_some() {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(control.status().unwrap().last_error.is_none());
    shutdown.send(true).unwrap();
    background.await.unwrap().unwrap();
    local.stop().await;
    hub.stop().await;
}

#[tokio::test]
async fn sync_api_rejects_wrong_hashes_missing_blobs_gaps_and_metadata_collisions() {
    let directory = tempfile::tempdir().unwrap();
    let hub = Peer::hub(directory.path()).await;
    let blob_id = BlobStore::id_for(b"valid");
    let revision = FileRevision {
        id: RevisionId { replica: 1, seq: 1 },
        path: String::from("notes.txt"),
        blob_id: blob_id.clone(),
        is_deleted: false,
        context: VersionVector::new(),
    };
    let wrong = Request::PutBlob {
        blob_id: blob_id.clone(),
        contents: b"wrong".to_vec(),
    };
    assert_eq!(
        hub.client.request(&wrong).await.unwrap_err().code,
        Some(ErrorCode::InvalidRequest)
    );
    assert_eq!(
        hub.client
            .request(&Request::Import {
                revisions: vec![revision.clone()]
            })
            .await
            .unwrap_err()
            .code,
        Some(ErrorCode::InvalidRequest)
    );
    hub.client
        .request(&Request::PutBlob {
            blob_id,
            contents: b"valid".to_vec(),
        })
        .await
        .unwrap();
    let mut gap = revision.clone();
    gap.id.seq = 2;
    assert_eq!(
        hub.client
            .request(&Request::Import {
                revisions: vec![gap]
            })
            .await
            .unwrap_err()
            .code,
        Some(ErrorCode::InvalidRequest)
    );
    for expected_added in [1, 0] {
        match hub
            .client
            .request(&Request::Import {
                revisions: vec![revision.clone()],
            })
            .await
            .unwrap()
        {
            Response::Imported { added, known } => {
                assert_eq!(added, expected_added);
                assert_eq!(known.get(1), 1);
            }
            other => panic!("unexpected import: {:?}", other),
        }
    }
    let mut changed = revision;
    changed.is_deleted = true;
    assert_eq!(
        hub.client
            .request(&Request::Import {
                revisions: vec![changed]
            })
            .await
            .unwrap_err()
            .code,
        Some(ErrorCode::InvalidRequest)
    );
    assert_eq!(
        hub.client
            .request(&Request::Changes {
                known: VersionVector::new(),
                limit: 0
            })
            .await
            .unwrap_err()
            .code,
        Some(ErrorCode::InvalidRequest)
    );
    hub.stop().await;
}

async fn dishonest_peer(Json(request): Json<Request>) -> Json<Response> {
    let blob_id = BlobStore::id_for(b"valid");
    let response = match request {
        Request::Summary => Response::Summary {
            known: VersionVector::from_entries(&[(2, 1)]),
        },
        Request::Changes { .. } => Response::Changes {
            revisions: vec![FileRevision {
                id: RevisionId { replica: 2, seq: 1 },
                path: String::from("notes.txt"),
                blob_id,
                is_deleted: false,
                context: VersionVector::new(),
            }],
            more: false,
        },
        Request::GetBlob { .. } => Response::Blob {
            blob_id,
            contents: b"tampered".to_vec(),
        },
        _ => panic!("unexpected request to dishonest peer"),
    };
    Json(response)
}

#[tokio::test]
async fn corrupted_peer_bytes_are_rejected_before_metadata_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let peer = Peer::app(
        Router::new().route("/api", post(dishonest_peer)),
        "127.0.0.1:0".parse().unwrap(),
    )
    .await;
    let (store, synchronizer) = engine(directory.path(), 1, &peer.url()).await;
    let error = synchronizer.sync_once().await.unwrap_err();
    assert!(error.contains("hash"));
    assert_eq!(store.lock().unwrap().known(), VersionVector::new());
    assert!(store.lock().unwrap().list().is_empty());
    assert_eq!(
        std::fs::read_dir(directory.path().join("blobs"))
            .unwrap()
            .count(),
        0
    );
    peer.stop().await;
}

#[test]
fn sync_controls_preserve_pause_and_clear_errors_after_success() {
    let control = SyncControl::new();
    control.set_paused(true).unwrap();
    assert!(!control.started().unwrap());
    control.set_paused(false).unwrap();
    assert!(control.started().unwrap());
    control.finished(Err(String::from("offline"))).unwrap();
    assert_eq!(
        control.status().unwrap().last_error.as_deref(),
        Some("offline")
    );
    control.finished(Ok(SyncReport::default())).unwrap();
    let status = control.status().unwrap();
    assert!(!status.in_progress);
    assert!(status.last_error.is_none());
    assert!(status.last_report.is_some());
}
