//! Freedesktop icon theme lookup helpers.

use std::path::PathBuf;

/// Resolves an icon name to a 48 px themed icon path when available.
pub fn lookup_icon(name: &str) -> Option<PathBuf> {
    freedesktop_icons::lookup(name)
        .with_size(48)
        .with_cache()
        .find()
}
