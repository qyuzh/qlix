//! Events exchanged between launcher UI backends and background services.

use crate::domain::model::{IndexStatus, SearchItem};

/// Window-controller events triggered by global shortcuts or D-Bus.
#[derive(Debug, Clone)]
pub enum ControlEvent {
    /// Show the launcher if hidden, or close it if visible.
    Toggle,
    /// Show and focus the launcher.
    Show,
    /// Hide the launcher.
    Hide,
    /// Quit the current UI or daemon process.
    Quit,
}

/// Events delivered to the launcher view.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// A search completed for a specific query generation.
    SearchCompleted {
        /// Query generation that produced the results.
        generation: u64,
        /// Ranked results.
        results: Vec<SearchItem>,
    },
    /// A search failed for a specific query generation.
    SearchFailed {
        /// Query generation that failed.
        generation: u64,
        /// Human-readable failure message.
        message: String,
    },
    /// Indexing status changed.
    IndexStatus(IndexStatus),
    /// A launch or open operation failed.
    LaunchFailed(String),
}
