//! File-system scanning and incremental index maintenance.

pub mod initial;
pub mod walker;
pub mod watcher;

/// Summary of one file-index scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexRunReport {
    /// Number of entries currently stored in the index.
    pub entries: u64,
    /// Number of entries visited during this scan.
    pub processed: u64,
}
