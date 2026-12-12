//! Incremental filesystem index updates.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use ignore::WalkBuilder;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tracing::{debug, warn};

use crate::{
    domain::{config::IndexConfig, model::ItemKind, query::path_has_excluded_component},
    storage::db::{FileRecord, IndexDatabase},
};

/// Upper bound on inotify directory watches created by one daemon.
///
/// A recursive watch over the home directory can consume tens of thousands of
/// kernel watches and substantial userspace bookkeeping. The cap keeps the
/// resident daemon bounded while preserving incremental updates for the first
/// directory tree discovered in walk order.
const MAX_WATCHED_DIRECTORIES: usize = 16_384;

/// Watches indexed roots and applies incremental database updates.
#[derive(Debug, Clone)]
pub struct FileWatcher {
    /// Indexing configuration.
    config: IndexConfig,
    /// SQLite index handle.
    database: IndexDatabase,
}

impl FileWatcher {
    /// Creates a filesystem watcher.
    pub fn new(config: IndexConfig, database: IndexDatabase) -> Self {
        Self { config, database }
    }

    /// Runs the watcher until the event channel closes.
    pub async fn run(self) -> anyhow::Result<()> {
        let (sender, receiver) = flume::unbounded();
        let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })?;

        let mut watched_directories = HashSet::new();
        for root in &self.config.roots {
            if root.exists()
                && let Err(error) = self.watch_tree(&mut watcher, root, &mut watched_directories)
            {
                warn!(%error, root = %root.display(), "failed to watch index tree");
            }
        }

        let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(250), receiver.recv_async()).await {
                Ok(Ok(Ok(event))) => {
                    for path in event.paths {
                        if path.is_dir() {
                            if let Err(error) =
                                self.watch_tree(&mut watcher, &path, &mut watched_directories)
                            {
                                warn!(%error, path = %path.display(), "failed to add watcher");
                            }
                        } else if !path.exists()
                            && watched_directories.remove(&path)
                            && let Err(error) = watcher.unwatch(&path)
                        {
                            debug!(%error, path = %path.display(), "failed to remove watcher");
                        }
                        pending.insert(path, Instant::now());
                    }
                }
                Ok(Ok(Err(error))) => warn!(%error, "filesystem watcher error"),
                Ok(Err(_)) => break Ok(()),
                Err(_) => self.flush(&mut pending).await,
            }
        }
    }

    /// Registers non-recursive watches for a filtered directory tree.
    ///
    /// Using one watch per included directory avoids `notify`'s recursive
    /// walker descending into `target`, `node_modules`, caches, and other
    /// excluded trees before they can be filtered.
    fn watch_tree(
        &self,
        watcher: &mut RecommendedWatcher,
        root: &Path,
        watched_directories: &mut HashSet<PathBuf>,
    ) -> anyhow::Result<()> {
        if watched_directories.contains(root) {
            return Ok(());
        }
        if watched_directories.len() >= MAX_WATCHED_DIRECTORIES {
            debug!(
                limit = MAX_WATCHED_DIRECTORIES,
                "directory watch limit reached"
            );
            return Ok(());
        }

        let excludes = self.config.exclude.clone();
        let root_for_filter = root.to_path_buf();
        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(false)
            .follow_links(self.config.follow_symlinks)
            .same_file_system(true)
            .max_depth(Some(self.config.max_depth))
            .git_ignore(self.config.respect_gitignore)
            .git_global(self.config.respect_gitignore)
            .git_exclude(self.config.respect_gitignore)
            .filter_entry(move |entry| {
                entry.path() == root_for_filter
                    || !path_has_excluded_component(entry.path(), &excludes)
            });

        for entry in builder.build() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    warn!(%error, root = %root.display(), "watcher walk error");
                    continue;
                }
            };
            if !entry
                .file_type()
                .is_some_and(|file_type| file_type.is_dir())
            {
                continue;
            }
            if watched_directories.len() >= MAX_WATCHED_DIRECTORIES {
                debug!(
                    limit = MAX_WATCHED_DIRECTORIES,
                    "directory watch limit reached"
                );
                break;
            }

            let path = entry.path().to_path_buf();
            if !watched_directories.insert(path.clone()) {
                continue;
            }
            if let Err(error) = watcher.watch(&path, RecursiveMode::NonRecursive) {
                watched_directories.remove(&path);
                warn!(%error, path = %path.display(), "failed to watch directory");
            }
        }
        Ok(())
    }

    /// Flushes debounced paths to SQLite.
    async fn flush(&self, pending: &mut HashMap<PathBuf, Instant>) {
        let now = Instant::now();
        let paths: Vec<_> = pending
            .iter()
            .filter(|(_, changed_at)| {
                now.duration_since(**changed_at) >= Duration::from_millis(150)
            })
            .map(|(path, _)| path.clone())
            .collect();

        let mut records = Vec::new();
        let mut removed = Vec::new();

        for path in paths {
            pending.remove(&path);
            if path_has_excluded_component(&path, &self.config.exclude) {
                continue;
            }

            let Some(root_id) = self.root_id(&path) else {
                continue;
            };

            if path.exists() {
                if let Some(record) = record_from_path(&path, root_id) {
                    records.push(record);
                }
            } else {
                removed.push(path);
            }
        }

        if !records.is_empty() {
            if let Err(error) = self.database.upsert_files(records).await {
                warn!(%error, "failed to update indexed files");
            } else {
                debug!("updated indexed files");
            }
        }

        for path in removed {
            if let Err(error) = self.database.remove_path(path.clone()).await {
                warn!(%error, path = %path.display(), "failed to remove indexed path");
            }
        }
    }

    /// Returns the configured root ID containing `path`.
    fn root_id(&self, path: &Path) -> Option<i64> {
        self.config
            .roots
            .iter()
            .position(|root| path.starts_with(root))
            .map(|index| index as i64)
    }
}

/// Converts a filesystem path into a database record.
fn record_from_path(path: &Path, root_id: i64) -> Option<FileRecord> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }

    let kind = if metadata.is_dir() {
        ItemKind::Directory
    } else if metadata.is_file() {
        ItemKind::File
    } else {
        return None;
    };
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok());
    let size = metadata
        .is_file()
        .then(|| i64::try_from(metadata.len()).ok())
        .flatten();

    Some(FileRecord::new(
        path.to_path_buf(),
        kind,
        mtime_ns,
        size,
        root_id,
    ))
}
