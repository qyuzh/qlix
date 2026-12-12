# Implementation status

## Completed in this scaffold

- GPUI Kit launcher window with search input and virtualized results.
- XDG, Flatpak, and Snap desktop-entry discovery.
- Freedesktop icon lookup.
- Fuzzy application search using `nucleo-matcher`.
- `gtk-launch` application launch with `gio launch` and safe `Exec` fallbacks.
- Searchable logout, restart, and power-off actions through
  `gnome-session-quit` with GNOME confirmation prompts enabled.
- File index schema with SQLite FTS5 trigram search.
- Parallel `ignore` walker with path-component exclusions.
- Initial full index, persistent cache reuse, and `--rebuild-index`.
- Debounced `notify` filesystem watcher for incremental updates.
- D-Bus single-instance toggle.
- Linux-safe window hide/show through `QuitMode::Explicit` and an on-demand window controller; no keep-alive window appears in the window switcher.
- Search input is focused immediately and again after the first frame.
- Compact 56 px rounded search-only window that expands to a 520 px dark result panel only while the query is non-empty.
- Launcher window origin is positioned above the vertical center of the active display.
- Escape is handled both as an action binding and as a bubbling key-down fallback.
- GlobalShortcuts portal integration with `--toggle` fallback.
- Development desktop entry and install script.

## Known limitations

- GlobalShortcuts may reject an uninstalled host application with
  `An app id is required`. Use `./scripts/install-dev.sh` and, if the portal
  still rejects the host app, bind `qlix --toggle` in GNOME
  keyboard settings.
- Result selection does not yet persist frecency or recent-use ordering.
- File search currently targets names and paths, not file contents.
- The watcher handles common local filesystem events but does not yet expose
  watcher-overflow recovery state in the UI.
- Multi-monitor placement is delegated to the compositor.
- No settings UI yet; configuration is TOML-only.
