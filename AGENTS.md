# AGENTS.md

## Project

`Qlix` is a keyboard-first application and file launcher for
Ubuntu 26.04 running GNOME on Wayland. The primary implementation language is
Rust 2024.

## Product constraints

- A lightweight resident daemon owns D-Bus, global shortcuts, file indexing, and
  filesystem watching.
- GPUI runs only in a short-lived UI process. The UI removes its window when
  hidden and exits after a configurable warm grace period (30 seconds by
  default) so repeated toggles stay immediate without keeping GPU resources
  resident indefinitely.
- GPUI Kit owns the UI and must stay on the UI process's main thread.
- Tokio owns background I/O, indexing, database work, D-Bus, and process launch.
- Never block the GPUI main thread with filesystem scans or SQLite calls.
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
- The resident daemon must not initialize GPUI, wgpu, Vulkan, or font atlases.
  Keep idle daemon memory bounded and cap inotify directory watches.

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
- `ui/`: GPUI views and keyboard actions.

Keep GPUI types out of `domain/` and `storage/`. Keep filesystem and process
side effects out of `domain/`.

## Commands

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo run
```

## Current milestone

The initial implementation is the M0/M1 skeleton:

1. GPUI window and search UI.
2. XDG desktop-entry discovery.
3. Application search and launch.
4. Global shortcut portal integration.
5. Single-instance toggle path.
6. File index schema and initial indexing foundation.
7. Built-in logout, restart, and power-off actions.
8. Lightweight daemon with an on-demand UI process.

File indexing should remain asynchronous and must not delay first paint.
