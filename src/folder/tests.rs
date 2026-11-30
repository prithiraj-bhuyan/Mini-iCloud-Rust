use super::*;
use crate::blob_store::BlobStore;
use crate::folder_fs::{sync_dir, PRIVATE};

struct Fixture {
    _directory: tempfile::TempDir,
    state: PathBuf,
    work: PathBuf,
    store: LocalStore,
    link: FolderLink,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("state");
        let work = directory.path().join("work");
        let store = LocalStore::open(&state, 1).unwrap();
        let link = FolderLink::open(&state, &work).unwrap();
        Self {
            _directory: directory,
            state,
            work,
            store,
            link,
        }
    }

    fn poll(&mut self) -> FolderReport {
        self.link.reconcile(&mut self.store).unwrap()
    }

    fn plan(&mut self, before: &[u8], after: &[u8]) -> Operation {
        let revision = self.store.write("notes.txt", after).unwrap();
        let operation = self
            .link
            .filesystem
            .allocate(Operation {
                path: String::from("notes.txt"),
                before: Some(BlobStore::id_for(before)),
                after: Some(revision.blob_id),
                heads: vec![revision.id],
                archive: String::new(),
            })
            .unwrap();
        self.link.state.start(&operation).unwrap();
        operation
    }
}

fn originals(work: &Path) -> Vec<Vec<u8>> {
    let mut contents = Vec::new();
    for entry in fs::read_dir(work.join(PRIVATE)).unwrap() {
        let path = entry.unwrap().path().join("original");
        if let Ok(bytes) = fs::read(path) {
            contents.push(bytes);
        }
    }
    contents
}

fn transfer(source: &LocalStore, target: &mut LocalStore) {
    let revisions = source.changes_since(&target.known(), 64).unwrap().0;
    for revision in &revisions {
        target
            .put_blob(&source.get_blob(&revision.blob_id).unwrap())
            .unwrap();
    }
    target.import(&revisions).unwrap();
}

#[test]
fn nested_binary_and_hidden_files_import_without_a_feedback_loop() {
    let mut fixture = Fixture::new();
    fs::create_dir(fixture.work.join("docs")).unwrap();
    fs::write(fixture.work.join("docs/data.bin"), [0, 255, 128, 10]).unwrap();
    fs::write(fixture.work.join(".env"), b"example").unwrap();
    assert_eq!(fixture.poll().imported, 2);
    assert_eq!(
        fixture.store.read("docs/data.bin").unwrap(),
        vec![0, 255, 128, 10]
    );
    let known = fixture.store.known();
    let quiet = fixture.poll();
    assert_eq!(
        quiet.imported + quiet.applied + quiet.removed + quiet.adopted,
        0
    );
    fixture.link = FolderLink::open(&fixture.state, &fixture.work).unwrap();
    fixture.poll();
    assert_eq!(fixture.store.known(), known);
    assert_eq!(
        fixture.store.list(),
        vec![String::from(".env"), String::from("docs/data.bin")]
    );
}

#[test]
fn store_updates_and_deletes_are_applied_with_recoverable_originals() {
    let mut fixture = Fixture::new();
    fixture.store.write("docs/notes.txt", b"one").unwrap();
    assert_eq!(fixture.poll().applied, 1);
    fixture.store.write("docs/notes.txt", b"two").unwrap();
    fixture.poll();
    assert_eq!(
        fs::read(fixture.work.join("docs/notes.txt")).unwrap(),
        b"two"
    );
    assert!(originals(&fixture.work).contains(&b"one".to_vec()));
    fixture.store.delete("docs/notes.txt").unwrap();
    assert_eq!(fixture.poll().removed, 1);
    assert!(!fixture.work.join("docs/notes.txt").exists());
    assert!(originals(&fixture.work).contains(&b"two".to_vec()));
    fixture.poll();
    assert_eq!(fixture.store.known().get(1), 3);
    fixture.store.write("docs/notes.txt", b"restored").unwrap();
    fixture.poll();
    assert_eq!(
        fs::read(fixture.work.join("docs/notes.txt")).unwrap(),
        b"restored"
    );
}

