//! Filesystem walking and incremental index maintenance.

use std::{path::Path, time::UNIX_EPOCH};

use ignore::{DirEntry, WalkBuilder};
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

/// Background file indexer.
#[derive(Debug, Clone)]
pub struct FileIndexer {
    /// Indexing configuration.
    config: IndexConfig,
    /// SQLite index handle.
    database: IndexDatabase,
    /// Event channel used to report progress.
    events: flume::Sender<AppEvent>,
}

impl FileIndexer {
    /// Creates a file indexer.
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

    /// Runs a full index scan.
    ///
    /// The database is cleared first. Each root is walked independently so a
    /// permission error in one root does not prevent later roots from being
    /// indexed.
    pub async fn run(&self, rebuild: bool) -> anyhow::Result<()> {
        self.send_status(IndexStatus::Scanning {
            processed: 0,
            current: "starting".to_string(),
        });

        let existing = self.database.count().await?;
        if !rebuild && existing > 0 {
            debug!(entries = existing, "reusing persistent file index");
            self.send_status(IndexStatus::Ready { entries: existing });
            return Ok(());
        }

        if rebuild {
            self.database.clear().await?;
        }
        let mut processed = 0_u64;
        let mut batch = Vec::with_capacity(1_000);

        for (root_id, root) in self.config.roots.iter().enumerate() {
            if !root.exists() {
                warn!(root = %root.display(), "index root does not exist");
                continue;
            }

            let excludes = self.config.exclude.clone();
            let root_for_filter = root.clone();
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
                        warn!(%error, root = %root.display(), "index walk error");
                        continue;
                    }
                };

                if entry.path() == root {
                    continue;
                }

                let Some(record) = record_from_entry(&entry, root_id as i64) else {
                    continue;
                };
                processed += 1;
                batch.push(record);

                if batch.len() >= 1_000 {
                    self.database
                        .upsert_files(std::mem::take(&mut batch))
                        .await?;
                    self.send_status(IndexStatus::Scanning {
                        processed,
                        current: entry.path().to_string_lossy().into_owned(),
                    });
                }
            }
        }

        if !batch.is_empty() {
            self.database.upsert_files(batch).await?;
        }

        let entries = self.database.count().await.unwrap_or(processed);
        debug!(entries, "file index complete");
        self.send_status(IndexStatus::Ready { entries });
        Ok(())
    }

    /// Sends an index status event, ignoring a closed UI channel.
    fn send_status(&self, status: IndexStatus) {
        let _ = self.events.send(AppEvent::IndexStatus(status));
    }
}

/// Converts a walker entry into a database record.
fn record_from_entry(entry: &DirEntry, root_id: i64) -> Option<FileRecord> {
    let file_type = entry.file_type()?;
    if file_type.is_symlink() || (!file_type.is_file() && !file_type.is_dir()) {
        return None;
    }

    let metadata = entry.metadata().ok()?;
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok());
    let size = metadata
        .is_file()
        .then(|| i64::try_from(metadata.len()).ok())
        .flatten();
    let kind = if metadata.is_dir() {
        ItemKind::Directory
    } else {
        ItemKind::File
    };

    Some(FileRecord::new(
        entry.path().to_path_buf(),
        kind,
        mtime_ns,
        size,
        root_id,
    ))
}

/// Returns whether a path is below one of the configured roots.
pub fn path_is_indexed(path: &Path, roots: &[std::path::PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Verifies that indexing skips excluded directories.
    #[tokio::test]
    async fn indexes_files_and_skips_excluded_directories() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().to_path_buf();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("target/generated.rs"), "generated").unwrap();

        let database = IndexDatabase::open_in_memory().await.unwrap();
        let (events, _receiver) = flume::unbounded();
        let indexer = FileIndexer::new(
            IndexConfig {
                roots: vec![root],
                exclude: vec!["target".to_string()],
                respect_gitignore: false,
                follow_symlinks: false,
                max_depth: 16,
            },
            database.clone(),
            events,
        );

        indexer.run(true).await.unwrap();
        assert_eq!(database.search("main.rs", 10).await.unwrap().len(), 1);
        assert!(
            database
                .search("generated.rs", 10)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
