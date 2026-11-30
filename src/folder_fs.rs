use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};

use crate::blob_store::BlobStore;
use crate::file_path;
use crate::folder_state::Operation;
use crate::protocol::MAX_FILE_BYTES;

pub fn identity(metadata: &fs::Metadata) -> Result<String, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        Err(String::from(
            "working folders currently require macOS or Linux",
        ))
    }
}

fn open_child(parent: &Dir, name: &str) -> io::Result<Dir> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
    }
    let file = parent.open_with(name, &options)?;
    Ok(Dir::from_std_file(file.into_std()))
}

pub const PRIVATE: &str = ".mini-icloud";
static NEXT_OPERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct Scan {
    pub files: BTreeMap<String, String>,
    pub directories: BTreeSet<String>,
    pub blocked: BTreeMap<String, String>,
}

pub struct WorkingFolder {
    pub root: Dir,
    pub private: Dir,
    path: PathBuf,
}

pub fn validate(path: &str) -> Result<(), String> {
    file_path::validate(path)?;
    if path
        .split('/')
        .next()
        .unwrap_or("")
        .eq_ignore_ascii_case(PRIVATE)
    {
        return Err(String::from("the .mini-icloud directory is reserved"));
    }
    Ok(())
}

pub fn sync_dir(directory: &Dir) -> io::Result<()> {
    directory.open(".")?.sync_all()
}

pub fn write_new(directory: &Dir, name: &str, contents: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = directory.open_with(name, &options)?;
    file.write_all(contents)?;
    file.sync_all()?;
    sync_dir(directory)
}

