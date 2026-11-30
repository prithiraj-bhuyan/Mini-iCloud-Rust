use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::{interval, MissedTickBehavior};

use crate::folder::FolderWorker;
use crate::local_store::LocalStore;
use crate::network_client::NetworkClient;
use crate::revision::ReplicaId;
use crate::server;
use crate::sync::{SyncControl, Synchronizer};

pub async fn open(root: PathBuf, replica: ReplicaId) -> Result<Arc<Mutex<LocalStore>>, String> {
    let store = tokio::task::spawn_blocking(move || LocalStore::open(&root, replica))
        .await
        .map_err(|error| error.to_string())??;
    Ok(Arc::new(Mutex::new(store)))
}

pub async fn background(
    synchronizer: Synchronizer,
    control: SyncControl,
    period: Duration,
    shutdown: watch::Receiver<bool>,
) -> Result<(), String> {
    background_linked(synchronizer, control, period, shutdown, None).await
}

pub async fn background_linked(
    synchronizer: Synchronizer,
    control: SyncControl,
    period: Duration,
    mut shutdown: watch::Receiver<bool>,
    folder: Option<FolderWorker>,
) -> Result<(), String> {
    if period.is_zero() {
        return Err(String::from("sync period must be positive"));
    }
    let mut timer = interval(period);
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        if *shutdown.borrow() {
            return Ok(());
        }
        tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { return Ok(()); }
                continue;
            }
            _ = control.notified() => {}
            _ = timer.tick() => {}
        }
        // Folder edits are still captured while network syncing is paused.
        if let Some(folder) = &folder {
            let result = folder.reconcile().await;
            if let Err(error) = &result {
                eprintln!("folder scan failed: {}", error);
            }
            control.folder_finished(result)?;
        }
        if !control.started()? {
            continue;
        }
        let result = tokio::select! {
            biased;
            _ = shutdown.changed() => {
                control.finished(Err(String::from("sync stopped")))?;
                return Ok(());
            }
            result = synchronizer.sync_once() => result,
        };
        if let Err(error) = &result {
            eprintln!("sync failed; will retry: {}", error);
        }
        control.finished(result)?;
        // Apply committed peer updates even if a later network batch failed.
        if let Some(folder) = &folder {
            let result = folder.reconcile().await;
            if let Err(error) = &result {
                eprintln!("folder apply failed: {}", error);
            }
            control.folder_finished(result)?;
        }
    }
}

pub async fn run(
    root: PathBuf,
    replica: ReplicaId,
    address: SocketAddr,
    peer_url: &str,
) -> Result<(), String> {
    run_linked(root, replica, address, peer_url, None).await
}

pub async fn run_linked(
    root: PathBuf,
    replica: ReplicaId,
    address: SocketAddr,
    peer_url: &str,
    working_folder: Option<PathBuf>,
) -> Result<(), String> {
    if !address.ip().is_loopback() {
        return Err(String::from("node must bind to a loopback address"));
    }
    let peer = NetworkClient::new(peer_url).map_err(|error| error.to_string())?;
    let store = open(root.clone(), replica).await?;
    let folder = match working_folder {
        Some(working) => Some(FolderWorker::open(root, working, Arc::clone(&store)).await?),
        None => None,
    };
    let control = SyncControl::new();
    let synchronizer = Synchronizer::new(Arc::clone(&store), peer);
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| error.to_string())?;
    println!(
        "Node listening at http://{}; peer {}",
        listener.local_addr().map_err(|error| error.to_string())?,
        peer_url
    );
    let (shutdown_send, shutdown_receive) = watch::channel(false);
    let served_folder = folder.clone();
    let sync_task = if folder.is_some() {
        tokio::spawn(background_linked(
            synchronizer,
            control.clone(),
            Duration::from_secs(1),
            shutdown_receive,
            folder,
        ))
    } else {
        tokio::spawn(background(
            synchronizer,
            control.clone(),
            Duration::from_secs(1),
            shutdown_receive,
        ))
    };
    let signal_send = shutdown_send.clone();
    let result = axum::serve(
        listener,
        server::router_linked(store, Some(control), served_folder),
    )
    .with_graceful_shutdown(async move {
        if let Err(error) = tokio::signal::ctrl_c().await {
            eprintln!("shutdown signal failed: {}", error);
        }
        let _ = signal_send.send(true);
    })
    .await;
    let _ = shutdown_send.send(true);
    sync_task.await.map_err(|error| error.to_string())??;
    result.map_err(|error| error.to_string())
}
