# Design

## 1. Architecture summary

The default CPUI build uses one resident process. The optional GPUI build keeps
the daemon + short-lived UI process split:

```text
Default ui-cpui: single resident process
  com.qyuzh.qlix.Launcher
    Tokio runtime: D-Bus, GlobalShortcuts, file indexer, watcher
    Main thread: CPUI event loop
      CpuiApplication / software renderer
      background search worker -> shared SearchService / SQLite FTS5
    Toggle/Show -> open window; Hide/Esc -> close window, keep process resident

Optional ui-gpui: daemon + on-demand UI process
  com.qyuzh.qlix.Launcher
    Tokio runtime: D-Bus, GlobalShortcuts, file indexer, watcher
          Toggle / Show
                |
                v
  com.qyuzh.qlix.UI process (short-lived, warm for a grace period)
    GPUI Kit main thread: LauncherView / InputState / result list
    Tokio runtime: shared services / search
```

CPUI keeps no window or software framebuffer while hidden, but remains resident
as the daemon. GPUI removes its window when hidden and exits after
`ui_warm_timeout_secs`, releasing GPU driver mappings and font atlases. Installed
builds enable exactly one UI feature (`ui-cpui`, the default, or `ui-gpui`);
development builds may enable both for comparison.

## 2. Module layout

```text
src/
  main.rs
  lib.rs
  app.rs                 # GPUI UI lifecycle (ui-gpui)
  cpui/                  # CPUI backend and background worker (ui-cpui)
  runtime/
    cli.rs
    daemon.rs
    process.rs
    ui_process.rs        # compiled-backend dispatch
    gpui_ui_process.rs
    cpui_ui_process.rs
  domain/
    config.rs
    event.rs
    identity.rs
    launcher_state.rs    # shared pure UI state
    model.rs
    query.rs
  platform/
    linux/
      desktop.rs
      icons.rs
      process.rs
  services/
    app_registry.rs
    hotkey.rs
    indexing/
      initial.rs
      walker.rs
      watcher.rs
    launcher.rs
    search.rs
    single_instance.rs
    config.rs
  storage/
    db.rs
    migrations.rs
  ui/                    # GPUI views and actions (ui-gpui)
    actions.rs
    launcher/
      mod.rs
      render.rs
      row.rs
```

`domain` contains no GPUI, CPUI, Tokio, SQLite, or process types. `storage`
contains SQLite only. `platform/linux` contains XDG/desktop integration, icon
lookup, and detached process spawning. `runtime` owns process-mode wiring;
`app.rs` owns the GPUI lifecycle; `cpui/` owns the CPUI lifecycle and renderer
glue.

## 3. Startup sequence

Default CPUI startup (`qlix --hidden`):

1. Load configuration and initialize tracing.
2. Build a four-worker Tokio runtime.
3. Acquire `com.qyuzh.qlix.Launcher` and start the D-Bus interface.
4. Open SQLite and reuse an existing persistent file index.
5. Start the GlobalShortcuts portal listener and the bounded watcher/indexer.
6. Enter the CPUI event loop on the main thread with no window yet.
7. On Toggle/Show, open the CPUI window in the same process. On Hide/Esc or
   result activation, close the window to release the framebuffer while the
   daemon process remains resident.

Optional GPUI startup (`qlix --hidden` then `qlix --ui`):

1. The resident daemon owns `com.qyuzh.qlix.Launcher`, indexing, watcher, and
   global shortcuts.
2. On Toggle/Show the daemon signals an existing `com.qyuzh.qlix.UI` process or
   spawns `qlix --ui`.
3. The GPUI UI process opens SQLite, discovers applications, initializes GPUI,
   fonts, wgpu, and the launcher window.
4. Hiding removes the window; the UI process exits after
   `ui_warm_timeout_secs` if no new Show/Toggle request arrives.

When both UI features are compiled for development, `QLIX_UI_BACKEND=gpui`
selects the GPUI split path; otherwise CPUI is used.

