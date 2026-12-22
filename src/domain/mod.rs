//! Pure domain models and search primitives.
//!
//! This module intentionally contains no GPUI, Tokio, SQLite, or process
//! types. Keeping these types independent makes the core search behavior easy
//! to test and reuse.

pub mod config;
pub mod event;
pub mod identity;
pub mod launcher_state;
pub mod model;
pub mod query;
pub mod theme;
