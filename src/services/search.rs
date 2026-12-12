//! Combined application and file search.

use std::{collections::HashSet, sync::Arc};

use crate::{
    domain::{
        model::{ItemKind, SearchItem, SystemAction},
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
            let mut matcher = new_matcher();
            for action in SystemAction::ALL {
                let score = score_text(query, action.title(), &mut matcher)
                    .or_else(|| score_text(query, action.keywords(), &mut matcher));
                if let Some(score) = score {
                    results.push(SearchItem::for_system_action(action, score));
                }
            }

            let file_records = self
                .database
                .search(query, self.max_results.saturating_mul(3))
                .await?;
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
            let left_bonus = search_priority(left.kind);
            let right_bonus = search_priority(right.kind);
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

/// Returns the ranking bonus for an item category.
fn search_priority(kind: ItemKind) -> i64 {
    match kind {
        ItemKind::Application | ItemKind::SystemAction => 100,
        ItemKind::File | ItemKind::Directory => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::services::app_registry::AppRegistry;
    use crate::storage::db::IndexDatabase;

    /// Verifies that aliases find the intended system actions while an empty
    /// query continues to show only the default application list.
    #[tokio::test]
    async fn searches_system_actions_from_english_and_chinese_aliases() {
        let database = IndexDatabase::open_in_memory().await.unwrap();
        let service = SearchService::new(Arc::new(AppRegistry::default()), database, 20);

        let power_off = service.search("shutdown").await.unwrap();
        assert_eq!(power_off[0].system_action, Some(SystemAction::PowerOff));

        let restart = service.search("重启").await.unwrap();
        assert_eq!(restart[0].system_action, Some(SystemAction::Restart));

        let empty = service.search("").await.unwrap();
        assert!(empty.iter().all(|item| item.kind != ItemKind::SystemAction));
    }
}