`qlix --toggle` first asks the daemon to toggle. If the daemon is absent, it
starts `qlix --hidden`, waits for its D-Bus name, and then sends the request.

## 4. UI model

Both backends share the pure `LauncherState` in `domain/` and expose the same
keyboard model. The GPUI `LauncherView` additionally owns `Entity<InputState>`
and subscriptions; the CPUI application owns its query buffer, worker channels,
and D-Bus control bridge. In the default CPUI build it also owns the resident
process event loop; the warm-exit epoch is only used by standalone UI-process
launches.

Keyboard actions:

| Key | Action |
| --- | --- |
| Up | previous result |
| Down | next result |
| Home | first result |
| End | last result |
| Enter | activate selected result |
| Shift+Enter | reveal selected application desktop file |
| Esc | hide launcher |
| Ctrl+Q | quit the UI process |

GPUI uses a normal undecorated window centered on the active display. CPUI
uses a transparent full-work-area window with a rounded dark panel, matching
the existing launcher visual language. Neither path depends on
`wlr-layer-shell`, because the primary target is GNOME. CPUI closes its window
when hidden or after activation, releasing the software framebuffer while the
single resident process remains alive. GPUI removes its window from the
short-lived UI process and exits after the warm grace period. The daemon or
single-process CPUI event loop remains alive throughout.

## 5. Search pipeline

```text
GPUI path
  main thread
    query change
      -> increment generation
      -> cancel previous background search task
      -> spawn background search task

  background executor
    debounce 40 ms
      -> search applications in memory
      -> query SQLite FTS5 for file candidates
      -> rank candidates
      -> merge and deduplicate
      -> send SearchCompleted { generation, results }

  main thread
    event pump
      -> drop stale generation
      -> update UI

CPUI path
  main thread
    query change
      -> increment generation
      -> send SearchRequest { generation, query } to worker

  current-thread Tokio worker
    trailing 40 ms debounce and coalesce
      -> same SearchService pipeline
      -> send AppEvent
      -> wake CPUI with Waker

  main thread
    update pass
      -> drop stale generation
      -> update UI
```

The UI main thread never runs application fuzzy matching, file-result scoring,
sorting, or deduplication. GPUI uses its background executor; CPUI starts a
dedicated current-thread Tokio search worker and wakes the UI with `Waker`.
SQLite work executes on the `tokio-rusqlite` worker thread in both cases.

Normalization uses NFKC and lowercase conversion. Empty queries return recent
applications.

Application ranking:

1. Exact name.
2. Name prefix.
3. Name substring.
4. Keyword/comment match.
5. Fuzzy match.

File ranking:

1. Exact basename.
2. Basename prefix.
3. Basename substring.
4. Path substring.
5. Fuzzy candidate score.

Frecency is applied after match scoring. The use count is capped and decayed
over time.

## 6. SQLite schema

```sql
CREATE TABLE files (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    name_fold   TEXT NOT NULL,
    path_fold   TEXT NOT NULL,
    kind        INTEGER NOT NULL,
    mtime_ns    INTEGER,
    size        INTEGER,
    root_id     INTEGER NOT NULL
);

CREATE VIRTUAL TABLE files_fts USING fts5(
    name_fold,
    path_fold,
    content='files',
    content_rowid='id',
    tokenize='trigram case_sensitive 0'
);

CREATE TABLE frecency (
    path         TEXT PRIMARY KEY,
    use_count    INTEGER NOT NULL DEFAULT 0,
    last_used_ns INTEGER NOT NULL
);
```

SQLite runs with WAL, `synchronous=NORMAL`, and a busy timeout. Writes are
batched. The database is a cache and may be deleted to force a rebuild.

## 7. Indexing

The walker uses `ignore::WalkBuilder` with:

- `follow_links(false)` by default.
- `same_file_system(true)`.
- parallel traversal.
- a configurable maximum depth.
- exact path-component exclusions.

