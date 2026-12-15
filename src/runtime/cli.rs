//! Command-line parsing for the Qlix binary.

use anyhow::{Result, bail};
use tracing::warn;

/// Parsed command-line flags before validation.
#[derive(Debug, Default)]
struct Args {
    /// Start only the resident daemon.
    hidden: bool,
    /// Start the internal GPUI UI process.
    ui: bool,
    /// Toggle an existing launcher.
    toggle: bool,
    /// Rebuild the file index when starting a daemon.
    rebuild_index: bool,
    /// Print usage and exit.
    help: bool,
}

/// A validated process command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    /// Show the launcher.
    Show {
        /// Rebuild the index if a daemon must be started.
        rebuild_index: bool,
    },
    /// Toggle the launcher.
    Toggle {
        /// Rebuild the index if a daemon must be started.
        rebuild_index: bool,
    },
    /// Run the resident daemon.
    Daemon {
        /// Rebuild the file index before watching.
        rebuild_index: bool,
    },
    /// Run the on-demand GPUI process.
    Ui,
    /// Print command help.
    Help,
}

/// Parses and validates supported command-line arguments.
pub(crate) fn parse() -> Result<Command> {
    let mut args = Args::default();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--hidden" => args.hidden = true,
            "--ui" => args.ui = true,
            "--toggle" => args.toggle = true,
            "--rebuild-index" => args.rebuild_index = true,
            "--help" | "-h" => args.help = true,
            _ => warn!(argument, "ignoring unknown argument"),
        }
    }

    if args.help {
        return Ok(Command::Help);
    }
    if args.ui {
        if args.hidden || args.toggle {
            bail!("--ui cannot be combined with --hidden or --toggle");
        }
        return Ok(Command::Ui);
    }
    if args.hidden {
        if args.toggle {
            bail!("--hidden cannot be combined with --toggle");
        }
        return Ok(Command::Daemon {
            rebuild_index: args.rebuild_index,
        });
    }
    if args.toggle {
        return Ok(Command::Toggle {
            rebuild_index: args.rebuild_index,
        });
    }
    Ok(Command::Show {
        rebuild_index: args.rebuild_index,
    })
}

/// Prints command-line help.
pub(crate) fn print_help() {
    println!(
        "qlix\n\n\
         Usage: qlix [--toggle] [--rebuild-index]\n\
         Internal: qlix --hidden | --ui\n\n\
         Options:\n\
           --hidden          Run only the resident background daemon\n\
           --ui              Run the short-lived launcher UI process\n\
           --toggle          Toggle the launcher\n\
           --rebuild-index   Rebuild the file index when starting the daemon\n\
           -h, --help        Show this help"
    );
}
