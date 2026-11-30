use std::io::{self, Write};
use std::path::Path;

use crate::local_store::LocalStore;
use crate::revision::{ReplicaId, RevisionId};

const USAGE: &str = "Usage:
  local <folder> <replica> list
  local <folder> <replica> write <path> <text>
  local <folder> <replica> read <path>
  local <folder> <replica> delete <path>
  local <folder> <replica> versions <path>
  local <folder> <replica> read-version <path> <origin> <sequence>
  local <folder> <replica> resolve <path> <origin> <sequence>";

/// A small terminal interface for exercising local storage before networking.
pub fn run(arguments: &[String]) -> Result<(), String> {
    if arguments.len() < 4 || arguments[0] != "local" {
        return Err(String::from(USAGE));
    }
    let initial_replica: ReplicaId = arguments[2]
        .parse()
        .map_err(|_| String::from("replica must be a u32 number"))?;
    let command = arguments[3].as_str();
    // Check the command before creating a storage directory.
    let expected_length = match command {
        "list" => 4,
        "read" | "delete" | "versions" => 5,
        "write" => 6,
        "read-version" | "resolve" => 7,
        _ => return Err(String::from(USAGE)),
    };
    if arguments.len() != expected_length {
        return Err(String::from(USAGE));
    }
    let mut store = LocalStore::open(Path::new(&arguments[1]), initial_replica)?;
    match command {
        "list" => {
            for path in store.list() {
                println!("{}", path);
            }
        }
        "write" => {
            let revision = store.write(&arguments[4], arguments[5].as_bytes())?;
            println!("Saved revision: {:?}", revision.id);
        }
        "read" => {
            let contents = store.read(&arguments[4])?;
            io::stdout()
                .write_all(&contents)
                .map_err(|error| error.to_string())?;
        }
        "delete" => {
            let revision = store.delete(&arguments[4])?;
            println!("Deleted with revision: {:?}", revision.id);
        }
        "versions" => {
            for revision in store.current_revisions(&arguments[4]) {
                println!("{:?}, deleted: {}", revision.id, revision.is_deleted);
            }
        }
        "read-version" | "resolve" => {
            let replica = arguments[5]
                .parse()
                .map_err(|_| String::from("origin must be a u32 number"))?;
            let seq = arguments[6]
                .parse()
                .map_err(|_| String::from("sequence must be a u64 number"))?;
            let id = RevisionId { replica, seq };
            if command == "read-version" {
                let contents = store.read_version(&arguments[4], id)?;
                io::stdout()
                    .write_all(&contents)
                    .map_err(|error| error.to_string())?;
            } else {
                let revision = store.resolve(&arguments[4], id)?;
                println!(
                    "Resolved with revision: {:?}, deleted: {}",
                    revision.id, revision.is_deleted
                );
            }
        }
        _ => return Err(String::from(USAGE)),
    }
    Ok(())
}
