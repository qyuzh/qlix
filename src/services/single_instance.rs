//! D-Bus single-instance coordination.

use anyhow::Result;
use tracing::info;
use zbus::{
    Connection,
    fdo::{RequestNameFlags, RequestNameReply},
};

use crate::domain::event::ControlEvent;

/// Stable D-Bus service name used by the resident launcher.
const SERVICE_NAME: &str = "io.github.ubuntu_launcher.Launcher";
/// D-Bus object path exposing the launcher interface.
const OBJECT_PATH: &str = "/io/github/ubuntu_launcher/Launcher";
/// D-Bus interface name.
const INTERFACE_NAME: &str = "io.github.ubuntu_launcher.Launcher";

/// D-Bus interface used by secondary launcher invocations.
struct LauncherInterface {
    /// Event channel connected to the resident UI.
    events: flume::Sender<ControlEvent>,
}

#[zbus::interface(name = "io.github.ubuntu_launcher.Launcher")]
impl LauncherInterface {
    /// Toggles the resident launcher window.
    async fn toggle(&self) {
        let _ = self.events.send(ControlEvent::Toggle);
    }
}

/// Result of attempting to acquire the single-instance name.
pub enum AcquireResult {
    /// This process owns the resident launcher name.
    Owner(SingleInstance),
    /// Another process already owns the name.
    AlreadyRunning,
}

/// Owned D-Bus connection for the resident launcher.
pub struct SingleInstance {
    /// Connection that owns the well-known name.
    _connection: Connection,
}

impl SingleInstance {
    /// Attempts to acquire the resident launcher name.
    pub async fn acquire(events: flume::Sender<ControlEvent>) -> Result<AcquireResult> {
        let connection = Connection::session().await?;
        info!("requesting single-instance name");
        let reply = match connection
            .request_name_with_flags(SERVICE_NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await
        {
            Ok(reply) => reply,
            Err(zbus::Error::NameTaken) => return Ok(AcquireResult::AlreadyRunning),
            Err(error) => return Err(error.into()),
        };
        info!(?reply, "single-instance name reply");

        match reply {
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => {
                connection
                    .object_server()
                    .at(OBJECT_PATH, LauncherInterface { events })
                    .await?;
                info!(service = SERVICE_NAME, "single-instance service acquired");
                Ok(AcquireResult::Owner(Self {
                    _connection: connection,
                }))
            }
            RequestNameReply::Exists | RequestNameReply::InQueue => {
                Ok(AcquireResult::AlreadyRunning)
            }
        }
    }

    /// Toggles an existing resident launcher.
    pub async fn toggle_existing() -> Result<()> {
        let connection = Connection::session().await?;
        info!("calling existing launcher Toggle");
        connection
            .call_method(
                Some(SERVICE_NAME),
                OBJECT_PATH,
                Some(INTERFACE_NAME),
                "Toggle",
                &(),
            )
            .await?;
        info!("existing launcher Toggle returned");
        Ok(())
    }
}