#[test]
fn deleting_a_tracked_disk_file_creates_one_durable_tombstone() {
    let mut fixture = Fixture::new();
    fs::write(fixture.work.join("notes.txt"), b"original").unwrap();
    fixture.poll();
    fs::remove_file(fixture.work.join("notes.txt")).unwrap();
    assert_eq!(fixture.poll().imported, 1);
    assert!(fixture.store.current_revisions("notes.txt")[0].is_deleted);
    fixture.link = FolderLink::open(&fixture.state, &fixture.work).unwrap();
    fixture.poll();
    assert_eq!(fixture.store.known().get(1), 2);
    assert!(!fixture.work.join("notes.txt").exists());
}

#[test]
fn simultaneous_disk_and_store_changes_wait_for_an_explicit_choice() {
    for keep_disk in [false, true] {
        let mut fixture = Fixture::new();
        fs::write(fixture.work.join("notes.txt"), b"original").unwrap();
        fixture.poll();
        fixture.store.write("notes.txt", b"store edit").unwrap();
        fs::write(fixture.work.join("notes.txt"), b"disk edit").unwrap();
        assert_eq!(fixture.poll().blocked.len(), 1);
        assert_eq!(
            fs::read(fixture.work.join("notes.txt")).unwrap(),
            b"disk edit"
        );
        assert_eq!(fixture.store.read("notes.txt").unwrap(), b"store edit");
        if keep_disk {
            fixture.link.adopt(&mut fixture.store, "notes.txt").unwrap();
            assert_eq!(fixture.store.read("notes.txt").unwrap(), b"disk edit");
        } else {
            fixture.link.accept(&fixture.store, "notes.txt").unwrap();
            assert!(originals(&fixture.work).contains(&b"disk edit".to_vec()));
            assert_eq!(
                fs::read(fixture.work.join("notes.txt")).unwrap(),
                b"store edit"
            );
        }
        assert!(fixture.poll().blocked.is_empty());
    }
}

#[test]
fn first_attach_never_overwrites_a_different_existing_file() {
    let mut fixture = Fixture::new();
    fixture.store.write("notes.txt", b"store").unwrap();
    fs::write(fixture.work.join("notes.txt"), b"existing native file").unwrap();
    let report = fixture.poll();
    assert_eq!(report.blocked.len(), 1);
    assert_eq!(
        fs::read(fixture.work.join("notes.txt")).unwrap(),
        b"existing native file"
    );
    assert_eq!(fixture.store.read("notes.txt").unwrap(), b"store");
}

#[test]
fn crdt_conflicts_keep_the_working_file_until_the_store_is_resolved() {
    let mut fixture = Fixture::new();
    fs::write(fixture.work.join("notes.txt"), b"Alice").unwrap();
    fixture.poll();
    let peer_dir = tempfile::tempdir().unwrap();
    let mut peer = LocalStore::open(peer_dir.path(), 2).unwrap();
    let bob = peer.write("notes.txt", b"Bob").unwrap();
    transfer(&peer, &mut fixture.store);
    assert_eq!(fixture.poll().blocked.len(), 1);
    assert_eq!(fs::read(fixture.work.join("notes.txt")).unwrap(), b"Alice");
    fixture.store.resolve("notes.txt", bob.id).unwrap();
    assert!(fixture.poll().blocked.is_empty());
    assert_eq!(fs::read(fixture.work.join("notes.txt")).unwrap(), b"Bob");
    assert!(originals(&fixture.work).contains(&b"Alice".to_vec()));
}

