# AGENTS.md

## Project

`Qlix` is a keyboard-first application and file launcher for
Ubuntu 26.04 running GNOME on Wayland. The primary implementation language is
Rust 2024.

## Product constraints

- The default `ui-cpui` build runs as a single resident process that owns D-Bus,
  global shortcuts, file indexing, filesystem watching, and the CPUI event loop.
  Hiding closes the CPUI window and releases the software framebuffer without
  exiting the resident process.
- The optional `ui-gpui` build remains supported with a lightweight resident
  daemon plus a short-lived GPUI UI process. That UI removes its window when
  hidden and exits after the configurable warm grace period.
- Both UI backends are selected by Cargo feature: `ui-cpui` (default,
  CPU-rendered CPUI) or `ui-gpui` (GPUI Kit). Installed builds compile only the
  selected backend; development builds may enable both features.
- The selected UI backend owns the UI main thread. GPUI Kit types must not be
  used by CPUI, and CPUI types must not leak into domain/storage.
- Tokio owns background I/O, indexing, database work, D-Bus, and process launch.
- Never block the UI main thread with filesystem scans or SQLite calls.
- The first supported target is Ubuntu 26.04 with GNOME Wayland. X11 and other
  compositors are compatibility targets, not the primary path.
- Do not depend on `wlr-layer-shell` being available on GNOME. A normal
  undecorated, centered window is the primary implementation.
- Global shortcuts use `org.freedesktop.portal.GlobalShortcuts` through
  `ashpd`; provide a CLI `--toggle` fallback for desktop environments that
  cannot register the portal shortcut.
- Application launch should prefer `gtk-launch`, fall back to `gio launch`, and
  must never concatenate untrusted input into a shell command.
- Built-in session actions are fixed, allow-listed commands. They must use
  `gnome-session-quit` with confirmation prompting enabled and must never
  execute text entered in the search field as a command.
- The resident daemon must not initialize GPUI, CPUI, wgpu, Vulkan, font
  atlases, or software renderer state. Keep idle daemon memory bounded and cap
  inotify directory watches.

## Rust documentation policy

Every function, method, associated function, struct, enum, trait, type alias,
constant, module, and non-trivial field must have RustDoc comments.

- Use `///` for items and fields.
- Use `//!` for module-level documentation.
- Document behavior, ownership, error conditions, and thread/runtime
  expectations where relevant.
- Keep documentation accurate when code changes.
- Public APIs must remain documented even when they are re-exported.
- Do not add empty or tautological comments such as `/// The name.` when a
  more useful description is possible.

## Testing policy

Tests should protect core behavior, not inflate the test count.

Required test areas:

- Desktop entry parsing and filtering.
- Path exclusion matching, especially `target`, `.git`, and `node_modules`.
- Query normalization and search ranking.
- SQLite FTS5 indexing and lookup behavior.
- Stale search-result rejection when a newer query exists.

Avoid:

- Tests that only assert a getter returns the value it was constructed with.
- Tests that duplicate compiler checks.
- Tests for GPUI layout details unless they cover a user-visible interaction.
- Large fixture trees checked into the repository.

Prefer small temporary directories and focused integration tests.

## Architecture

- `domain/`: pure data types and search/config models.
- `services/`: application registry, search, launcher, hotkey, and indexing.
- `storage/`: SQLite schema and migrations.
- `platform/linux/`: XDG desktop integration, icon lookup, and portal helpers.
- `ui/`: GPUI views and keyboard actions (`ui-gpui`).
- `cpui/`: CPUI launcher backend, rendering, and search worker (`ui-cpui`).

Keep GPUI and CPUI types out of `domain/` and `storage/`. Keep filesystem and
process side effects out of `domain/`.

## Commands

```bash
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo test --no-default-features --features ui-gpui --lib
cargo run
cargo run --no-default-features --features ui-gpui
./scripts/install-dev.sh --ui cpui
./scripts/install-dev.sh --ui gpui
```

## Current milestone

The initial implementation is the M0/M1 skeleton:

1. Default single-process CPUI and optional GPUI window and search UI.
2. XDG desktop-entry discovery.
3. Application search and launch.
4. Global shortcut portal integration.
5. Single-instance toggle path.
6. File index schema and initial indexing foundation.
7. Built-in logout, restart, and power-off actions.
8. Single-process CPUI resident launcher and optional split-process GPUI lifecycle.

File indexing should remain asynchronous and must not delay first paint.