The walker skips sockets, FIFOs, and device files. Permission errors are
logged and skipped. Existing index rows are reused on startup unless
`--rebuild-index` is passed.

`notify` watches indexed roots. Events are debounced and written in batches.
Watcher overflow recovery is a follow-up hardening item; the current watcher
logs watch failures and leaves the initial index available.

## 8. Application registry

Desktop entries are loaded from XDG application directories. The registry
deduplicates by desktop ID, with user directories taking precedence. Background
searches compare a lightweight path/length/mtime fingerprint of desktop files
and reload the registry when entries are added, removed, or updated, so newly
installed applications become searchable without restarting the resident
process.

Launching prefers:

```text
gtk-launch <desktop-id>
```

Fallback behavior uses `gio launch <desktop-file>` and only then parses `Exec`.
`gtk-launch` correctly activates GNOME applications marked
`DBusActivatable=true`, which `gio launch` does not reliably do in this session. The fallback
does not use a shell. `Terminal=true` uses `xdg-terminal-exec` or
`$TERMINAL -e`.

Built-in session actions are represented by a closed `SystemAction` enum:

```text
Log Out  -> gnome-session-quit --logout
Restart  -> gnome-session-quit --reboot
Power Off -> gnome-session-quit --power-off
```

They join application and file results only after the user enters a query.
English and Chinese aliases are searchable. The launcher spawns the fixed
argument list without a shell and deliberately omits `--no-prompt`, leaving
GNOME's confirmation dialog in control of the destructive action.

## 9. Linux integration

### Global shortcut

`ashpd::desktop::global_shortcuts` creates a session and binds a `toggle`
shortcut. The portal may show a permission dialog on first use. If the portal
is unavailable, the user can bind:

```bash
qlix --toggle
```

in the desktop environment's keyboard settings.

### Single instance

The resident daemon owns `com.qyuzh.qlix.Launcher`. A second invocation calls
Toggle, Show, or Hide on that service and exits. While visible, the UI process
owns `com.qyuzh.qlix.UI`; this prevents duplicate windows and lets a second
toggle close the visible UI. The daemon D-Bus name is also the stable
application identity used by the portal.

The watcher uses non-recursive inotify watches over only directories accepted
by the index exclusion rules. A 16,384-directory cap prevents the bookkeeping
and kernel watch tables from consuming hundreds of megabytes or exhausting the
system limit.

### Window behavior

The launcher uses a normal undecorated window. GNOME controls placement and
focus. The implementation must tolerate compositor refusal to position a
window and must remain usable with keyboard focus.

## 10. Error handling

- Configuration errors fall back to defaults and log a warning.
- Desktop entry errors are skipped per file.
- Index errors are surfaced as `IndexStatus::Error` but do not stop the UI.
- Launch errors are shown as a notification.
- Portal errors are logged and leave the CLI fallback available.
- Database migration errors are fatal at startup because the index cannot be
  trusted.

## 11. Testing strategy

Core unit tests:

- Desktop entry filtering.
- Exclusion matching.
- Query normalization.
- Ranking order.
- FTS5 insert/search.
- Stale generation rejection.

Integration tests use temporary directories. UI tests are limited to
user-visible keyboard behavior and result selection; layout details are not
unit-tested. Manual smoke tests cover GNOME Wayland, Chinese IME input,
multi-monitor, HiDPI, portal permission flow, and both feature variants.

## 12. Milestones

### M0: technical spike

- Feature-selected GPUI or CPUI window.
- Global shortcut portal.
- Single-instance toggle.
- `gtk-launch` with safe fallbacks.
- Built-in logout, restart, and power-off actions.
- Chinese IME smoke test.

### M1: application launcher

- Desktop discovery.
- Application search.
- Icons.
- Recent applications.
- Keyboard navigation.

### M2: file index

- SQLite FTS5.
- Initial walker.
- File search.
- Incremental watcher.

### M3: productization

- Configuration.
- Logging.
- Autostart.
- Packaging.
- Performance tuning.
