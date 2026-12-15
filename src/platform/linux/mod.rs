//! Linux desktop integration.
//!
//! XDG desktop-entry discovery, Freedesktop icon lookup, and detached process
//! spawning live here so application services remain platform-agnostic.

pub mod desktop;
pub mod icons;
pub mod process;
