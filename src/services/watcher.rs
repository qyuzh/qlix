//! Incremental filesystem index updates.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tracing::{debug, warn};

use crate::{
    domain::{
        config::IndexConfig,
        event::AppEvent,
        model::{IndexStatus, ItemKind},
        query::path_has_excluded_component,
    },
    storage::db::{FileRecord, IndexDatabase},
};

/// Watches indexed roots and applies incremental database updates.
#[derive(Debug, Clone)]
pub struct FileWatcher {
    /// Indexing configuration.
    config: IndexConfig,
    /// SQLite index handle.
    database: IndexDatabase,
    /// Event channel used to report status.
    events: flume::Sender<AppEvent>,
}

impl FileWatcher {
    /// Creates a filesystem watcher.
    pub fn new(
        config: IndexConfig,
        database: IndexDatabase,
        events: flume::Sender<AppEvent>,
    ) -> Self {
        Self {
            config,
            database,
            events,
        }
    }

    /// Runs the watcher until the event channel closes.
    pub async fn run(self) -> anyhow::Result<()> {
        let (sender, receiver) = flume::unbounded();
        let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })?;

        for root in &self.config.roots {
            if root.exists()
                && let Err(error) = watcher.watch(root, RecursiveMode::Recursive)
            {
                warn!(%error, root = %root.display(), "failed to watch index root");
            }
        }

        let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(250), receiver.recv_async()).await {
                Ok(Ok(Ok(event))) => {
                    for path in event.paths {
                        pending.insert(path, Instant::now());
                    }
                }
                Ok(Ok(Err(error))) => warn!(%error, "filesystem watcher error"),
                Ok(Err(_)) => break Ok(()),
                Err(_) => self.flush(&mut pending).await,
            }
        }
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

        for path in paths {
            pending.remove(&path);
            if path_has_excluded_component(&path, &self.config.exclude) {
                continue;
            }

            let Some(root_id) = self.root_id(&path) else {
                continue;
            };

            let result = if path.exists() {
                match record_from_path(&path, root_id) {
                    Some(record) => self.database.upsert_files(vec![record]).await,
                    None => Ok(()),
                }
            } else {
                self.database.remove_path(path.clone()).await
            };

            if let Err(error) = result {
                warn!(%error, path = %path.display(), "failed to update file index");
            } else {
                debug!(path = %path.display(), "updated file index");
                let entries = self.database.count().await.unwrap_or(0);
                let _ = self
                    .events
                    .send(AppEvent::IndexStatus(IndexStatus::Ready { entries }));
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
