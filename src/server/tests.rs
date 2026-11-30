use std::path::Path;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::*;
use crate::file_revision::FileRevision;
use crate::metadata_store::MetadataStore;
use crate::network_client::NetworkClient;
use crate::version_vector::VersionVector;

struct TestServer {
    client: NetworkClient,
    url: String,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

impl TestServer {
    async fn start(root: &Path, replica: ReplicaId) -> Self {
        let store = LocalStore::open(root, replica).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (shutdown, receiver) = oneshot::channel();
        let task = tokio::spawn(async move {
            axum::serve(listener, router(store))
                .with_graceful_shutdown(async {
                    let _ = receiver.await;
                })
                .await
        });
        Self {
            client: NetworkClient::new(&url).unwrap(),
            url,
            shutdown: Some(shutdown),
            task: Some(task),
        }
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

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(());
        }
    }
}

fn committed(response: Response) -> FileRevision {
    match response {
        Response::Committed { revision } => revision,
        other => panic!("expected a committed revision, got {:?}", other),
    }
}

#[tokio::test]
async fn network_lifecycle_preserves_bytes_tombstones_and_restart_sequences() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 1).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let health = http
        .get(format!("{}/health", server.url))
        .send()
        .await
        .unwrap();
    assert!(health.status().is_success());
    let health: Health = health.json().await.unwrap();
    assert_eq!(health.status, "ok");
    assert_eq!(health.protocol, 1);
    let binary = vec![0, 255, 128, 10];
    let first = committed(
        server
            .client
            .request(&Request::Write {
                path: String::from("notes.txt"),
                contents: binary.clone(),
                expected: vec![],
            })
            .await
            .unwrap(),
    );
    match server
        .client
        .request(&Request::Read {
            path: String::from("notes.txt"),
            version: None,
        })
        .await
        .unwrap()
    {
        Response::File { revision, contents } => {
            assert_eq!(revision, first);
            assert_eq!(contents, binary);
        }
        other => panic!("unexpected read: {:?}", other),
    }
    let deleted = committed(
        server
            .client
            .request(&Request::Delete {
                path: String::from("notes.txt"),
                expected: vec![first.id],
            })
            .await
            .unwrap(),
    );
    assert!(deleted.is_deleted);
    let error = server
        .client
        .request(&Request::Read {
            path: String::from("notes.txt"),
            version: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, Some(ErrorCode::NotFound));
    match server.client.request(&Request::List).await.unwrap() {
        Response::Files { files } => assert!(files.is_empty()),
        other => panic!("unexpected list: {:?}", other),
    }
    match server
        .client
        .request(&Request::Versions {
            path: String::from("notes.txt"),
        })
        .await
        .unwrap()
    {
        Response::Versions { revisions } => assert_eq!(revisions, vec![deleted.clone()]),
        other => panic!("unexpected versions: {:?}", other),
    }
    server.stop().await;

    let reopened = TestServer::start(directory.path(), 9).await;
    let restored = committed(
        reopened
            .client
            .request(&Request::Write {
                path: String::from("notes.txt"),
                contents: b"restored".to_vec(),
                expected: vec![deleted.id],
            })
            .await
            .unwrap(),
    );
    assert_eq!(restored.id, RevisionId { replica: 1, seq: 3 });
    assert!(restored.context.contains(deleted.id));
    reopened.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_simultaneous_creates_cannot_both_commit() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 1).await;
    let left = Request::Write {
        path: String::from("notes.txt"),
        contents: b"left".to_vec(),
        expected: vec![],
    };
    let right = Request::Write {
        path: String::from("notes.txt"),
        contents: b"right".to_vec(),
        expected: vec![],
    };
    let (left, right) = tokio::join!(server.client.request(&left), server.client.request(&right));
    let mut successes = 0;
    for result in [left, right] {
        match result {
            Ok(response) => {
                assert_eq!(committed(response).id.seq, 1);
                successes += 1;
            }
            Err(error) => {
                assert_eq!(error.status, Some(412));
                assert_eq!(error.code, Some(ErrorCode::StaleVersions));
            }
        }
    }
    assert_eq!(successes, 1);
    match server
        .client
        .request(&Request::Versions {
            path: String::from("notes.txt"),
        })
        .await
        .unwrap()
    {
        Response::Versions { revisions } => assert_eq!(revisions.len(), 1),
        other => panic!("unexpected versions: {:?}", other),
    }
    server.stop().await;
}

