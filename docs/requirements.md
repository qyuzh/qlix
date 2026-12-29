# Requirements

## 1. Product goal

Build a fast, keyboard-first launcher for Ubuntu 26.04 that finds and launches
desktop applications and finds files by name without making the user open a
terminal or file manager.

The interaction target is similar to UILaucher: a global shortcut opens a
single search field, results update while typing, and `Enter` launches the
selected item.

## 2. Supported environment

- Ubuntu 26.04 LTS.
- GNOME on Wayland as the primary environment.
- X11 and non-GNOME compositors are best-effort compatibility targets.
- Rust 2024 edition.
- CPUI 0.4.3 is the default UI backend; GPUI Kit 0.13 remains available as an
  optional backend. They are selected at build time through `ui-cpui` (default)
  or `ui-gpui`.
- Tokio for background work.

## 3. Functional requirements

### 3.1 Global launcher

- The default CPUI build runs as a single resident process owning D-Bus, global
  shortcuts, indexing, filesystem watching, and the CPUI event loop. Hiding
  closes its window and releases the software framebuffer while the process
  remains resident.
- The optional GPUI build uses a lightweight resident daemon plus a short-lived
  UI process. That UI process stays warm for a configurable grace period after
  hiding, then exits and releases renderer resources.
- Both GPUI and CPUI must remain supported. Installed builds compile only the
  selected backend feature so their dependencies do not leak into each other.
  `./scripts/install-dev.sh` defaults to `ui-cpui`; `--ui gpui` selects GPUI.
- A configurable global shortcut shows or hides the launcher.
- The launcher focuses its search field when shown.
- `Esc` hides the launcher without quitting the process.
- A second process invocation must not create a second resident launcher.

### 3.2 Application discovery

- Discover `.desktop` files from XDG application directories.
- Include user, system, Flatpak, and Snap application directories when present.
- Respect `NoDisplay`, `Hidden`, `OnlyShowIn`, `NotShowIn`, and `TryExec`.
- Prefer user entries over system entries with the same desktop ID.
- Resolve application icons through the Freedesktop icon theme.
- Refresh the application registry when installed desktop entries change,
  without requiring a resident-process restart.
- Launch applications through `gtk-launch` when available.
- Fall back to `gio launch`, then a safe direct process launch.
- `Terminal=true` applications must use a terminal launcher when possible.

### 3.3 Application search

- Match application names, generic names, comments, and keywords.
- Support case-insensitive and Unicode-aware matching.
- Rank exact and prefix matches above fuzzy matches.
- Support keyboard selection with `Up`, `Down`, `Home`, and `End`.
- `Enter` launches the selected application.
- `Shift+Enter` opens the application's desktop file location when possible.
- Recent and frequently used applications receive a ranking boost.

### 3.4 File-name search

- Index configured filesystem roots, defaulting to the user's home directory.
- Exclude common generated and metadata directories by path component:
  `.git`, `.hg`, `.svn`, `target`, `node_modules`, `.cache`,
  `.local/share/Trash`, `.npm`, `.yarn`, `.pnpm-store`,
  `.local/share/pnpm/store`, `.bun`, `.deno`, `.next`, `.nuxt`, `.turbo`,
  `.parcel-cache`, `.vite`, `.vscode`, `.idea`, `__pycache__`, `.venv`, `venv`,
  `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.tox`, `.nox`, `dist`, `build`,
  `.gradle`, `.m2`, `.cargo/registry`, `.cargo/git`, `.rustup`, and `go/pkg/mod`.
- Do not follow symbolic links by default.
- Do not cross filesystem boundaries unless a root explicitly asks for it.
- Search file names and paths without blocking the UI.
- Use a persistent index so the launcher is usable before a full rescan.
- Update the index incrementally when files are created, changed, renamed, or
  removed.
- Recover from filesystem watcher overflow with a bounded rescan.

### 3.5 Result behavior

