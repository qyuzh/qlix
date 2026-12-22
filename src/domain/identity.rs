//! Stable application and D-Bus identity constants.

/// Application ID used by launcher windows and desktop portals.
pub const APP_ID: &str = "com.qyuzh.qlix";
/// D-Bus service name owned by the resident daemon.
pub const DAEMON_SERVICE: &str = "com.qyuzh.qlix.Launcher";
/// D-Bus object path exposed by the resident daemon.
pub const DAEMON_OBJECT_PATH: &str = "/com/qyuzh/qlix/Launcher";
/// D-Bus interface exposed by the resident daemon.
pub const DAEMON_INTERFACE: &str = "com.qyuzh.qlix.Launcher";
/// D-Bus service name owned by the on-demand UI process.
pub const UI_SERVICE: &str = "com.qyuzh.qlix.UI";
/// D-Bus object path exposed by the on-demand UI process.
pub const UI_OBJECT_PATH: &str = "/com/qyuzh/qlix/UI";
/// D-Bus interface exposed by the on-demand UI process.
pub const UI_INTERFACE: &str = "com.qyuzh.qlix.UI";
