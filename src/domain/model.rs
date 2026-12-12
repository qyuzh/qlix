//! Shared launcher models.

use std::path::PathBuf;

/// The kind of item represented by a search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A desktop application.
    Application,
    /// A regular file.
    File,
    /// A directory.
    Directory,
}

impl ItemKind {
    /// Returns a short human-readable label for the item kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::File => "File",
            Self::Directory => "Folder",
        }
    }
}

/// A single result shown in the launcher.
#[derive(Debug, Clone)]
pub struct SearchItem {
    /// Stable identifier used for deduplication and selection.
    pub id: String,
    /// Primary text displayed in the result row.
    pub title: String,
    /// Secondary text displayed below the title.
    pub subtitle: String,
    /// Result category.
    pub kind: ItemKind,
    /// Optional icon path resolved from the Freedesktop icon theme.
    pub icon: Option<PathBuf>,
    /// Path used when the item is activated.
    pub target: PathBuf,
    /// Ranking score. Larger values sort first.
    pub score: i64,
}

impl SearchItem {
    /// Creates a new search result.
    ///
    /// The `score` is intentionally part of the constructor because ranking is
    /// produced by the search layer and must survive merging.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        kind: ItemKind,
        icon: Option<PathBuf>,
        target: impl Into<PathBuf>,
        score: i64,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            kind,
            icon,
            target: target.into(),
            score,
        }
    }
}

/// Background indexing state exposed to the UI.
#[derive(Debug, Clone, Default)]
pub enum IndexStatus {
    /// No indexing work has started.
    #[default]
    Idle,
    /// A scan is in progress.
    Scanning {
        /// Number of filesystem entries processed so far.
        processed: u64,
        /// Human-readable path currently being processed.
        current: String,
    },
    /// The index is ready.
    Ready {
        /// Number of indexed entries.
        entries: u64,
    },
    /// Indexing failed.
    Error(String),
}

impl IndexStatus {
    /// Returns a concise status string suitable for the launcher footer.
    pub fn summary(&self) -> String {
        match self {
            Self::Idle => "Index idle".to_string(),
            Self::Scanning { processed, .. } => format!("Indexing {processed} entries"),
            Self::Ready { entries } => format!("{entries} indexed"),
            Self::Error(error) => format!("Index error: {error}"),
        }
    }
}
