//! XDG desktop-entry discovery and application search.

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
};

use freedesktop_desktop_entry::DesktopEntry;
use tracing::{debug, warn};

use crate::domain::{
    config::AppConfig,
    model::{ItemKind, SearchItem},
    query::{new_matcher, score_text},
};

/// A launchable desktop application.
#[derive(Debug, Clone)]
pub struct AppEntry {
    /// Desktop ID, for example `firefox.desktop`.
    pub id: String,
    /// Localized display name.
    pub name: String,
    /// Optional localized comment.
    pub comment: String,
    /// Freedesktop icon name.
    pub icon_name: Option<String>,
    /// Resolved icon path.
    pub icon: Option<PathBuf>,
    /// Path to the `.desktop` file.
    pub desktop_path: PathBuf,
    /// Raw `Exec` value.
    pub exec: Option<String>,
    /// Whether the application requires a terminal.
    pub terminal: bool,
    /// Searchable keywords.
    pub keywords: Vec<String>,
}

impl AppEntry {
    /// Returns the text used for fallback fuzzy matching.
    fn searchable_text(&self) -> String {
        let mut text = format!("{} {} {}", self.name, self.comment, self.id);
        for keyword in &self.keywords {
            text.push(' ');
            text.push_str(keyword);
        }
        text
    }
}

/// In-memory registry of installed desktop applications.
#[derive(Debug, Clone, Default)]
pub struct AppRegistry {
    /// Applications sorted by display name.
    entries: Vec<AppEntry>,
}

impl AppRegistry {
    /// Discovers applications from XDG, Flatpak, and Snap desktop directories.
    pub fn discover(_config: &AppConfig) -> Self {
        let mut by_id: HashMap<String, AppEntry> = HashMap::new();
        let current_desktops = current_desktops();

        for directory in desktop_dirs() {
            let Ok(read_dir) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in read_dir.flatten() {
                let path = entry.path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("desktop") {
                    continue;
                }
                let Ok(contents) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Some(app) =
                    parse_desktop_entry_with_desktops(&path, &contents, &current_desktops)
                else {
                    continue;
                };
                by_id.entry(app.id.clone()).or_insert(app);
            }
        }

        let mut entries: Vec<_> = by_id.into_values().collect();
        entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
        debug!(count = entries.len(), "discovered desktop applications");
        Self { entries }
    }

    /// Returns all discovered applications.
    pub fn entries(&self) -> &[AppEntry] {
        &self.entries
    }

    /// Searches applications and converts matches into launcher results.
    pub fn search(&self, query: &str, max_results: usize) -> Vec<SearchItem> {
        if query.trim().is_empty() {
            return self
                .entries
                .iter()
                .take(max_results)
                .map(|app| self.to_search_item(app, 0))
                .collect();
        }

        let mut matcher = new_matcher();
        let mut results: Vec<_> = self
            .entries
            .iter()
            .filter_map(|app| {
                let score = score_text(query, &app.name, &mut matcher)
                    .or_else(|| score_text(query, &app.searchable_text(), &mut matcher))?;
                Some(self.to_search_item(app, score))
            })
            .collect();

        results.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });
        results.truncate(max_results);
        results
    }

    /// Converts an application into a launcher result.
    fn to_search_item(&self, app: &AppEntry, score: i64) -> SearchItem {
        SearchItem::new(
            &app.id,
            &app.name,
            &app.comment,
            ItemKind::Application,
            app.icon.clone(),
            &app.desktop_path,
            score,
        )
    }
}

/// Parses a desktop entry using the current desktop environment filters.
pub fn parse_desktop_entry(path: &Path, contents: &str) -> Option<AppEntry> {
    parse_desktop_entry_with_desktops(path, contents, &current_desktops())
}