#[cfg(unix)]
#[test]
fn symlinks_do_not_escape_the_folder_or_turn_tracked_files_into_deletes() {
    use std::os::unix::fs::symlink;
    let mut fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret"), b"outside").unwrap();
    fs::write(fixture.work.join("notes.txt"), b"tracked").unwrap();
    fixture.poll();
    fs::remove_file(fixture.work.join("notes.txt")).unwrap();
    symlink(
        outside.path().join("secret"),
        fixture.work.join("notes.txt"),
    )
    .unwrap();
    symlink(outside.path(), fixture.work.join("escape")).unwrap();
    fixture.store.write("escape/new.txt", b"remote").unwrap();
    assert!(!fixture.poll().blocked.is_empty());
    assert_eq!(fixture.store.read("notes.txt").unwrap(), b"tracked");
    assert_eq!(fs::read(outside.path().join("secret")).unwrap(), b"outside");
    assert!(!outside.path().join("new.txt").exists());
}

#[test]
fn case_unicode_and_file_directory_collisions_are_blocked_before_writing() {
    let mut fixture = Fixture::new();
    for path in [
        "Docs/a.txt",
        "docs/b.txt",
        "café.txt",
        "cafe\u{301}.txt",
        "file",
        "file/child",
    ] {
        fixture.store.write(path, b"contents").unwrap();
    }
    assert!(fixture.poll().blocked.len() >= 6);
    assert_eq!(fs::read_dir(&fixture.work).unwrap().count(), 1); // Only the owned recovery directory.
}

#[test]
fn oversized_files_are_reported_without_blocking_other_imports_or_deleting_old_data() {
    let mut fixture = Fixture::new();
    fs::write(fixture.work.join("small.txt"), b"small").unwrap();
    fs::write(
        fixture.work.join("large.bin"),
        vec![0; crate::protocol::MAX_FILE_BYTES + 1],
    )
    .unwrap();
    let report = fixture.poll();
    assert_eq!(report.imported, 1);
    assert_eq!(report.blocked.len(), 1);
    fs::write(
        fixture.work.join("small.txt"),
        vec![0; crate::protocol::MAX_FILE_BYTES + 1],
    )
    .unwrap();
    assert_eq!(fixture.poll().blocked.len(), 2);
    assert_eq!(fixture.store.read("small.txt").unwrap(), b"small");
    assert_eq!(fixture.store.known().get(1), 1);
}

#[test]
fn replaced_working_roots_are_not_treated_as_mass_deletions_even_after_reopen() {
    let mut fixture = Fixture::new();
    fs::write(fixture.work.join("notes.txt"), b"tracked").unwrap();
    fixture.poll();
    let saved = fixture.work.with_file_name("saved-work");
    fs::rename(&fixture.work, &saved).unwrap();
    fs::create_dir(&fixture.work).unwrap();
    assert!(fixture.link.reconcile(&mut fixture.store).is_err());
    assert!(FolderLink::open(&fixture.state, &fixture.work).is_err());
    assert_eq!(fixture.store.known().get(1), 1);
    fs::remove_dir(&fixture.work).unwrap();
    fs::rename(saved, &fixture.work).unwrap();
    assert!(fixture.poll().blocked.is_empty());
}

#[test]
fn recovery_finishes_a_rename_interrupted_before_installing_new_bytes() {
    let mut fixture = Fixture::new();
    fixture.store.write("notes.txt", b"one").unwrap();
    fixture.poll();
    let operation = fixture.plan(b"one", b"two");
    let (parent, name) = fixture
        .link
        .filesystem
        .parent("notes.txt", false)
        .unwrap()
        .unwrap();
    let archive = fixture
        .link
        .filesystem
        .private
        .open_dir(&operation.archive)
        .unwrap();
    parent.rename(name, &archive, "original").unwrap();
    sync_dir(&parent).unwrap();
    sync_dir(&archive).unwrap();
    fixture.link = FolderLink::open(&fixture.state, &fixture.work).unwrap();
    assert_eq!(fixture.poll().applied, 1);
    assert_eq!(fs::read(fixture.work.join("notes.txt")).unwrap(), b"two");
    assert!(originals(&fixture.work).contains(&b"one".to_vec()));
    assert!(fixture.link.state.operations().unwrap().is_empty());
    assert_eq!(fixture.store.known().get(1), 2);
}