#[tokio::test]
async fn stale_edits_duplicate_expectations_and_invalid_paths_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 1).await;
    let first = committed(
        server
            .client
            .request(&Request::Write {
                path: String::from("notes.txt"),
                contents: b"original".to_vec(),
                expected: vec![],
            })
            .await
            .unwrap(),
    );
    for request in [
        Request::Write {
            path: String::from("notes.txt"),
            contents: b"stale".to_vec(),
            expected: vec![],
        },
        Request::Delete {
            path: String::from("notes.txt"),
            expected: vec![],
        },
        Request::Resolve {
            path: String::from("notes.txt"),
            chosen: first.id,
            expected: vec![],
        },
    ] {
        assert_eq!(
            server.client.request(&request).await.unwrap_err().code,
            Some(ErrorCode::StaleVersions)
        );
    }
    let duplicate = Request::Delete {
        path: String::from("notes.txt"),
        expected: vec![first.id, first.id],
    };
    assert_eq!(
        server.client.request(&duplicate).await.unwrap_err().status,
        Some(400)
    );
    let invalid = Request::Write {
        path: String::from("../outside"),
        contents: vec![],
        expected: vec![],
    };
    assert_eq!(
        server.client.request(&invalid).await.unwrap_err().code,
        Some(ErrorCode::InvalidRequest)
    );
    server.stop().await;
}

fn seed_delete_edit_conflict(root: &Path) {
    let blobs = crate::blob_store::BlobStore::new(root.join("blobs")).unwrap();
    let original = blobs.put(b"original").unwrap();
    let edited = blobs.put(b"edited").unwrap();
    let mut metadata = MetadataStore::open(&root.join("metadata.sqlite")).unwrap();
    for revision in [
        FileRevision {
            id: RevisionId { replica: 1, seq: 1 },
            path: String::from("notes.txt"),
            blob_id: original.clone(),
            is_deleted: false,
            context: VersionVector::new(),
        },
        FileRevision {
            id: RevisionId { replica: 1, seq: 2 },
            path: String::from("notes.txt"),
            blob_id: original,
            is_deleted: true,
            context: VersionVector::from_entries(&[(1, 1)]),
        },
        FileRevision {
            id: RevisionId { replica: 2, seq: 1 },
            path: String::from("notes.txt"),
            blob_id: edited,
            is_deleted: false,
            context: VersionVector::from_entries(&[(1, 1)]),
        },
    ] {
        metadata.insert_revision(&revision).unwrap();
    }
}

#[tokio::test]
async fn network_conflict_resolution_can_choose_file_or_deletion() {
    for choose_delete in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        seed_delete_edit_conflict(directory.path());
        let server = TestServer::start(directory.path(), 3).await;
        let deletion = RevisionId { replica: 1, seq: 2 };
        let edit = RevisionId { replica: 2, seq: 1 };
        let expected = vec![edit, deletion]; // Expected heads are a set, not an ordering.
        assert_eq!(
            server
                .client
                .request(&Request::Read {
                    path: String::from("notes.txt"),
                    version: None
                })
                .await
                .unwrap_err()
                .code,
            Some(ErrorCode::Conflict)
        );
        assert!(matches!(
            server
                .client
                .request(&Request::Read {
                    path: String::from("notes.txt"),
                    version: Some(edit)
                })
                .await
                .unwrap(),
            Response::File { .. }
        ));
        let missing = Request::Resolve {
            path: String::from("notes.txt"),
            chosen: RevisionId { replica: 9, seq: 1 },
            expected: expected.clone(),
        };
        assert_eq!(
            server.client.request(&missing).await.unwrap_err().code,
            Some(ErrorCode::NotFound)
        );
        let resolved = committed(
            server
                .client
                .request(&Request::Resolve {
                    path: String::from("notes.txt"),
                    chosen: if choose_delete { deletion } else { edit },
                    expected,
                })
                .await
                .unwrap(),
        );
        assert_eq!(resolved.is_deleted, choose_delete);
        assert_eq!(resolved.id, RevisionId { replica: 3, seq: 1 });
        server.stop().await;
        let reopened = LocalStore::open(directory.path(), 3).unwrap();
        if choose_delete {
            assert!(reopened.list().is_empty());
        } else {
            assert_eq!(reopened.read("notes.txt").unwrap(), b"edited");
        }
    }
}

#[tokio::test]
async fn storage_failure_returns_an_error_without_advancing_the_revision() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 1).await;
    let connection = rusqlite::Connection::open(directory.path().join("metadata.sqlite")).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_network_commit BEFORE UPDATE ON local_replica BEGIN SELECT RAISE(ABORT, 'injected failure'); END;").unwrap();
    let request = Request::Write {
        path: String::from("notes.txt"),
        contents: b"notes".to_vec(),
        expected: vec![],
    };
    let error = server.client.request(&request).await.unwrap_err();
    assert_eq!(error.status, Some(500));
    assert_eq!(error.code, Some(ErrorCode::StorageError));
    assert!(!error.message.contains("injected"));
    connection
        .execute_batch("DROP TRIGGER fail_network_commit;")
        .unwrap();
    let saved = committed(server.client.request(&request).await.unwrap());
    assert_eq!(saved.id.seq, 1);
    drop(connection);
    server.stop().await;
}