/// Parses a desktop entry and applies visibility filters.
fn parse_desktop_entry_with_desktops(
    path: &Path,
    contents: &str,
    current_desktops: &[String],
) -> Option<AppEntry> {
    let locales = ["zh_CN", "zh", "en"];
    let entry = match DesktopEntry::from_str(path, contents, Some(&locales)) {
        Ok(entry) => entry,
        Err(error) => {
            warn!(%error, path = %path.display(), "invalid desktop entry");
            return None;
        }
    };

    if entry.type_() != Some("Application")
        || entry.no_display()
        || entry.hidden()
        || !visible_in_desktops(&entry, current_desktops)
        || !try_exec_available(&entry)
    {
        return None;
    }

    let name = entry.name(&locales)?.into_owned();
    let comment = entry
        .comment(&locales)
        .map(|value| value.into_owned())
        .unwrap_or_default();
    let keywords = entry
        .keywords(&locales)
        .unwrap_or_default()
        .into_iter()
        .map(|keyword| keyword.into_owned())
        .collect();
    let icon_name = entry.icon().map(str::to_string);
    let icon = icon_name.as_deref().and_then(|name| {
        freedesktop_icons::lookup(name)
            .with_size(48)
            .with_cache()
            .find()
    });

    Some(AppEntry {
        id: entry.id().to_string(),
        name,
        comment,
        icon_name,
        icon,
        desktop_path: path.to_path_buf(),
        exec: entry.exec().map(str::to_string),
        terminal: entry.terminal(),
        keywords,
    })
}

/// Returns whether a desktop entry is visible in the current desktop.
fn visible_in_desktops(entry: &DesktopEntry, current_desktops: &[String]) -> bool {
    if current_desktops.is_empty() {
        return true;
    }

    if let Some(only_show_in) = entry.only_show_in()
        && !only_show_in.is_empty()
        && !only_show_in
            .iter()
            .any(|desktop| desktop_matches(desktop, current_desktops))
    {
        return false;
    }

    if let Some(not_show_in) = entry.not_show_in()
        && not_show_in
            .iter()
            .any(|desktop| desktop_matches(desktop, current_desktops))
    {
        return false;
    }

    true
}

/// Returns whether a desktop name matches one of the current desktops.
fn desktop_matches(desktop: &str, current_desktops: &[String]) -> bool {
    let desktop = desktop.to_lowercase();
    current_desktops
        .iter()
        .any(|current| current == &desktop || current.contains(&desktop))
}

/// Returns the current desktop names.
fn current_desktops() -> Vec<String> {
    let mut desktops = Vec::new();
    for variable in ["XDG_CURRENT_DESKTOP", "DESKTOP_SESSION"] {
        if let Ok(value) = env::var(variable) {
            desktops.extend(
                value
                    .split(':')
                    .filter(|part| !part.is_empty())
                    .map(|part| part.to_lowercase()),
            );
        }
    }
    desktops.sort();
    desktops.dedup();
    desktops
}

/// Returns whether `TryExec` resolves to an executable.
fn try_exec_available(entry: &DesktopEntry) -> bool {
    entry.try_exec().is_none_or(command_exists)
}

/// Returns whether a command exists in `PATH`.
fn command_exists(command: &str) -> bool {
    let path = Path::new(command);
    if path.components().count() > 1 {
        return path.is_file();
    }

    env::var_os("PATH")
        .map(|paths| {
            env::split_paths(&paths).any(|directory| {
                let candidate = directory.join(command);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

/// Returns desktop application directories in precedence order.
fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_home) = env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(data_home).join("applications"));
    } else if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }

    if let Some(data_dirs) = env::var_os("XDG_DATA_DIRS") {
        dirs.extend(env::split_paths(&data_dirs).map(|directory| directory.join("applications")));
    } else {
        dirs.push(PathBuf::from("/usr/local/share/applications"));
        dirs.push(PathBuf::from("/usr/share/applications"));
    }

    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));

    let mut seen = std::collections::HashSet::new();
    dirs.retain(|directory| seen.insert(directory.clone()));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIREFOX: &str = r#"
[Desktop Entry]
Type=Application
Name=Firefox
Comment=Web Browser
Exec=firefox %u
Icon=firefox
Keywords=web;browser;
"#;

    /// Verifies parsing of a visible desktop application.
    #[test]
    fn parses_visible_application() {
        let app = parse_desktop_entry_with_desktops(
            Path::new("/tmp/applications/firefox.desktop"),
            FIREFOX,
            &["gnome".to_string()],
        )
        .unwrap();
        assert_eq!(app.name, "Firefox");
        assert_eq!(app.id, "firefox");
        assert_eq!(app.exec.as_deref(), Some("firefox %u"));
    }

    /// Verifies that hidden desktop entries are filtered out.
    #[test]
    fn skips_hidden_application() {
        let contents = format!("{FIREFOX}\nHidden=true\n");
        assert!(
            parse_desktop_entry_with_desktops(
                Path::new("/tmp/applications/firefox.desktop"),
                &contents,
                &["gnome".to_string()],
            )
            .is_none()
        );
    }
}
