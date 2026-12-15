//! Shared launcher models.

use std::path::PathBuf;

/// The kind of item represented by a search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A desktop application.
    Application,
    /// A fixed Qlix system action.
    SystemAction,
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
            Self::SystemAction => "System",
            Self::File => "File",
            Self::Directory => "Folder",
        }
    }
}

/// The kind of filesystem entry stored in the persistent index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
}

impl FileKind {
    /// Converts a persisted file kind into a search-result kind.
    pub fn item_kind(self) -> ItemKind {
        match self {
            Self::File => ItemKind::File,
            Self::Directory => ItemKind::Directory,
        }
    }
}

/// A built-in desktop session action that Qlix can execute safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemAction {
    /// End the current GNOME session.
    LogOut,
    /// Reboot the computer through the GNOME session manager.
    Restart,
    /// Power off the computer through the GNOME session manager.
    PowerOff,
}

impl SystemAction {
    /// All built-in system actions in display order.
    pub const ALL: [Self; 3] = [Self::LogOut, Self::Restart, Self::PowerOff];

    /// Returns the stable identifier used by search results and deduplication.
    pub const fn id(self) -> &'static str {
        match self {
            Self::LogOut => "qlix:system-action:log-out",
            Self::Restart => "qlix:system-action:restart",
            Self::PowerOff => "qlix:system-action:power-off",
        }
    }

    /// Returns the primary label shown in the result row.
    pub const fn title(self) -> &'static str {
        match self {
            Self::LogOut => "Log Out",
            Self::Restart => "Restart",
            Self::PowerOff => "Power Off",
        }
    }

    /// Returns the supporting description shown in the result row.
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::LogOut => "End the current desktop session",
            Self::Restart => "Reboot the computer",
            Self::PowerOff => "Shut down the computer",
        }
    }

    /// Returns localized keywords and English aliases used for matching.
    pub const fn keywords(self) -> &'static str {
        match self {
            Self::LogOut => "logout log out sign out 注销 登出 退出登录",
            Self::Restart => "restart reboot 重启 重新启动",
            Self::PowerOff => "shutdown shut down power off poweroff 关机 关闭电脑",
        }
    }

    /// Returns the `gnome-session-quit` argument for this action.
    ///
    /// Prompting is intentionally left enabled so GNOME asks for confirmation
    /// before ending the session, rebooting, or powering off.
    pub const fn session_quit_argument(self) -> &'static str {
        match self {
            Self::LogOut => "--logout",
            Self::Restart => "--reboot",
            Self::PowerOff => "--power-off",
        }
    }
}

/// The action performed when a launcher result is activated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SearchTarget {
    /// A desktop entry identified by its `.desktop` file path.
    Desktop(PathBuf),
    /// A regular file identified by its filesystem path.
    File(PathBuf),
    /// A directory identified by its filesystem path.
    Directory(PathBuf),
    /// A fixed desktop session action.
    System(SystemAction),
}

impl SearchTarget {
    /// Returns the user-facing category of this target.
    pub fn kind(&self) -> ItemKind {
        match self {
            Self::Desktop(_) => ItemKind::Application,
            Self::File(_) => ItemKind::File,
            Self::Directory(_) => ItemKind::Directory,
            Self::System(_) => ItemKind::SystemAction,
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
    /// Optional icon path resolved from the Freedesktop icon theme.
    pub icon: Option<PathBuf>,
    /// Target that determines how the result is activated.
    pub target: SearchTarget,
    /// Ranking score. Larger values sort first.
    pub score: i64,
}

impl SearchItem {
    /// Creates an application result targeting a desktop entry.
    pub fn application(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        icon: Option<PathBuf>,
        desktop_path: impl Into<PathBuf>,
        score: i64,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            icon,
            target: SearchTarget::Desktop(desktop_path.into()),
            score,
        }
    }

    /// Creates a file or directory result.
    pub fn file(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        path: impl Into<PathBuf>,
        kind: FileKind,
        score: i64,
    ) -> Self {
        let path = path.into();
        let target = match kind {
            FileKind::File => SearchTarget::File(path),
            FileKind::Directory => SearchTarget::Directory(path),
        };
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            icon: None,
            target,
            score,
        }
    }

    /// Creates a fixed system-action result.
    pub fn for_system_action(action: SystemAction, score: i64) -> Self {
        Self {
            id: action.id().to_string(),
            title: action.title().to_string(),
            subtitle: action.subtitle().to_string(),
            icon: None,
            target: SearchTarget::System(action),
            score,
        }
    }

    /// Returns the user-facing category of this result.
    pub fn kind(&self) -> ItemKind {
        self.target.kind()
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
