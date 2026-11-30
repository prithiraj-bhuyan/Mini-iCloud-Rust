use std::path::PathBuf;

use crate::folder::{FolderLink, FolderReport, FolderWorker};
use crate::local_store::LocalStore;
use crate::network_client::NetworkClient;
use crate::node;
use crate::protocol::Request;
use crate::protocol::SyncReport;
use crate::server;
use crate::sync::Synchronizer;

#[derive(serde::Serialize)]
struct FolderCycle {
    before: FolderReport,
    sync: SyncReport,
    after: FolderReport,
}

pub async fn run(arguments: &[String]) -> Result<(), String> {
    match arguments.first().map(String::as_str) {
        Some("serve") if arguments.len() == 4 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let address = arguments[3].parse().map_err(|_| String::from("address must be IP:port"))?;
            server::run(PathBuf::from(&arguments[1]), replica, address).await
        }
        Some("folder") | Some("folder-adopt") | Some("folder-accept") => {
            let expected = if arguments[0] == "folder" { 4 } else { 5 };
            if arguments.len() != expected { return Err(String::from("Usage: folder <state> <replica> <working-folder> | folder-adopt/folder-accept <state> <replica> <working-folder> <path>")); }
            let arguments = arguments.to_vec();
            let report = tokio::task::spawn_blocking(move || {
                let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
                let state = PathBuf::from(&arguments[1]);
                let working = PathBuf::from(&arguments[3]);
                let mut store = LocalStore::open(&state, replica)?;
                let mut folder = FolderLink::open(&state, &working)?;
                match arguments[0].as_str() {
                    "folder-adopt" => folder.adopt(&mut store, &arguments[4]),
                    "folder-accept" => folder.accept(&store, &arguments[4]),
                    _ => folder.reconcile(&mut store),
                }
            }).await.map_err(|error| error.to_string())??;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
            Ok(())
        }
        Some("folder-sync") if arguments.len() == 5 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let peer = NetworkClient::new(&arguments[4]).map_err(|error| error.to_string())?;
            let root = PathBuf::from(&arguments[1]);
            let store = node::open(root.clone(), replica).await?;
            let folder = FolderWorker::open(root, PathBuf::from(&arguments[3]), std::sync::Arc::clone(&store)).await?;
            let before = folder.reconcile().await?;
            let result = Synchronizer::new(store, peer).sync_once().await;
            let after = folder.reconcile().await?;
            let report = FolderCycle { before, sync: result?, after };
            println!("{}", serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
            Ok(())
        }
        Some("sync") if arguments.len() == 4 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let peer = NetworkClient::new(&arguments[3]).map_err(|error| error.to_string())?;
            let store = node::open(PathBuf::from(&arguments[1]), replica).await?;
            let report = Synchronizer::new(store, peer).sync_once().await?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
            Ok(())
        }
        Some("node") if arguments.len() == 5 || arguments.len() == 6 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let address = arguments[3].parse().map_err(|_| String::from("address must be IP:port"))?;
            if arguments.len() == 6 {
                node::run_linked(PathBuf::from(&arguments[1]), replica, address, &arguments[4], Some(PathBuf::from(&arguments[5]))).await
            } else {
                node::run(PathBuf::from(&arguments[1]), replica, address, &arguments[4]).await
            }
        }
        Some("remote") if arguments.len() == 3 => {
            let request: Request = serde_json::from_str(&arguments[2]).map_err(|error| error.to_string())?;
            let client = NetworkClient::new(&arguments[1]).map_err(|error| error.to_string())?;
            let response = client.request(&request).await.map_err(|error| error.to_string())?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|error| error.to_string())?);
            Ok(())
        }
        _ => Err(String::from("Usage: serve <folder> <initial-replica> <IP:port> | remote <server-url> '<JSON-request>' | sync <folder> <replica> <server-url> | node <state> <replica> <IP:port> <server-url> [working-folder] | folder <state> <replica> <working-folder> | folder-sync <state> <replica> <working-folder> <server-url>")),
    }
}
