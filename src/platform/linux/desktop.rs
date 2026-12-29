//! XDG desktop-entry discovery, parsing, and environment filtering.

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    time::SystemTime,
};

use freedesktop_desktop_entry::DesktopEntry;
use tracing::{debug, warn};

use crate::platform::linux::icons::lookup_icon;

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
    pub fn searchable_text(&self) -> String {
        let mut text = format!("{} {} {}", self.name, self.comment, self.id);
        for keyword in &self.keywords {
            text.push(' ');
            text.push_str(keyword);
        }
        text
    }
}

/// Discovers desktop applications from XDG, Flatpak, and Snap directories.
///
/// User directories are visited before system directories, so an entry with
/// the same desktop ID in a higher-precedence directory wins.
pub fn discover_apps() -> Vec<AppEntry> {
    discover_apps_from_dirs(&desktop_dirs())
}

/// Discovers desktop applications from an explicit list of application directories.
///
/// Directories are visited in precedence order, so an entry with the same
/// desktop ID in an earlier directory wins.
pub(crate) fn discover_apps_from_dirs(directories: &[PathBuf]) -> Vec<AppEntry> {
    let mut by_id: HashMap<String, AppEntry> = HashMap::new();
    let current_desktops = current_desktops();

    for directory in directories {
        let Ok(read_dir) = std::fs::read_dir(directory) else {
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
            let Some(app) = parse_desktop_entry_with_desktops(&path, &contents, &current_desktops)
            else {
                continue;
            };
            by_id.entry(app.id.clone()).or_insert(app);
        }
    }

    let mut entries: Vec<_> = by_id.into_values().collect();
    entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
    debug!(count = entries.len(), "discovered desktop applications");
    entries
}

/// Metadata snapshot used to detect changes in desktop application directories.
///
/// Each tuple contains the desktop-file path, byte length, and modification
/// time. Keeping the exact snapshot avoids hash collisions while remaining much
/// cheaper than reparsing entries and resolving icons.
pub(crate) type DesktopAppsFingerprint = Vec<(PathBuf, Option<u64>, Option<SystemTime>)>;

/// Captures a lightweight fingerprint of desktop files in application directories.
pub(crate) fn desktop_apps_fingerprint(directories: &[PathBuf]) -> DesktopAppsFingerprint {
    let mut files = Vec::new();
    for directory in directories {
        let Ok(read_dir) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("desktop") {
                continue;
            }
            let metadata = entry.metadata().ok();
            files.push((
                path,
                metadata.as_ref().map(std::fs::Metadata::len),
                metadata
                    .as_ref()
                    .and_then(|metadata| metadata.modified().ok()),
            ));
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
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
    let icon = icon_name.as_deref().and_then(lookup_icon);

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
pub(crate) fn desktop_dirs() -> Vec<PathBuf> {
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