#[test]
fn recovery_recognizes_installed_bytes_without_creating_a_new_revision() {
    let mut fixture = Fixture::new();
    fixture.store.write("notes.txt", b"one").unwrap();
    fixture.poll();
    let operation = fixture.plan(b"one", b"two");
    fixture
        .link
        .filesystem
        .apply(&operation, Some(b"two"))
        .unwrap();
    fixture.link = FolderLink::open(&fixture.state, &fixture.work).unwrap();
    fixture.poll();
    assert_eq!(fixture.store.known().get(1), 2);
    assert!(fixture.link.state.operations().unwrap().is_empty());
    assert_eq!(fs::read(fixture.work.join("notes.txt")).unwrap(), b"two");
}

#[test]
fn native_changes_during_a_pending_apply_are_kept_until_adopted() {
    let mut fixture = Fixture::new();
    fixture.store.write("notes.txt", b"one").unwrap();
    fixture.poll();
    fixture.plan(b"one", b"two");
    fs::write(fixture.work.join("notes.txt"), b"new native edit").unwrap();
    assert_eq!(fixture.poll().blocked.len(), 1);
    assert_eq!(
        fs::read(fixture.work.join("notes.txt")).unwrap(),
        b"new native edit"
    );
    fixture.link.adopt(&mut fixture.store, "notes.txt").unwrap();
    assert!(fixture.link.state.operations().unwrap().is_empty());
    assert_eq!(fixture.store.read("notes.txt").unwrap(), b"new native edit");
}

#[test]
fn failed_checkpoint_after_import_is_recovered_without_duplicate_revisions() {
    let mut fixture = Fixture::new();
    let connection = rusqlite::Connection::open(fixture.state.join("folder.sqlite")).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_checkpoint BEFORE INSERT ON files BEGIN SELECT RAISE(ABORT, 'checkpoint failure'); END;").unwrap();
    fs::write(fixture.work.join("notes.txt"), b"native").unwrap();
    assert_eq!(fixture.poll().blocked.len(), 1);
    assert_eq!(fixture.store.known().get(1), 1);
    connection
        .execute_batch("DROP TRIGGER fail_checkpoint;")
        .unwrap();
    fixture.link = FolderLink::open(&fixture.state, &fixture.work).unwrap();
    assert_eq!(fixture.poll().adopted, 1);
    assert_eq!(fixture.store.known().get(1), 1);
}

#[test]
fn foreign_recovery_directories_and_nested_state_roots_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("state");
    LocalStore::open(&state, 1).unwrap();
    let working = directory.path().join("work");
    fs::create_dir_all(working.join(PRIVATE)).unwrap();
    fs::write(working.join(PRIVATE).join("user-file"), b"keep").unwrap();
    assert!(FolderLink::open(&state, &working).is_err());
    assert_eq!(
        fs::read(working.join(PRIVATE).join("user-file")).unwrap(),
        b"keep"
    );
    assert!(FolderLink::open(&state, &state.join("nested")).is_err());
}

struct HttpServer {
    url: String,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
}

impl HttpServer {
    async fn start(router: axum::Router) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (shutdown, receiver) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = receiver.await;
                })
                .await
        });
        Self {
            url,
            shutdown: Some(shutdown),
            task: Some(task),
        }
    }

    async fn stop(mut self) {
        let _ = self.shutdown.take().unwrap().send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), self.task.take().unwrap())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

