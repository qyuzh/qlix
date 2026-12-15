//! Binary entry point for `qlix`.

mod runtime;

use anyhow::Result;

/// Runs the binary and reports startup errors to the caller.
fn main() -> Result<()> {
    runtime::run()
}
