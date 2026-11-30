use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::file_revision::FileRevision;
use crate::folder_fs::{self, Scan, WorkingFolder};
use crate::folder_state::{Checkpoint, FolderState, Operation};
use crate::local_store::LocalStore;
use crate::revision::RevisionId;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderIssue {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FolderReport {
    pub imported: usize,
    pub applied: usize,
    pub removed: usize,
    pub adopted: usize,
    pub blocked: Vec<FolderIssue>,
}

pub struct FolderLink {
    filesystem: WorkingFolder,
    state: FolderState,
}

impl FolderLink {
    pub fn open(state_root: &Path, working_root: &Path) -> Result<Self, String> {
        let state_root = fs::canonicalize(state_root).map_err(|error| error.to_string())?;
        if let Ok(metadata) = fs::symlink_metadata(working_root) {
            if metadata.file_type().is_symlink() {
                return Err(String::from("working folder root cannot be a symlink"));
            }
        }
        fs::create_dir_all(working_root).map_err(|error| error.to_string())?;
        let working_root = fs::canonicalize(working_root).map_err(|error| error.to_string())?;
        if state_root.starts_with(&working_root) || working_root.starts_with(&state_root) {
            return Err(String::from(
                "working folder and storage folder must be separate and not nested",
            ));
        }
        let identity =
            folder_fs::identity(&fs::metadata(&working_root).map_err(|error| error.to_string())?)?;
        let state = FolderState::open(
            &state_root,
            working_root.to_str().ok_or("working path must be UTF-8")?,
            &identity,
        )?;
        let filesystem =
            WorkingFolder::open(&working_root, &state_root, &identity, state.newly_bound)?;
        Ok(Self { filesystem, state })
    }

    pub fn reconcile(&mut self, store: &mut LocalStore) -> Result<FolderReport, String> {
        let mut report = FolderReport::default();
        let mut scan = self.filesystem.scan()?;
        let mut issues = namespace_issues(&scan, store);
        let operations = self.state.operations()?;
        for operation in &operations {
            if protected(&issues, &operation.path) {
                continue;
            }
            let result = self.finish_operation(operation, store);
            match result {
                Ok(()) => {
                    if operation.after.is_some() {
                        report.applied += 1;
                    } else {
                        report.removed += 1;
                    }
                }
                Err(reason) => {
                    issues.insert(operation.path.clone(), reason);
                }
            }
        }
        if !operations.is_empty() {
            scan = self.filesystem.scan()?;
        }
        issues.extend(namespace_issues(&scan, store));
        let checkpoints = self.state.checkpoints()?;
        let mut paths: BTreeSet<String> = store.all_paths().into_iter().collect();
        paths.extend(scan.files.keys().cloned());
        paths.extend(checkpoints.keys().cloned());
        for path in paths {
            if protected(&issues, &path) {
                continue;
            }
            if let Err(reason) = folder_fs::validate(&path) {
                issues.insert(path, reason);
                continue;
            }
            let disk = scan.files.get(&path).cloned();
            match self.reconcile_path(
                store,
                &path,
                disk,
                scan.directories.contains(&path),
                checkpoints.get(&path),
                &mut report,
            ) {
                Ok(()) => {}
                Err(reason) => {
                    issues.insert(path, reason);
                }
            }
        }
        for (path, reason) in issues {
            report.blocked.push(FolderIssue { path, reason });
        }
        Ok(report)
    }

    fn reconcile_path(
        &mut self,
        store: &mut LocalStore,
        path: &str,
        disk: Option<String>,
        directory: bool,
        baseline: Option<&Checkpoint>,
        report: &mut FolderReport,
    ) -> Result<(), String> {
        let versions = current(store, path);
        let heads = ids(&versions);
        if let Some(baseline) = baseline {
            for id in &baseline.heads {
                if !store.known().contains(*id) {
                    return Err(String::from(
                        "folder checkpoint refers to missing store history",
                    ));
                }
            }
        }
        let desired = desired(&versions)?;
        if let Some(baseline) = baseline {
            if heads == baseline.heads && desired != baseline.blob_id {
                return Err(String::from(
                    "folder checkpoint contents do not match their store versions",
                ));
            }
            if !directory && disk == baseline.blob_id && heads == baseline.heads {
                return Ok(());
            }
        }
        if directory {
            if desired.is_none() && !versions.is_empty() {
                self.state.complete(
                    path,
                    &Checkpoint {
                        blob_id: None,
                        heads,
                    },
                )?;
                return Ok(());
            }
            return Err(String::from("file path is occupied by a directory"));
        }
        // This also recovers a crash after a store commit but before checkpointing.
        if !versions.is_empty() && disk == desired {
            self.state.complete(
                path,
                &Checkpoint {
                    blob_id: disk,
                    heads,
                },
            )?;
            report.adopted += 1;
            return Ok(());
        }
        match baseline {
            None => {
                if versions.is_empty() && disk.is_some() {
                    self.import_disk(store, path, disk, report)
                } else if disk.is_some() {
                    Err(String::from("disk and store differ on first attach; choose folder-adopt or folder-accept"))
                } else if !versions.is_empty() {
                    self.apply_change(store, path, None, desired, heads, report)
                } else {
                    Ok(())
                }
            }
            Some(baseline) => {
                if disk != baseline.blob_id {
                    if heads != baseline.heads {
                        return Err(String::from(
                            "disk and store both changed; file kept for an explicit choice",
                        ));
                    }
                    self.import_disk(store, path, disk, report)
                } else if heads != baseline.heads {
                    self.apply_change(store, path, disk, desired, heads, report)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn import_disk(
        &mut self,
        store: &mut LocalStore,
        path: &str,
        expected: Option<String>,
        report: &mut FolderReport,
    ) -> Result<(), String> {
        let actual = self.filesystem.read(path)?;
        if actual.as_ref().map(|(hash, _)| hash.clone()) != expected {
            return Err(String::from("file changed since scan; will retry"));
        }
        let revision = match actual {
            Some((_, contents)) => store.write(path, &contents)?,
            None => store.delete(path)?,
        };
        let blob_id = if revision.is_deleted {
            None
        } else {
            Some(revision.blob_id)
        };
        self.state.complete(
            path,
            &Checkpoint {
                blob_id,
                heads: vec![revision.id],
            },
        )?;
        report.imported += 1;
        Ok(())
    }

    fn apply_change(
        &mut self,
        store: &LocalStore,
        path: &str,
        before: Option<String>,
        after: Option<String>,
        heads: Vec<RevisionId>,
        report: &mut FolderReport,
    ) -> Result<(), String> {
        let operation = self.filesystem.allocate(Operation {
            path: path.to_string(),
            before,
            after,
            heads,
            archive: String::new(),
        })?;
        self.state.start(&operation)?;
        self.finish_operation(&operation, store)?;
        if operation.after.is_some() {
            report.applied += 1;
        } else {
            report.removed += 1;
        }
        Ok(())
    }

    fn finish_operation(
        &mut self,
        operation: &Operation,
        store: &LocalStore,
    ) -> Result<(), String> {
        folder_fs::validate(&operation.path)?;
        let versions = current(store, &operation.path);
        if ids(&versions) != operation.heads {
            return Err(String::from(
                "store changed during an interrupted apply; choose folder-adopt or folder-accept",
            ));
        }
        if desired(&versions)? != operation.after {
            return Err(String::from(
                "apply journal does not match its store versions",
            ));
        }
        let contents = match &operation.after {
            Some(id) => Some(store.get_blob(id).map_err(|error| error.to_string())?),
            None => None,
        };
        self.filesystem.apply(operation, contents.as_deref())?;
        self.state.complete(
            &operation.path,
            &Checkpoint {
                blob_id: operation.after.clone(),
                heads: operation.heads.clone(),
            },
        )
    }

    /// Explicitly keep the current disk contents, or its absence, over store versions.
    pub fn adopt(&mut self, store: &mut LocalStore, path: &str) -> Result<FolderReport, String> {
        folder_fs::validate(path)?;
        let scan = self.filesystem.scan()?;
        let issues = namespace_issues(&scan, store);
        if protected(&issues, path) {
            return Err(String::from("path has a namespace or filesystem issue"));
        }
        let disk = self.filesystem.read(path)?;
        let versions = current(store, path);
        let revision = match disk {
            Some((_, contents)) => Some(store.resolve_with_contents(path, &contents)?),
            None => {
                let mut live = false;
                for revision in &versions {
                    if !revision.is_deleted {
                        live = true;
                    }
                }
                if live {
                    Some(store.resolve_as_deleted(path)?)
                } else if versions.is_empty() {
                    return Err(String::from("neither disk nor store has this file"));
                } else {
                    None
                }
            }
        };
        let heads = ids(&current(store, path));
        let imported = usize::from(revision.is_some());
        let blob_id = match revision {
            Some(revision) if !revision.is_deleted => Some(revision.blob_id),
            _ => None,
        };
        self.state.complete(path, &Checkpoint { blob_id, heads })?;
        Ok(FolderReport {
            imported,
            adopted: usize::from(imported == 0),
            ..FolderReport::default()
        })
    }

    /// Explicitly keep the store version, preserving the prior disk file in recovery.
    pub fn accept(&mut self, store: &LocalStore, path: &str) -> Result<FolderReport, String> {
        folder_fs::validate(path)?;
        let scan = self.filesystem.scan()?;
        if protected(&namespace_issues(&scan, store), path) {
            return Err(String::from("path has a namespace or filesystem issue"));
        }
        let versions = current(store, path);
        if versions.is_empty() {
            return Err(String::from("store has no file history for this path"));
        }
        let after = desired(&versions)?;
        let before = self.filesystem.read(path)?.map(|(hash, _)| hash);
        if before == after {
            self.state.complete(
                path,
                &Checkpoint {
                    blob_id: after,
                    heads: ids(&versions),
                },
            )?;
            return Ok(FolderReport {
                adopted: 1,
                ..FolderReport::default()
            });
        }
        let mut report = FolderReport::default();
        self.apply_change(store, path, before, after, ids(&versions), &mut report)?;
        Ok(report)
    }
}

fn current(store: &LocalStore, path: &str) -> Vec<FileRevision> {
    let mut result = Vec::new();
    for revision in store.current_revisions(path) {
        result.push(revision.clone());
    }
    result.sort_by_key(|revision| revision.id);
    result
}

fn ids(versions: &[FileRevision]) -> Vec<RevisionId> {
    let mut result = Vec::new();
    for revision in versions {
        result.push(revision.id);
    }
    result
}

fn desired(versions: &[FileRevision]) -> Result<Option<String>, String> {
    let mut live = None;
    for revision in versions {
        if !revision.is_deleted {
            live = Some(revision.blob_id.clone());
        }
    }
    if live.is_some() && versions.len() > 1 {
        return Err(String::from(
            "file has conflicting store versions; working file kept unchanged",
        ));
    }
    Ok(live)
}

fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

fn protected(issues: &BTreeMap<String, String>, path: &str) -> bool {
    for prefix in issues.keys() {
        if path == prefix || path.starts_with(&format!("{}/", prefix)) {
            return true;
        }
    }
    false
}

fn namespace_issues(scan: &Scan, store: &LocalStore) -> BTreeMap<String, String> {
    let mut issues = scan.blocked.clone();
    let mut active: BTreeSet<String> = store.list().into_iter().collect();
    active.extend(scan.files.keys().cloned());
    let mut names = active.clone();
    names.extend(scan.directories.iter().cloned());
    let mut spelling = BTreeMap::new();
    let mut collisions = BTreeSet::new();
    for path in &names {
        let mut prefix = String::new();
        for component in path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            let key = folded(&prefix);
            if let Some(previous) = spelling.insert(key.clone(), prefix.clone()) {
                if previous != prefix {
                    collisions.insert(key);
                }
            }
        }
    }
    for path in &names {
        let components: Vec<&str> = path.split('/').collect();
        let mut prefix = String::new();
        for (index, component) in components.iter().enumerate() {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            if collisions.contains(&folded(&prefix)) {
                issues.insert(path.clone(), String::from("case or Unicode name collision"));
            }
            if index + 1 < components.len() && active.contains(&prefix) {
                issues.insert(
                    prefix.clone(),
                    String::from("file and directory names collide"),
                );
                issues.insert(
                    path.clone(),
                    String::from("file and directory names collide"),
                );
            }
        }
        if scan.directories.contains(path) && active.contains(path) {
            issues.insert(
                path.clone(),
                String::from("file and directory names collide"),
            );
        }
    }
    issues
}

#[derive(Debug)]
pub enum FolderChoiceError {
    Stale,
    Invalid(String),
    Blocked(String),
    Failed(String),
}

#[derive(Clone)]
pub struct FolderWorker {
    link: Arc<Mutex<FolderLink>>,
    store: Arc<Mutex<LocalStore>>,
}

impl FolderWorker {
    pub async fn open(
        state: PathBuf,
        working: PathBuf,
        store: Arc<Mutex<LocalStore>>,
    ) -> Result<Self, String> {
        let link = tokio::task::spawn_blocking(move || FolderLink::open(&state, &working))
            .await
            .map_err(|error| error.to_string())??;
        Ok(Self {
            link: Arc::new(Mutex::new(link)),
            store,
        })
    }

    /// Blocking HTTP worker entry point: check versions and choose under both locks.
    pub fn choose(
        &self,
        path: &str,
        mut expected: Vec<RevisionId>,
        keep_disk: bool,
    ) -> Result<FolderReport, FolderChoiceError> {
        folder_fs::validate(path).map_err(FolderChoiceError::Invalid)?;
        let mut link = self
            .link
            .lock()
            .map_err(|_| FolderChoiceError::Failed(String::from("folder link lock failed")))?;
        let mut store = self
            .store
            .lock()
            .map_err(|_| FolderChoiceError::Failed(String::from("local store lock failed")))?;
        let length = expected.len();
        expected.sort();
        expected.dedup();
        if expected.len() != length {
            return Err(FolderChoiceError::Invalid(String::from(
                "duplicate expected versions",
            )));
        }
        if expected != ids(&current(&store, path)) {
            return Err(FolderChoiceError::Stale);
        }
        let report = if keep_disk {
            link.adopt(&mut store, path)
        } else {
            link.accept(&store, path)
        };
        report.map_err(FolderChoiceError::Blocked)
    }

    pub async fn reconcile(&self) -> Result<FolderReport, String> {
        let link = Arc::clone(&self.link);
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || {
            // Always lock the link before the store. HTTP requests only lock the store.
            let mut link = link
                .lock()
                .map_err(|_| String::from("folder link lock failed"))?;
            let mut store = store
                .lock()
                .map_err(|_| String::from("local store lock failed"))?;
            link.reconcile(&mut store)
        })
        .await
        .map_err(|error| error.to_string())?
    }
}

#[cfg(test)]
mod tests;
