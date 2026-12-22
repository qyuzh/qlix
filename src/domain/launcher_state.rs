//! Pure search and selection state for the launcher view.

use crate::domain::model::SearchItem;

/// State owned by the launcher view that is independent of GPUI rendering.
#[derive(Debug, Clone)]
pub struct LauncherState {
    /// Current result set.
    pub results: Vec<SearchItem>,
    /// Selected result index.
    pub selected: usize,
    /// Whether the result dropdown is expanded.
    pub expanded: bool,
    /// Whether a search is currently in flight.
    pub searching: bool,
    /// Current query generation used to discard stale results.
    pub generation: u64,
}

impl LauncherState {
    /// Creates empty launcher state with a generation seed.
    pub fn new(generation_seed: u64) -> Self {
        Self {
            results: Vec::new(),
            selected: 0,
            expanded: false,
            searching: false,
            generation: generation_seed,
        }
    }

    /// Starts a new query generation and returns its identifier.
    pub fn begin_query(&mut self, query: &str) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.expanded = !query.trim().is_empty();
        self.searching = self.expanded;
        self.generation
    }

    /// Applies a completed search if it belongs to the current generation.
    pub fn apply_search(&mut self, generation: u64, results: Vec<SearchItem>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.searching = false;
        self.results = results;
        self.selected = 0;
        true
    }

    /// Moves selection to the next result.
    pub fn select_next(&mut self) -> bool {
        if self.results.is_empty() {
            return false;
        }
        self.selected = (self.selected + 1).min(self.results.len() - 1);
        true
    }

    /// Moves selection to the previous result.
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Selects the first result.
    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    /// Selects the last result.
    pub fn select_last(&mut self) {
        self.selected = self.results.len().saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{SearchItem, SystemAction};

    /// Verifies that a stale search result cannot replace a newer query state.
    #[test]
    fn rejects_stale_search_results() {
        let mut state = LauncherState::new(0);
        let stale_generation = state.begin_query("set");
        let current_generation = state.begin_query("settings");
        let stale_results = vec![SearchItem::for_system_action(SystemAction::PowerOff, 1)];

        assert!(!state.apply_search(stale_generation, stale_results));
        assert!(state.results.is_empty());
        assert!(state.searching);

        let current_results = vec![SearchItem::for_system_action(SystemAction::Restart, 2)];
        assert!(state.apply_search(current_generation, current_results));
        assert!(!state.searching);
        assert_eq!(state.results.len(), 1);
        assert_eq!(state.selected, 0);
    }
}
