//! Application and file launcher for Ubuntu 26.04.
//!
//! The crate is split into pure domain models, background services, Linux
//! integration, SQLite storage, and GPUI views. The binary entry point wires
//! those layers together without leaking GPUI types into the indexing code.

#![warn(missing_docs)]

pub mod app;
pub mod domain;
pub mod platform;
pub mod services;
pub mod storage;
pub mod ui;