#[tokio::test]
async fn malformed_messages_and_oversized_files_return_structured_errors() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 1).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for body in ["{", "{\"action\":\"unknown\"}", "{\"action\":\"write\"}"] {
        let response = http
            .post(format!("{}/api", server.url))
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_client_error());
        let error: ApiError = response.json().await.unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    let too_large = Request::Write {
        path: String::from("big.bin"),
        contents: vec![0; MAX_FILE_BYTES + 1],
        expected: vec![],
    };
    let error = server.client.request(&too_large).await.unwrap_err();
    assert_eq!(error.status, Some(413));
    assert_eq!(error.code, Some(ErrorCode::MessageTooLarge));
    let response = http
        .post(format!("{}/api", server.url))
        .header("content-type", "application/json")
        .body(vec![b' '; MAX_MESSAGE_BYTES + 1])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 413);
    assert_eq!(
        response.json::<ApiError>().await.unwrap().code,
        ErrorCode::MessageTooLarge
    );
    server.stop().await;
}

#[tokio::test]
async fn client_deadline_stops_waiting_for_an_unresponsive_peer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (_socket, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let client = NetworkClient::with_timeout(&url, Duration::from_millis(100)).unwrap();
    let error = client.request(&Request::List).await.unwrap_err();
    assert_eq!(error.status, None);
    peer.abort();
    let _ = peer.await;
}

#[tokio::test]
async fn busy_storage_is_rejected_before_starting_another_worker() {
    let directory = tempfile::tempdir().unwrap();
    let state = ServerState {
        store: Arc::new(Mutex::new(LocalStore::open(directory.path(), 1).unwrap())),
        requests: Arc::new(Semaphore::new(0)),
        sync: None,
        folder: None,
    };
    let failure = handle(State(state), Ok(Json(Request::List)))
        .await
        .err()
        .unwrap();
    assert_eq!(failure.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(failure.error.code, ErrorCode::Busy);
}

#[tokio::test]
async fn invalid_origins_and_non_loopback_server_binds_are_rejected() {
    for url in [
        "not a URL",
        "file:///tmp/data",
        "http://localhost/api",
        "http://user:pass@localhost",
    ] {
        assert!(NetworkClient::new(url).is_err());
    }
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("unused");
    assert!(run(root.clone(), 1, "0.0.0.0:0".parse().unwrap())
        .await
        .is_err());
    assert!(!root.exists());
}

#[test]
fn wire_round_trip_preserves_tombstones_binary_bytes_and_full_u64_sequences() {
    let revision = FileRevision {
        id: RevisionId {
            replica: u32::MAX,
            seq: u64::MAX,
        },
        path: String::from("notes.txt"),
        blob_id: String::from("blob"),
        is_deleted: true,
        context: VersionVector::from_entries(&[(u32::MAX, u64::MAX - 1)]),
    };
    let encoded = serde_json::to_vec(&Response::File {
        revision: revision.clone(),
        contents: vec![0, 255, 128],
    })
    .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    let expected_context = serde_json::to_value(vec![(u32::MAX, u64::MAX - 1)]).unwrap();
    assert_eq!(value["revision"]["context"], expected_context);
    match serde_json::from_slice::<Response>(&encoded).unwrap() {
        Response::File {
            revision: decoded,
            contents,
        } => {
            assert_eq!(decoded, revision);
            assert_eq!(contents, vec![0, 255, 128]);
        }
        other => panic!("unexpected message: {:?}", other),
    }
}

#[tokio::test]
async fn browser_info_and_catalog_include_deleted_heads() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 41).await;
    let response = server.client.request(&Request::Info).await.unwrap();
    match response {
        Response::Info { info } => {
            assert_eq!(info.replica, 41);
            assert_eq!(info.max_file_bytes, MAX_FILE_BYTES);
            assert!(!info.sync_enabled);
            assert!(!info.folder_linked);
        }
        other => panic!("expected node info, got {:?}", other),
    }
    let written = committed(
        server
            .client
            .request(&Request::Write {
                path: String::from("restore.txt"),
                contents: b"keep these bytes".to_vec(),
                expected: vec![],
            })
            .await
            .unwrap(),
    );
    let removed = committed(
        server
            .client
            .request(&Request::Delete {
                path: written.path.clone(),
                expected: vec![written.id],
            })
            .await
            .unwrap(),
    );
    match server.client.request(&Request::List).await.unwrap() {
        Response::Files { files } => assert!(files.is_empty()),
        other => panic!("expected visible files, got {:?}", other),
    }
    match server.client.request(&Request::Catalog).await.unwrap() {
        Response::Files { files } => {
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].versions, vec![removed]);
        }
        other => panic!("expected catalog, got {:?}", other),
    }
    server.stop().await;
}

#[tokio::test]
async fn browser_assets_are_embedded_and_have_safe_headers() {
    let directory = tempfile::tempdir().unwrap();
    let server = TestServer::start(directory.path(), 42).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let response = http.get(format!("{}/", server.url)).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(
        response.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert!(response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .contains("object-src 'none'"));
    let html = response.text().await.unwrap();
    assert!(html.contains("Cirrus"));
    let asset = html
        .split("src=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert!(asset.starts_with("/assets/"));
    let response = http
        .get(format!("{}{}", server.url, asset))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    assert!(response.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .contains("javascript"));
    let response = http
        .get(format!("{}/assets/missing.js", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    server.stop().await;
}
