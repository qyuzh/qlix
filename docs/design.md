# Design

## 1. Architecture summary

The project uses a lightweight resident daemon plus a short-lived UI process:

```text
com.qyuzh.qlix.Launcher daemon
  Tokio runtime
    D-Bus Toggle/Show/Hide
    GlobalShortcuts portal
    File indexer
    Bounded filesystem watcher

          Toggle / Show
                |
                v
com.qyuzh.qlix.UI process (visible, then warm for a short grace period)
  GPUI main thread
    LauncherView
      InputState
      result list
      keyboard actions
  Tokio runtime
    AppRegistry
    SearchService
    LauncherService
```

The daemon never initializes GPUI or wgpu. Pressing the global shortcut causes
the daemon to either signal an existing UI process or spawn a new one. Hiding
the launcher removes its window and keeps the process warm for a short grace
period; once the period expires, the process releases GPU driver mappings, font
atlases, and renderer memory. Both processes are single-instance through
separate D-Bus names.

## 2. Module layout

```text
src/
  main.rs
  lib.rs
  app.rs
  runtime/
    cli.rs
    daemon.rs
    process.rs
    ui_process.rs
  domain/
    config.rs
    event.rs
    identity.rs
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
  ui/
    actions.rs
    launcher/
      mod.rs
      state.rs
```

`domain` contains no GPUI, Tokio, SQLite, or process types. `storage` contains
SQLite only. `platform/linux` contains XDG/desktop integration, icon lookup, and
detached process spawning. `runtime` owns process-mode wiring; `app.rs` owns
the UI process lifecycle.

## 3. Startup sequence

Daemon startup (`qlix --hidden`):

1. Load configuration and initialize tracing.
2. Build a four-worker Tokio runtime.
3. Acquire `com.qyuzh.qlix.Launcher` and start the D-Bus interface.
4. Open SQLite and reuse an existing persistent file index.
5. Start the GlobalShortcuts portal listener.
6. Start a bounded, exclusion-aware filesystem watcher.
7. Wait for Toggle/Show/Hide commands without starting GPUI.

UI startup (`qlix --ui`):

1. Acquire `com.qyuzh.qlix.UI` to reject duplicate UI processes.
2. Open SQLite and discover desktop applications.
3. Initialize GPUI, fonts, wgpu, and the single launcher window.
4. Remove the window when hidden or when a result is launched.
5. Exit after `ui_warm_timeout_secs` if no new Show/Toggle request arrives.

`qlix --toggle` first asks the daemon to toggle. If the daemon is absent, it
starts `qlix --hidden`, waits for its D-Bus name, and then sends the request.

## 4. UI model

`LauncherView` owns:

- `Entity<InputState>` for the search field.
- `LauncherState` with results, selection, expansion, search status, and query
  generation.
- `IndexStatus` for background indexing feedback.
- Subscriptions for input events.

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

The window is a normal undecorated GPUI window centered on the active display.
It must not rely on `wlr-layer-shell` because the primary target is GNOME.
GPUI's process-wide `App::hide` is not implemented on Linux, so hiding the
launcher closes its window. The UI process remains warm for 30 seconds by
default, making a quick second toggle immediate. If it is not reused within
that window, the process exits and releases GPU, font, and renderer memory.
The daemon remains alive throughout.

## 5. Search pipeline

```text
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
```

The GPUI main thread never runs application fuzzy matching, file-result
scoring, sorting, or deduplication. It only schedules and cancels search tasks,
receives completed events, and updates the view. SQLite work executes on the
`tokio-rusqlite` worker thread; all search stages run on the GPUI background
executor.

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
deduplicates by desktop ID, with user directories taking precedence.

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

Integration tests use temporary directories. GPUI UI tests are limited to
keyboard behavior and result selection. Manual smoke tests cover GNOME
Wayland, Chinese IME input, multi-monitor, HiDPI, and portal permission flow.

## 12. Milestones

### M0: technical spike

- GPUI window.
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
