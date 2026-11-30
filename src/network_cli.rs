use std::path::PathBuf;

use crate::network_client::NetworkClient;
use crate::node;
use crate::protocol::Request;
use crate::server;
use crate::sync::Synchronizer;

pub async fn run(arguments: &[String]) -> Result<(), String> {
    match arguments.first().map(String::as_str) {
        Some("serve") if arguments.len() == 4 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let address = arguments[3].parse().map_err(|_| String::from("address must be IP:port"))?;
            server::run(PathBuf::from(&arguments[1]), replica, address).await
        }
        Some("sync") if arguments.len() == 4 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let peer = NetworkClient::new(&arguments[3]).map_err(|error| error.to_string())?;
            let store = node::open(PathBuf::from(&arguments[1]), replica).await?;
            let report = Synchronizer::new(store, peer).sync_once().await?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
            Ok(())
        }
        Some("node") if arguments.len() == 5 => {
            let replica = arguments[2].parse().map_err(|_| String::from("replica must be a u32 number"))?;
            let address = arguments[3].parse().map_err(|_| String::from("address must be IP:port"))?;
            node::run(PathBuf::from(&arguments[1]), replica, address, &arguments[4]).await
        }
        Some("remote") if arguments.len() == 3 => {
            let request: Request = serde_json::from_str(&arguments[2]).map_err(|error| error.to_string())?;
            let client = NetworkClient::new(&arguments[1]).map_err(|error| error.to_string())?;
            let response = client.request(&request).await.map_err(|error| error.to_string())?;
            println!("{}", serde_json::to_string_pretty(&response).map_err(|error| error.to_string())?);
            Ok(())
        }
        _ => Err(String::from("Usage: serve <folder> <initial-replica> <IP:port> | remote <server-url> '<JSON-request>' | sync <folder> <replica> <server-url> | node <folder> <replica> <IP:port> <server-url>")),
    }
}
