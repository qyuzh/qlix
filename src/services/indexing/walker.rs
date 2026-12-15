//! Shared filesystem walking and record conversion rules.

use std::{path::Path, time::UNIX_EPOCH};

use ignore::{DirEntry, WalkBuilder};

use crate::{
    domain::{config::IndexConfig, model::FileKind, query::path_has_excluded_component},
    storage::db::FileRecord,
};

/// Builds a walker configured with the index's exclusion and depth rules.
pub(super) fn build_walker(config: &IndexConfig, root: &Path) -> WalkBuilder {
    let excludes = config.exclude.clone();
    let root_for_filter = root.to_path_buf();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .follow_links(config.follow_symlinks)
        .same_file_system(true)
        .max_depth(Some(config.max_depth))
        .git_ignore(config.respect_gitignore)
        .git_global(config.respect_gitignore)
        .git_exclude(config.respect_gitignore)
        .filter_entry(move |entry| {
            entry.path() == root_for_filter || !path_has_excluded_component(entry.path(), &excludes)
        });
    builder
}

/// Converts a walker entry into a database record.
pub(super) fn record_from_entry(entry: &DirEntry, root_id: i64) -> Option<FileRecord> {
    let file_type = entry.file_type()?;
    if file_type.is_symlink() || (!file_type.is_file() && !file_type.is_dir()) {
        return None;
    }
    let metadata = entry.metadata().ok()?;
    record_from_metadata(entry.path(), &metadata, root_id)
}

/// Converts a filesystem path into a database record using symlink-safe metadata.
pub(super) fn record_from_path(path: &Path, root_id: i64) -> Option<FileRecord> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }
    record_from_metadata(path, &metadata, root_id)
}

/// Converts metadata into a normalized database record.
fn record_from_metadata(
    path: &Path,
    metadata: &std::fs::Metadata,
    root_id: i64,
) -> Option<FileRecord> {
    let kind = if metadata.is_dir() {
        FileKind::Directory
    } else if metadata.is_file() {
        FileKind::File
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
