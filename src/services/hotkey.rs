//! Global shortcut integration through the XDG desktop portal.

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use tracing::{info, warn};

use crate::domain::event::ControlEvent;

/// Registers and listens for the launcher's global shortcut.
#[derive(Debug, Clone)]
pub struct HotkeyService {
    /// Shortcut trigger in XDG shortcuts syntax.
    hotkey: String,
    /// Event channel used to notify the window controller.
    events: flume::Sender<ControlEvent>,
}

impl HotkeyService {
    /// Creates a hotkey service.
    pub fn new(hotkey: impl Into<String>, events: flume::Sender<ControlEvent>) -> Self {
        Self {
            hotkey: hotkey.into(),
            events,
        }
    }

    /// Runs the portal session until the portal stream closes.
    ///
    /// The portal may display a permission dialog on first use. A portal
    /// failure is logged and leaves the `--toggle` CLI fallback available.
    pub async fn run(self) -> anyhow::Result<()> {
        let connection = ashpd::zbus::Connection::session().await?;
        let app_id = "io.github.ubuntu_launcher.Launcher".try_into()?;
        if let Err(error) =
            ashpd::register_host_app_with_connection(connection.clone(), app_id).await
        {
            warn!(%error, "host application registration failed");
        }

        let global_shortcuts = GlobalShortcuts::with_connection(connection).await?;
        let session = global_shortcuts.create_session(Default::default()).await?;
        let shortcuts = [NewShortcut::new("toggle", "Show or hide Ubuntu Launcher")
            .preferred_trigger(Some(self.hotkey.as_str()))];
        let request = global_shortcuts
            .bind_shortcuts(&session, &shortcuts, None, Default::default())
            .await?;
        let _ = request.response()?;
        info!(hotkey = %self.hotkey, "global shortcut registered");

        let mut activated = global_shortcuts.receive_activated().await?;
        while let Some(_activation) = activated.next().await {
            if self.events.send(ControlEvent::Toggle).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// Spawns the portal listener on a Tokio runtime.
    pub fn spawn(self, runtime: &tokio::runtime::Handle) {
        runtime.spawn(async move {
            if let Err(error) = self.run().await {
                warn!(%error, "global shortcut portal unavailable; use --toggle fallback");
            }
        });
    }
}
