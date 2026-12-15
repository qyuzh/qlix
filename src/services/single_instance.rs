//! D-Bus coordination for the resident daemon and on-demand UI process.

use anyhow::Result;
use tracing::info;
use zbus::{
    Connection,
    fdo::{RequestNameFlags, RequestNameReply},
};

use crate::domain::{event::ControlEvent, identity};

/// A named D-Bus service endpoint used by Qlix processes.
#[derive(Debug, Clone, Copy)]
struct Endpoint {
    /// Well-known bus name.
    service: &'static str,
    /// Object path exposing the interface.
    path: &'static str,
    /// Interface name used by method calls.
    interface: &'static str,
}

/// Endpoint exposed by the resident daemon.
const DAEMON_ENDPOINT: Endpoint = Endpoint {
    service: identity::DAEMON_SERVICE,
    path: identity::DAEMON_OBJECT_PATH,
    interface: identity::DAEMON_INTERFACE,
};

/// Endpoint exposed by the short-lived UI process.
const UI_ENDPOINT: Endpoint = Endpoint {
    service: identity::UI_SERVICE,
    path: identity::UI_OBJECT_PATH,
    interface: identity::UI_INTERFACE,
};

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
        let Some(connection) = acquire_connection(DAEMON_ENDPOINT).await? else {
            return Ok(AcquireResult::AlreadyRunning);
        };
        connection
            .object_server()
            .at(DAEMON_ENDPOINT.path, LauncherInterface { events })
            .await?;
        info!(
            service = DAEMON_ENDPOINT.service,
            "resident daemon service acquired"
        );
        Ok(AcquireResult::Owner(Self {
            _connection: connection,
        }))
    }

    /// Toggles the launcher through the resident daemon.
    pub async fn toggle_existing() -> Result<()> {
        call_method(DAEMON_ENDPOINT, "Toggle").await
    }

    /// Shows the launcher through the resident daemon.
    pub async fn show_existing() -> Result<()> {
        call_method(DAEMON_ENDPOINT, "Show").await
    }

    /// Hides the launcher through the resident daemon.
    pub async fn hide_existing() -> Result<()> {
        call_method(DAEMON_ENDPOINT, "Hide").await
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
        let Some(connection) = acquire_connection(UI_ENDPOINT).await? else {
            return Ok(UiAcquireResult::AlreadyRunning);
        };
        connection
            .object_server()
            .at(UI_ENDPOINT.path, UiInterface { events })
            .await?;
        info!(
            service = UI_ENDPOINT.service,
            "launcher UI service acquired"
        );
        Ok(UiAcquireResult::Owner(Self {
            _connection: connection,
        }))
    }

    /// Toggles an existing UI process.
    pub async fn toggle_existing() -> Result<()> {
        call_method(UI_ENDPOINT, "Toggle").await
    }

    /// Shows an existing UI process.
    pub async fn show_existing() -> Result<()> {
        call_method(UI_ENDPOINT, "Show").await
    }

    /// Hides an existing UI process.
    pub async fn hide_existing() -> Result<()> {
        call_method(UI_ENDPOINT, "Hide").await
    }
}

/// Acquires a well-known name and returns the owning connection.
async fn acquire_connection(endpoint: Endpoint) -> Result<Option<Connection>> {
    let connection = Connection::session().await?;
    info!(service = endpoint.service, "requesting D-Bus name");
    let reply = match connection
        .request_name_with_flags(endpoint.service, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(reply) => reply,
        Err(zbus::Error::NameTaken) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    info!(?reply, service = endpoint.service, "D-Bus name reply");
    Ok(match reply {
        RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => Some(connection),
        RequestNameReply::Exists | RequestNameReply::InQueue => None,
    })
}

/// Calls a no-argument method on one of Qlix's D-Bus services.
async fn call_method(endpoint: Endpoint, method: &str) -> Result<()> {
    let connection = Connection::session().await?;
    info!(
        service = endpoint.service,
        method, "calling Qlix D-Bus method"
    );
    connection
        .call_method(
            Some(endpoint.service),
            endpoint.path,
            Some(endpoint.interface),
            method,
            &(),
        )
        .await?;
    Ok(())
}
