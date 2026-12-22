//! On-demand UI backend dispatch for the compiled feature set.

use anyhow::Result;

/// Runs the UI backend selected when this binary was built.
///
/// A CPUI-only build uses CPUI. When both UI features are compiled for
/// development, `QLIX_UI_BACKEND=gpui` selects GPUI; otherwise CPUI is used.
/// Installed builds enable only one UI feature through `install-dev.sh`.
pub(crate) fn run() -> Result<()> {
    if super::cpui_selected() {
        #[cfg(feature = "ui-cpui")]
        return super::cpui_ui_process::run();
        #[cfg(not(feature = "ui-cpui"))]
        unreachable!("CPUI backend selected without the ui-cpui feature");
    }

    #[cfg(feature = "ui-gpui")]
    return super::gpui_ui_process::run();

    #[cfg(not(feature = "ui-gpui"))]
    unreachable!("no UI backend feature enabled");
}
