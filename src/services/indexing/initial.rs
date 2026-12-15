//! Initial full-scan file indexer.

use tracing::{debug, warn};

use crate::{
    domain::config::IndexConfig,
    services::indexing::{
        IndexRunReport,
        walker::{build_walker, record_from_entry},
    },
    storage::db::IndexDatabase,
};

/// Background full-scan file indexer.
#[derive(Debug, Clone)]
pub struct FileIndexer {
    /// Indexing configuration.
    config: IndexConfig,
    /// SQLite index handle.
    database: IndexDatabase,
}

impl FileIndexer {
    /// Creates a file indexer.
    pub fn new(config: IndexConfig, database: IndexDatabase) -> Self {
        Self { config, database }
    }

    /// Runs a full index scan and returns a summary of the resulting index.
    ///
    /// An existing non-empty index is reused unless `rebuild` is true. Each
    /// root is walked independently so a permission error in one root does not
    /// prevent later roots from being indexed.
    pub async fn run(&self, rebuild: bool) -> anyhow::Result<IndexRunReport> {
        let existing = self.database.count().await?;
        if !rebuild && existing > 0 {
            debug!(entries = existing, "reusing persistent file index");
            return Ok(IndexRunReport {
                entries: existing,
                processed: 0,
            });
        }

        if rebuild {
            self.database.clear().await?;
        }
        let mut processed_count = 0_u64;
        let mut batch = Vec::with_capacity(1_000);

        for (root_id, root) in self.config.roots.iter().enumerate() {
            if !root.exists() {
                warn!(root = %root.display(), "index root does not exist");
                continue;
            }

            let builder = build_walker(&self.config, root);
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
                processed_count += 1;
                batch.push(record);

                if batch.len() >= 1_000 {
                    self.database
                        .upsert_files(std::mem::take(&mut batch))
                        .await?;
                }
            }
        }

        if !batch.is_empty() {
            self.database.upsert_files(batch).await?;
        }

        let entries = self.database.count().await.unwrap_or(processed_count);
        debug!(entries, "file index complete");
        Ok(IndexRunReport {
            entries,
            processed: processed_count,
        })
    }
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
        let indexer = FileIndexer::new(
            IndexConfig {
                roots: vec![root],
                exclude: vec!["target".to_string()],
                respect_gitignore: false,
                follow_symlinks: false,
                max_depth: 16,
            },
            database.clone(),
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
