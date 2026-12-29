//! Combined application, system-action, and file search.

use std::{collections::HashSet, sync::Arc};

use nucleo_matcher::Matcher;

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

    /// Searches applications, system actions, and files and merges the ranked results.
    ///
    /// The application registry is refreshed when desktop files changed. Call
    /// this method from a background worker so filesystem metadata checks do not
    /// block the UI thread.
    pub async fn search(&self, query: &str) -> anyhow::Result<Vec<SearchItem>> {
        self.registry.refresh_if_changed();
        let mut matcher = new_matcher();
        let mut results = self.search_applications(query, &mut matcher);

        if !query.trim().is_empty() {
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
                results.push(SearchItem::file(
                    id,
                    record.name,
                    subtitle,
                    record.path,
                    record.kind,
                    score,
                ));
            }
        }

        results.sort_by(|left, right| {
            let left_bonus = search_priority(left.kind());
            let right_bonus = search_priority(right.kind());
            (right.score + right_bonus)
                .cmp(&(left.score + left_bonus))
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });

        let mut seen = HashSet::new();
        results.retain(|item| seen.insert(item.target.clone()));
        results.truncate(self.max_results);
        Ok(results)
    }

    /// Searches the in-memory application registry with the legacy app ranking.
    fn search_applications(&self, query: &str, matcher: &mut Matcher) -> Vec<SearchItem> {
        let applications = self.registry.snapshot();
        if query.trim().is_empty() {
            return applications
                .iter()
                .take(self.max_results)
                .map(|app| {
                    SearchItem::application(
                        &app.id,
                        &app.name,
                        &app.comment,
                        app.icon.clone(),
                        &app.desktop_path,
                        0,
                    )
                })
                .collect();
        }

        let mut results: Vec<_> = applications
            .iter()
            .filter_map(|app| {
                let score = score_text(query, &app.name, matcher)
                    .or_else(|| score_text(query, &app.searchable_text(), matcher))?;
                Some(SearchItem::application(
                    &app.id,
                    &app.name,
                    &app.comment,
                    app.icon.clone(),
                    &app.desktop_path,
                    score,
                ))
            })
            .collect();

        results.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });
        results.truncate(self.max_results);
        results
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
    use crate::domain::model::SearchTarget;
    use crate::services::app_registry::AppRegistry;
    use crate::storage::db::IndexDatabase;

    /// Verifies that an already-running search service discovers a desktop
    /// entry installed after its initial application scan.
    #[tokio::test]
    async fn refreshes_newly_installed_applications_before_searching() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("first.desktop"),
            "[Desktop Entry]\nType=Application\nName=First App\nExec=first-app\n",
        )
        .unwrap();
        let registry = Arc::new(AppRegistry::discover_from_dirs(vec![
            directory.path().to_path_buf(),
        ]));
        let database = IndexDatabase::open_in_memory().await.unwrap();
        let service = SearchService::new(registry, database, 20);

        std::fs::write(
            directory.path().join("newly-installed.desktop"),
            "[Desktop Entry]\nType=Application\nName=Newly Installed App\nExec=new-app\n",
        )
        .unwrap();

        let results = service.search("Newly Installed").await.unwrap();
        assert!(
            results
                .iter()
                .any(|item| item.title == "Newly Installed App"),
            "newly installed desktop entry was not found"
        );
    }

    /// Verifies that aliases find the intended system actions while an empty
    /// query continues to show only the default application list.
    #[tokio::test]
    async fn searches_system_actions_from_english_and_chinese_aliases() {
        let database = IndexDatabase::open_in_memory().await.unwrap();
        let service = SearchService::new(Arc::new(AppRegistry::default()), database, 20);

        let power_off = service.search("shutdown").await.unwrap();
        assert_eq!(
            power_off[0].target,
            SearchTarget::System(SystemAction::PowerOff)
        );

        let restart = service.search("重启").await.unwrap();
        assert_eq!(
            restart[0].target,
            SearchTarget::System(SystemAction::Restart)
        );

        let empty = service.search("").await.unwrap();
        assert!(
            empty
                .iter()
                .all(|item| item.kind() != ItemKind::SystemAction)
        );
    }
}