- Results are grouped into applications, files, and system actions.
- The result list is capped by configuration.
- The selected result is visually distinct.
- Empty queries show recent applications and a short hint.
- Indexing status is visible without blocking application results.
- Launch failures are shown as a non-fatal notification.

### 3.6 System actions

- Search `Log Out`, `Restart`, and `Power Off` together with applications and
  files.
- Accept English aliases such as `logout`, `shutdown`, and `reboot`, plus
  Chinese aliases such as `注销`, `重启`, and `关机`.
- Execute only the fixed session actions above; never interpret search text as
  a shell command.
- Use `gnome-session-quit` for logout, reboot, and power-off.
- Leave GNOME's confirmation prompt enabled so a session action cannot be
  triggered accidentally by a single keystroke.
- System actions appear only for a non-empty query.

### 3.7 Configuration

Configuration lives at:

```text
$XDG_CONFIG_HOME/qlix/config.toml
```

The index cache lives at:

```text
$XDG_CACHE_HOME/qlix/index.sqlite3
```

Logs live at:

```text
$XDG_STATE_HOME/qlix/launcher.log
```

Configuration must be readable without launching the UI. Invalid configuration
must fall back to safe defaults and emit a warning.

`ui_warm_timeout_secs` controls how long a separate UI process remains warm
after hiding. It applies to the optional GPUI build and the standalone CPUI
`--ui` process. The default single-process CPUI build keeps its resident
process alive and only closes the window; setting this value to `0` releases a
split UI process immediately at the cost of a cold start on the next show.

## 4. Non-functional requirements

### Performance

- First paint under 300 ms on a normal desktop.
- Hotkey to focused search field under 100 ms.
- Query P95 under 50 ms for 100,000 indexed files.
- Query P95 under 100 ms for 1,000,000 indexed files.
- Resident memory under 200 MB for 1,000,000 indexed files.
- The resident process must stay below 100 MB RSS while hidden and must not
  keep a window, GPU context, or software framebuffer resident while hidden.
- The optional GPUI daemon must not initialize GPUI, wgpu, Vulkan, or font
  atlases before spawning its UI process.
- A split UI process must exit after the configured 30-second warm timeout when
  no new show/toggle request arrives.
- Incremental index visibility under 500 ms.

### Reliability

- A permission error in one directory must not abort the whole index.
- A malformed `.desktop` file must not abort application discovery.
- A failed launch must not crash the resident process.
- The filesystem watcher must cap inotify bookkeeping and degrade gracefully
  instead of exhausting the per-user watch limit.
- Database migrations must be idempotent.
- The index must be rebuildable by deleting the cache database.

### Security

- Never use `sh -c` with user-controlled query text.
- Never execute a file merely because it appears in search results.
- Use `gio open` or `xdg-open` for files, not shell expansion.
- Do not follow symlinks by default.
- Do not index `/proc`, `/sys`, `/dev`, `/run`, or `/tmp` by default.

### Accessibility

- All primary actions must be keyboard reachable.
- The search field must expose an accessible label.
- Result rows must expose names and types through AccessKit.
- Chinese input method composition must not be intercepted as launcher
  shortcuts.

## 5. Out of scope for the first milestone

- Full-text content search.
- Plugin or scripting system.
- Cloud sync.
- Windows and macOS support.
- File previews.
- Arbitrary shell command execution from the search field.
- A full settings UI. A TOML file is sufficient initially.

## 6. Acceptance criteria

The first milestone is accepted when:

1. `cargo run` opens a usable launcher window.
2. Installed `.desktop` applications appear in search.
3. `Enter` launches the selected application.
4. `Esc` hides the launcher.
5. The global shortcut path is implemented and the `--toggle` fallback works.
6. A second instance does not create a second resident process.
7. Logout, restart, and power-off are searchable and invoke GNOME's confirmed
   session action.
8. Core parsing, exclusion, ranking, system-action matching, and FTS tests pass.
9. The project builds with `cargo fmt --check` and `cargo clippy`.
