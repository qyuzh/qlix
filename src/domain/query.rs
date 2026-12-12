//! Query normalization, exclusion matching, and text ranking.

use std::path::{Path, PathBuf};

use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{CaseMatching, Normalization, Pattern},
};
use unicode_normalization::UnicodeNormalization;

/// Normalizes text for case-insensitive Unicode-aware matching.
pub fn normalize(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

/// Returns whether a path contains an excluded component or path fragment.
///
/// Single-component exclusions match path components exactly. Multi-component
/// exclusions such as `.local/share/Trash` match a normalized path segment.
pub fn path_has_excluded_component(path: &Path, excludes: &[String]) -> bool {
    let normalized_path = normalize(&path.to_string_lossy()).replace('\\', "/");
    let components: Vec<String> = path
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .map(normalize)
        .collect();

    excludes.iter().any(|exclude| {
        let exclude = normalize(exclude);
        if exclude.contains('/') {
            let needle = format!("/{exclude}/");
            normalized_path == exclude
                || normalized_path.starts_with(&format!("{exclude}/"))
                || normalized_path.contains(&needle)
                || normalized_path.ends_with(&format!("/{exclude}"))
        } else {
            components.iter().any(|component| component == &exclude)
        }
    })
}

/// Scores `candidate` against `query` using exact, prefix, substring, and
/// fuzzy bonuses.
///
/// The caller owns the reusable [`Matcher`] because constructing one allocates
/// scratch memory. Returning `None` means the candidate did not match.
pub fn score_text(query: &str, candidate: &str, matcher: &mut Matcher) -> Option<i64> {
    let query = normalize(query.trim());
    if query.is_empty() {
        return Some(0);
    }

    let candidate_normalized = normalize(candidate);
    let base = if candidate_normalized == query {
        1_000
    } else if candidate_normalized.starts_with(&query) {
        800
    } else if candidate_normalized.contains(&query) {
        600
    } else {
        0
    };

    let mut buffer = Vec::new();
    let fuzzy = Pattern::parse(&query, CaseMatching::Ignore, Normalization::Smart)
        .score(Utf32Str::new(&candidate_normalized, &mut buffer), matcher)
        .map(i64::from)?;

    Some(base + fuzzy)
}

/// Creates a matcher configured for path-aware matching.
pub fn new_matcher() -> Matcher {
    Matcher::new(Config::DEFAULT.match_paths())
}

/// Returns a path for display without the user's home prefix when possible.
pub fn display_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home
        && let Ok(relative) = path.strip_prefix(&home)
    {
        return format!("~/{}", relative.to_string_lossy());
    }
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies NFKC normalization and case folding.
    #[test]
    fn normalization_is_case_insensitive() {
        assert_eq!(normalize("  Ｆｉｒｅｆｏｘ  "), "  firefox  ");
    }

    /// Verifies exact path-component exclusion matching.
    #[test]
    fn exclusion_matches_exact_components() {
        let excludes = vec!["target".to_string(), "node_modules".to_string()];
        assert!(path_has_excluded_component(
            Path::new("/home/me/project/target/debug/app"),
            &excludes
        ));
        assert!(!path_has_excluded_component(
            Path::new("/home/me/project/target-notes/app"),
            &excludes
        ));
    }

    /// Verifies multi-component exclusion matching.
    #[test]
    fn exclusion_matches_multi_component_fragments() {
        let excludes = vec![".local/share/Trash".to_string()];
        assert!(path_has_excluded_component(
            Path::new("/home/me/.local/share/Trash/files/old.txt"),
            &excludes
        ));
    }

    /// Verifies that exact matches outrank fuzzy matches.
    #[test]
    fn exact_matches_rank_above_fuzzy_matches() {
        let mut matcher = new_matcher();
        let exact = score_text("firefox", "firefox", &mut matcher).unwrap();
        let fuzzy = score_text("ffox", "firefox", &mut matcher).unwrap();
        assert!(exact > fuzzy);
    }
}
