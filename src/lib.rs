//! Application and file launcher for Ubuntu 26.04.
//!
//! The crate is split into pure domain models, background services, Linux
//! integration, SQLite storage, and a feature-selected UI backend. The default
//! `ui-cpui` feature compiles the CPU-rendered CPUI backend; the optional
//! `ui-gpui` feature compiles GPUI views. Indexing and storage never depend on
//! either UI framework.

#![warn(missing_docs)]

#[cfg(feature = "ui-gpui")]
pub mod app;
#[cfg(feature = "ui-cpui")]
pub mod cpui;
pub mod domain;
pub mod platform;
pub mod services;
pub mod storage;
#[cfg(feature = "ui-gpui")]
pub mod ui;

#[cfg(not(any(feature = "ui-gpui", feature = "ui-cpui")))]
compile_error!("enable either the `ui-gpui` or `ui-cpui` feature");