async fn wait_for_file(path: &Path, expected: &[u8]) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if fs::read(path).ok().as_deref() == Some(expected) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn linked_background_clients_exchange_real_files_updates_and_deletes() {
    use crate::network_client::NetworkClient;
    use crate::sync::{SyncControl, Synchronizer};
    let directory = tempfile::tempdir().unwrap();
    let hub_store = LocalStore::open(&directory.path().join("hub"), 100).unwrap();
    let hub = HttpServer::start(crate::server::router(hub_store)).await;
    let a_state = directory.path().join("a-state");
    let b_state = directory.path().join("b-state");
    let a_work = directory.path().join("a-work");
    let b_work = directory.path().join("b-work");
    let a = crate::node::open(a_state.clone(), 1).await.unwrap();
    let b = crate::node::open(b_state.clone(), 2).await.unwrap();
    let a_folder = FolderWorker::open(a_state, a_work.clone(), Arc::clone(&a))
        .await
        .unwrap();
    let b_folder = FolderWorker::open(b_state, b_work.clone(), Arc::clone(&b))
        .await
        .unwrap();
    let (a_stop, a_receive) = tokio::sync::watch::channel(false);
    let (b_stop, b_receive) = tokio::sync::watch::channel(false);
    let period = std::time::Duration::from_millis(25);
    let a_task = tokio::spawn(crate::node::background_linked(
        Synchronizer::new(Arc::clone(&a), NetworkClient::new(&hub.url).unwrap()),
        SyncControl::new(),
        period,
        a_receive,
        Some(a_folder),
    ));
    let b_task = tokio::spawn(crate::node::background_linked(
        Synchronizer::new(Arc::clone(&b), NetworkClient::new(&hub.url).unwrap()),
        SyncControl::new(),
        period,
        b_receive,
        Some(b_folder),
    ));
    fs::write(a_work.join("notes.txt"), b"from disk").unwrap();
    wait_for_file(&b_work.join("notes.txt"), b"from disk").await;
    assert_eq!(b.lock().unwrap().known().get(2), 0); // Materializing a download is not a new edit.
    fs::write(a_work.join("notes.txt"), b"updated on disk").unwrap();
    wait_for_file(&b_work.join("notes.txt"), b"updated on disk").await;
    fs::remove_file(a_work.join("notes.txt")).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if b.lock().unwrap().known().get(1) == 3 && !b_work.join("notes.txt").exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(originals(&b_work).contains(&b"updated on disk".to_vec()));
    a_stop.send(true).unwrap();
    b_stop.send(true).unwrap();
    a_task.await.unwrap().unwrap();
    b_task.await.unwrap().unwrap();
    hub.stop().await;
}

#[tokio::test]
async fn http_folder_choices_check_versions_before_resolving_native_changes() {
    use crate::network_client::NetworkClient;
    use crate::protocol::{ErrorCode, Request, Response};
    use crate::sync::SyncControl;
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("state");
    let working = directory.path().join("working");
    let store = crate::node::open(state.clone(), 1).await.unwrap();
    let folder = FolderWorker::open(state, working.clone(), Arc::clone(&store))
        .await
        .unwrap();
    fs::write(working.join("notes.txt"), b"original").unwrap();
    folder.reconcile().await.unwrap();
    let stale = store.lock().unwrap().current_revisions("notes.txt")[0].id;
    let newer = store
        .lock()
        .unwrap()
        .write("notes.txt", b"store edit")
        .unwrap();
    fs::write(working.join("notes.txt"), b"native edit").unwrap();
    assert_eq!(folder.reconcile().await.unwrap().blocked.len(), 1);
    let control = SyncControl::new();
    let server = HttpServer::start(crate::server::router_linked(
        Arc::clone(&store),
        Some(control),
        Some(folder),
    ))
    .await;
    let client = NetworkClient::new(&server.url).unwrap();
    let error = client
        .request(&Request::FolderAdopt {
            path: String::from("notes.txt"),
            expected: vec![stale],
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, Some(ErrorCode::StaleVersions));
    assert_eq!(fs::read(working.join("notes.txt")).unwrap(), b"native edit");
    assert!(matches!(
        client
            .request(&Request::FolderAdopt {
                path: String::from("notes.txt"),
                expected: vec![newer.id],
            })
            .await
            .unwrap(),
        Response::Folder { .. }
    ));
    assert_eq!(
        store.lock().unwrap().read("notes.txt").unwrap(),
        b"native edit"
    );
    match client.request(&Request::SyncStatus).await.unwrap() {
        Response::SyncStatus {
            status: Some(status),
        } => assert!(status.folder.unwrap().last_report.is_some()),
        other => panic!("unexpected status: {:?}", other),
    }
    server.stop().await;
}