impl WorkingFolder {
    pub fn open(
        path: &Path,
        state_root: &Path,
        expected_identity: &str,
        allow_create: bool,
    ) -> Result<Self, String> {
        let root =
            Dir::open_ambient_dir(path, ambient_authority()).map_err(|error| error.to_string())?;
        let opened = root
            .try_clone()
            .map_err(|error| error.to_string())?
            .into_std_file()
            .metadata()
            .map_err(|error| error.to_string())?;
        if identity(&opened)? != expected_identity {
            return Err(String::from("working root changed while opening"));
        }
        let created = if allow_create {
            match root.create_dir(PRIVATE) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
                Err(error) => return Err(error.to_string()),
            }
        } else {
            false
        };
        let metadata = root
            .symlink_metadata(PRIVATE)
            .map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(String::from("reserved folder must be a real directory"));
        }
        let private = open_child(&root, PRIVATE).map_err(|error| error.to_string())?;
        let owner = state_root
            .to_str()
            .ok_or("state path must be UTF-8")?
            .as_bytes();
        if created {
            write_new(&private, "owner", owner).map_err(|error| error.to_string())?;
            sync_dir(&root).map_err(|error| error.to_string())?;
        } else if private
            .read("owner")
            .map_err(|_| {
                String::from("existing .mini-icloud directory is not owned by this store")
            })?
            .as_slice()
            != owner
        {
            return Err(String::from("working folder belongs to another store"));
        }
        Ok(Self {
            root,
            private,
            path: path.to_path_buf(),
        })
    }

    // Keep operating on the selected directory, never a replacement root or archive.
    pub fn check_root(&self) -> Result<(), String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let actual = fs::symlink_metadata(&self.path).map_err(|error| error.to_string())?;
            let opened = self
                .root
                .try_clone()
                .map_err(|error| error.to_string())?
                .into_std_file()
                .metadata()
                .map_err(|error| error.to_string())?;
            if actual.file_type().is_symlink()
                || (actual.dev(), actual.ino()) != (opened.dev(), opened.ino())
            {
                return Err(String::from(
                    "working folder was moved or replaced; no changes applied",
                ));
            }
            let metadata = self
                .root
                .symlink_metadata(PRIVATE)
                .map_err(|error| error.to_string())?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(String::from("recovery archive was replaced"));
            }
            let actual = open_child(&self.root, PRIVATE)
                .map_err(|error| error.to_string())?
                .into_std_file()
                .metadata()
                .map_err(|error| error.to_string())?;
            let opened = self
                .private
                .try_clone()
                .map_err(|error| error.to_string())?
                .into_std_file()
                .metadata()
                .map_err(|error| error.to_string())?;
            if (actual.dev(), actual.ino()) != (opened.dev(), opened.ino()) {
                return Err(String::from("recovery archive was replaced"));
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            Err(String::from(
                "working folders currently require macOS or Linux",
            ))
        }
    }

    pub fn parent(&self, path: &str, create: bool) -> Result<Option<(Dir, String)>, String> {
        self.check_root()?;
        validate(path)?;
        let mut directory = self.root.try_clone().map_err(|error| error.to_string())?;
        let components: Vec<&str> = path.split('/').collect();
        for name in &components[..components.len() - 1] {
            let metadata = match directory.symlink_metadata(name) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound && !create => {
                    return Ok(None)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match directory.create_dir(name) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    sync_dir(&directory).map_err(|error| error.to_string())?;
                    directory
                        .symlink_metadata(name)
                        .map_err(|error| error.to_string())?
                }
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(String::from("a parent is a symlink or is not a directory"));
            }
            directory = open_child(&directory, name).map_err(|error| error.to_string())?;
        }
        Ok(Some((directory, components.last().unwrap().to_string())))
    }

    pub fn read(&self, path: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        match self.parent(path, false)? {
            Some((parent, name)) => read_leaf(&parent, &name),
            None => Ok(None),
        }
    }

    pub fn scan(&self) -> Result<Scan, String> {
        self.check_root()?;
        let mut scan = Scan::default();
        let mut entries = 0;
        walk(&self.root, "", 0, &mut entries, &mut scan)?;
        Ok(scan)
    }

    pub fn allocate(&self, mut operation: Operation) -> Result<Operation, String> {
        self.check_root()?;
        for _ in 0..128 {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_nanos();
            let counter = NEXT_OPERATION.fetch_add(1, Ordering::Relaxed);
            let name = format!("op-{}-{}-{}", time, std::process::id(), counter);
            match self.private.create_dir(&name) {
                Ok(()) => {
                    operation.archive = name.clone();
                    let directory =
                        open_child(&self.private, &name).map_err(|error| error.to_string())?;
                    let info =
                        serde_json::to_vec_pretty(&operation).map_err(|error| error.to_string())?;
                    write_new(&directory, "info.json", &info).map_err(|error| error.to_string())?;
                    sync_dir(&self.private).map_err(|error| error.to_string())?;
                    return Ok(operation);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Err(String::from("cannot allocate a recovery directory"))
    }

    pub fn apply(&self, operation: &Operation, contents: Option<&[u8]>) -> Result<(), String> {
        self.check_root()?;
        if contents.map(BlobStore::id_for) != operation.after {
            return Err(String::from("apply bytes do not match journal"));
        }
        let metadata = self
            .private
            .symlink_metadata(&operation.archive)
            .map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(String::from("invalid recovery directory"));
        }
        let archive =
            open_child(&self.private, &operation.archive).map_err(|error| error.to_string())?;
        let info: Operation = serde_json::from_slice(
            &archive
                .read("info.json")
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        if &info != operation {
            return Err(String::from("recovery journal does not match its archive"));
        }
        let (parent, name) = self
            .parent(&operation.path, true)?
            .ok_or("missing destination parent")?;
        let actual = read_leaf(&parent, &name)?.map(|(hash, _)| hash);
        if actual == operation.after {
            if archive.symlink_metadata("new").is_ok() {
                archive
                    .remove_file("new")
                    .map_err(|error| error.to_string())?;
                sync_dir(&archive).map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        if actual == operation.before && actual.is_some() {
            if archive.symlink_metadata("original").is_ok() {
                return Err(String::from(
                    "a new file appeared after archiving; keeping both copies",
                ));
            }
            parent
                .rename(&name, &archive, "original")
                .map_err(|error| error.to_string())?;
            sync_dir(&parent).map_err(|error| error.to_string())?;
            sync_dir(&archive).map_err(|error| error.to_string())?;
            let preserved = match read_leaf(&archive, "original") {
                Ok(value) => value.map(|(hash, _)| hash),
                Err(error) => {
                    let _ = archive.hard_link("original", &parent, &name);
                    let _ = sync_dir(&parent);
                    return Err(format!(
                        "{}; original retained at {}/{}/original",
                        error, PRIVATE, operation.archive
                    ));
                }
            };
            if preserved != operation.before {
                // Restore without replacing anything a native editor may have recreated.
                let _ = archive.hard_link("original", &parent, &name);
                let _ = sync_dir(&parent);
                return Err(String::from("file changed while archiving; its bytes were preserved in the recovery directory"));
            }
        } else if actual.is_some() {
            return Err(String::from(
                "file changed during apply; leaving it untouched",
            ));
        } else if operation.before.is_some() {
            let preserved = read_leaf(&archive, "original")?.map(|(hash, _)| hash);
            if preserved != operation.before {
                return Err(String::from(
                    "file disappeared or archive changed; manual choice required",
                ));
            }
        }
        if let Some(contents) = contents {
            if Some(BlobStore::id_for(contents)) != operation.after {
                return Err(String::from("apply bytes do not match journal"));
            }
            if let Some((hash, _)) = read_leaf(&archive, "new")? {
                if Some(hash) != operation.after {
                    archive
                        .remove_file("new")
                        .map_err(|error| error.to_string())?;
                }
            }
            if read_leaf(&archive, "new")?.is_none() {
                write_new(&archive, "new", contents).map_err(|error| error.to_string())?;
            }
            archive
                .hard_link("new", &parent, &name)
                .map_err(|error| error.to_string())?;
            sync_dir(&parent).map_err(|error| error.to_string())?;
            // Only our staging file is removed. User originals remain in the archive.
            archive
                .remove_file("new")
                .map_err(|error| error.to_string())?;
            sync_dir(&archive).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

fn read_leaf(directory: &Dir, name: &str) -> Result<Option<(String, Vec<u8>)>, String> {
    let metadata = match directory.symlink_metadata(name) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(String::from(
            "symlinks and non-file entries are not imported or replaced",
        ));
    }
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(String::from(
            "file exceeds the current 1 MiB transfer limit",
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = directory
        .open_with(name, &options)
        .map_err(|error| error.to_string())?;
    let before = file.metadata().map_err(|error| error.to_string())?;
    if !before.is_file() {
        return Err(String::from("file changed type while reading"));
    }
    let mut contents = Vec::new();
    (&mut file)
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut contents)
        .map_err(|error| error.to_string())?;
    let after = file.metadata().map_err(|error| error.to_string())?;
    let current = directory
        .symlink_metadata(name)
        .map_err(|error| error.to_string())?;
    if contents.len() > MAX_FILE_BYTES
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || current.file_type().is_symlink()
        || !current.is_file()
        || current.len() != after.len()
        || current.modified().ok() != after.modified().ok()
    {
        return Err(String::from("file changed while reading; will retry"));
    }
    Ok(Some((BlobStore::id_for(&contents), contents)))
}

fn walk(
    directory: &Dir,
    prefix: &str,
    depth: usize,
    count: &mut usize,
    scan: &mut Scan,
) -> Result<(), String> {
    if depth > 64 {
        return Err(String::from(
            "folder depth limit reached; no deletions inferred",
        ));
    }
    for entry in directory.entries().map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or("non-UTF-8 filename; no deletions inferred")?;
        if prefix.is_empty() && name == PRIVATE {
            continue;
        }
        *count += 1;
        if *count > 10_000 {
            return Err(String::from(
                "folder entry limit reached; no deletions inferred",
            ));
        }
        let path = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", prefix, name)
        };
        if let Err(error) = validate(&path) {
            scan.blocked.insert(path, error);
            continue;
        }
        let metadata = directory
            .symlink_metadata(name)
            .map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            scan.blocked
                .insert(path, String::from("symlinks are not followed"));
        } else if metadata.is_dir() {
            scan.directories.insert(path.clone());
            walk(
                &open_child(directory, name).map_err(|error| error.to_string())?,
                &path,
                depth + 1,
                count,
                scan,
            )?;
        } else {
            match read_leaf(directory, name) {
                Ok(Some((hash, _))) => {
                    scan.files.insert(path, hash);
                }
                Ok(None) => {
                    return Err(String::from(
                        "folder changed during scan; no deletions inferred",
                    ))
                }
                Err(error) => {
                    scan.blocked.insert(path, error);
                }
            }
        }
    }
    Ok(())
}
