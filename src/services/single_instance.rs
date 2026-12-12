//! D-Bus coordination for the resident daemon and on-demand UI process.

use anyhow::Result;
use tracing::info;
use zbus::{
    Connection,
    fdo::{RequestNameFlags, RequestNameReply},
};

use crate::domain::event::ControlEvent;

/// Stable D-Bus service name used by the resident daemon.
const SERVICE_NAME: &str = "com.qyuzh.qlix.Launcher";
/// D-Bus object path exposing the resident launcher interface.
const OBJECT_PATH: &str = "/com/qyuzh/qlix/Launcher";
/// D-Bus interface exposed by the resident daemon.
const INTERFACE_NAME: &str = "com.qyuzh.qlix.Launcher";
/// D-Bus service name used while a launcher window is visible.
const UI_SERVICE_NAME: &str = "com.qyuzh.qlix.UI";
/// D-Bus object path exposing the on-demand UI interface.
const UI_OBJECT_PATH: &str = "/com/qyuzh/qlix/UI";
/// D-Bus interface exposed by the on-demand UI process.
const UI_INTERFACE_NAME: &str = "com.qyuzh.qlix.UI";

/// D-Bus interface implemented by the resident daemon.
struct LauncherInterface {
    /// Event channel consumed by the daemon event loop.
    events: flume::Sender<ControlEvent>,
}

#[zbus::interface(name = "com.qyuzh.qlix.Launcher")]
impl LauncherInterface {
    /// Toggles the launcher window, starting the UI process when necessary.
    async fn toggle(&self) {
        let _ = self.events.send(ControlEvent::Toggle);
    }

    /// Shows the launcher, starting the UI process when necessary.
    async fn show(&self) {
        let _ = self.events.send(ControlEvent::Show);
    }

    /// Hides the launcher if a UI process is visible.
    async fn hide(&self) {
        let _ = self.events.send(ControlEvent::Hide);
    }
}

/// D-Bus interface implemented by the short-lived UI process.
struct UiInterface {
    /// Event channel consumed by the UI window controller.
    events: flume::Sender<ControlEvent>,
}

#[zbus::interface(name = "com.qyuzh.qlix.UI")]
impl UiInterface {
    /// Hides the visible launcher window and exits the UI process.
    async fn toggle(&self) {
        let _ = self.events.send(ControlEvent::Toggle);
    }

    /// Activates the existing launcher window.
    async fn show(&self) {
        let _ = self.events.send(ControlEvent::Show);
    }

    /// Hides the visible launcher window and exits the UI process.
    async fn hide(&self) {
        let _ = self.events.send(ControlEvent::Hide);
    }
}

/// Result of attempting to acquire the resident daemon's D-Bus name.
pub enum AcquireResult {
    /// This process owns the resident daemon name.
    Owner(SingleInstance),
    /// Another process already owns the resident daemon name.
    AlreadyRunning,
}

/// Result of attempting to acquire the UI process's D-Bus name.
pub enum UiAcquireResult {
    /// This process owns the UI name and may open a launcher window.
    Owner(UiInstance),
    /// Another UI process is already running.
    AlreadyRunning,
}

/// Owned D-Bus connection for the resident daemon.
pub struct SingleInstance {
    /// Connection that owns the well-known daemon name.
    _connection: Connection,
}

impl SingleInstance {
    /// Attempts to acquire the resident daemon name.
    pub async fn acquire(events: flume::Sender<ControlEvent>) -> Result<AcquireResult> {
        let connection = Connection::session().await?;
        info!("requesting resident daemon name");
        let reply = match connection
            .request_name_with_flags(SERVICE_NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await
        {
            Ok(reply) => reply,
            Err(zbus::Error::NameTaken) => return Ok(AcquireResult::AlreadyRunning),
            Err(error) => return Err(error.into()),
        };
        info!(?reply, "resident daemon name reply");

        match reply {
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => {
                connection
                    .object_server()
                    .at(OBJECT_PATH, LauncherInterface { events })
                    .await?;
                info!(service = SERVICE_NAME, "resident daemon service acquired");
                Ok(AcquireResult::Owner(Self {
                    _connection: connection,
                }))
            }
            RequestNameReply::Exists | RequestNameReply::InQueue => {
                Ok(AcquireResult::AlreadyRunning)
            }
        }
    }

    /// Toggles the launcher through the resident daemon.
    pub async fn toggle_existing() -> Result<()> {
        call_method(SERVICE_NAME, OBJECT_PATH, INTERFACE_NAME, "Toggle").await
    }

    /// Shows the launcher through the resident daemon.
    pub async fn show_existing() -> Result<()> {
        call_method(SERVICE_NAME, OBJECT_PATH, INTERFACE_NAME, "Show").await
    }

    /// Hides the launcher through the resident daemon.
    pub async fn hide_existing() -> Result<()> {
        call_method(SERVICE_NAME, OBJECT_PATH, INTERFACE_NAME, "Hide").await
    }
}

/// Owned D-Bus connection for the on-demand UI process.
pub struct UiInstance {
    /// Connection that owns the well-known UI name.
    _connection: Connection,
}

impl UiInstance {
    /// Attempts to acquire the UI process name.
    pub async fn acquire(events: flume::Sender<ControlEvent>) -> Result<UiAcquireResult> {
        let connection = Connection::session().await?;
        info!("requesting launcher UI name");
        let reply = match connection
            .request_name_with_flags(UI_SERVICE_NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await
        {
            Ok(reply) => reply,
            Err(zbus::Error::NameTaken) => return Ok(UiAcquireResult::AlreadyRunning),
            Err(error) => return Err(error.into()),
        };

        match reply {
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => {
                connection
                    .object_server()
                    .at(UI_OBJECT_PATH, UiInterface { events })
                    .await?;
                info!(service = UI_SERVICE_NAME, "launcher UI service acquired");
                Ok(UiAcquireResult::Owner(Self {
                    _connection: connection,
                }))
            }
            RequestNameReply::Exists | RequestNameReply::InQueue => {
                Ok(UiAcquireResult::AlreadyRunning)
            }
        }
    }

    /// Toggles an existing UI process.
    pub async fn toggle_existing() -> Result<()> {
        call_method(UI_SERVICE_NAME, UI_OBJECT_PATH, UI_INTERFACE_NAME, "Toggle").await
    }

    /// Shows an existing UI process.
    pub async fn show_existing() -> Result<()> {
        call_method(UI_SERVICE_NAME, UI_OBJECT_PATH, UI_INTERFACE_NAME, "Show").await
    }

    /// Hides an existing UI process.
    pub async fn hide_existing() -> Result<()> {
        call_method(UI_SERVICE_NAME, UI_OBJECT_PATH, UI_INTERFACE_NAME, "Hide").await
    }
}

/// Calls a no-argument method on one of Qlix's D-Bus services.
async fn call_method(service: &str, path: &str, interface: &str, method: &str) -> Result<()> {
    let connection = Connection::session().await?;
    info!(service, method, "calling Qlix D-Bus method");
    connection
        .call_method(Some(service), path, Some(interface), method, &())
        .await?;
    Ok(())
}
