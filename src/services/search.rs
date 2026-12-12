//! Combined application and file search.

use std::{collections::HashSet, sync::Arc};

use crate::{
    domain::{
        model::{ItemKind, SearchItem},
        query::{display_path, new_matcher, score_text},
    },
    services::app_registry::AppRegistry,
    storage::db::IndexDatabase,
};

/// Search service shared by the UI and background tasks.
#[derive(Debug, Clone)]
pub struct SearchService {
    /// Installed application registry.
    registry: Arc<AppRegistry>,
    /// File index database.
    database: IndexDatabase,
    /// Maximum number of merged results.
    max_results: usize,
}

impl SearchService {
    /// Creates a search service.
    pub fn new(registry: Arc<AppRegistry>, database: IndexDatabase, max_results: usize) -> Self {
        Self {
            registry,
            database,
            max_results,
        }
    }

    /// Searches applications and files and merges the ranked results.
    pub async fn search(&self, query: &str) -> anyhow::Result<Vec<SearchItem>> {
        let mut results = self.registry.search(query, self.max_results);

        if !query.trim().is_empty() {
            let file_records = self
                .database
                .search(query, self.max_results.saturating_mul(3))
                .await?;
            let mut matcher = new_matcher();
            for record in file_records {
                let depth_penalty = record.path.components().count() as i64;
                let score = score_text(query, &record.name, &mut matcher)
                    .or_else(|| score_text(query, &record.path_fold, &mut matcher))
                    .map(|score| score - depth_penalty)
                    .unwrap_or_default();
                let id = record.path.to_string_lossy().into_owned();
                let subtitle = display_path(&record.path);
                results.push(SearchItem::new(
                    id,
                    record.name,
                    subtitle,
                    record.kind,
                    None,
                    record.path,
                    score,
                ));
            }
        }

        results.sort_by(|left, right| {
            let left_bonus = if left.kind == ItemKind::Application {
                100
            } else {
                0
            };
            let right_bonus = if right.kind == ItemKind::Application {
                100
            } else {
                0
            };
            (right.score + right_bonus)
                .cmp(&(left.score + left_bonus))
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });

        let mut seen = HashSet::new();
        results.retain(|item| seen.insert(item.target.clone()));
        results.truncate(self.max_results);
        Ok(results)
    }
}
