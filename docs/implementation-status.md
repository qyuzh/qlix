# Implementation status

## Completed in this scaffold

- Default single-process CPUI launcher backend (`ui-cpui`) with search input
  and virtualized results; optional GPUI Kit backend (`ui-gpui`) remains
  available.
- XDG, Flatpak, and Snap desktop-entry discovery with automatic registry refresh
  when desktop files change.
- Freedesktop icon lookup.
- Fuzzy application search using `nucleo-matcher`.
- Query debounce, application matching, file ranking, and deduplication run on
  the background executor; only the latest generation updates the UI.
- `gtk-launch` application launch with `gio launch` and safe `Exec` fallbacks.
- Searchable logout, restart, and power-off actions through
  `gnome-session-quit` with GNOME confirmation prompts enabled.
- File index schema with SQLite FTS5 trigram search.
- Parallel `ignore` walker with path-component exclusions.
- Initial full index, persistent cache reuse, and `--rebuild-index`.
- Debounced, exclusion-aware `notify` watcher with a bounded directory-watch
  count for incremental updates.
- Single resident CPUI process with D-Bus, global shortcuts, indexing,
  filesystem watching, and the CPUI event loop. Hiding closes the window and
  releases the software framebuffer.
- Optional GPUI daemon + short-lived UI process with a configurable 30-second
  warm grace period.
- Runtime process orchestration, platform/linux integration, indexing, storage
  migrations, and launcher UI state are separated into focused modules.
- Daemon D-Bus single-instance control; optional GPUI builds additionally use a
  UI-process D-Bus name to prevent duplicate windows.
- Search input is focused immediately and again after the first frame.
- Compact 56 px rounded search-only window that expands to a 520 px dark result panel only while the query is non-empty.
- Launcher window origin is positioned above the vertical center of the active display.
- Escape is handled both as an action binding and as a bubbling key-down fallback.
- GlobalShortcuts portal integration with `--toggle` fallback.
- CPUI backend integrated into the default single resident process with the
  same search worker, launch service, D-Bus controls, and keyboard interactions
  as GPUI.
- Development desktop entry and install script with `--ui cpui|gpui` feature
  selection; CPUI is the default.

## Known limitations

- GlobalShortcuts may reject an uninstalled host application with
  `An app id is required`. Use `./scripts/install-dev.sh` and, if the portal
  still rejects the host app, bind `qlix --toggle` in GNOME
  keyboard settings.
- Result selection does not yet persist frecency or recent-use ordering.
- File search currently targets names and paths, not file contents.
- The watcher handles common local filesystem events but does not yet expose
  watcher-overflow recovery state in the UI.
- When the directory-watch cap is reached, changes outside the watched subset
  require an index rebuild to become visible.
- The optional GPUI backend pays GPU/font initialization cost on the first show
  after its warm UI process has exited.
- Multi-monitor placement is delegated to the compositor.
- No settings UI yet; configuration is TOML-only.
