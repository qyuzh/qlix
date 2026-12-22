# Qlix

A keyboard-first application and file launcher for Ubuntu 26.04.

![Qlix demo](docs/assets/qlix-demo.gif)


## Status

Early implementation. The default build uses the lightweight CPU-rendered
**CPUI** backend in a single resident process: D-Bus, global shortcuts, file
indexing, the filesystem watcher, and the CPUI event loop all live together.
When hidden, CPUI closes its window and releases the software framebuffer while
the resident process stays alive for instant reopening.

The optional **GPUI Kit** backend remains available through the `ui-gpui`
feature. It uses the split daemon + short-lived UI process architecture with a
30-second warm grace period and releases GPU resources when the UI exits. Both
backends reuse XDG desktop discovery, fuzzy search, SQLite indexing, launch
support, and the same global-shortcut and single-instance integration.

## Documentation

- [Requirements](docs/requirements.md)
- [Design](docs/design.md)
- [Implementation status](docs/implementation-status.md)
- [Agent instructions](AGENTS.md)

## Development

```bash
cargo run
```

`cargo run` builds and runs the default CPUI backend. Build the optional GPUI
backend with:

```bash
cargo run --no-default-features --features ui-gpui
```

Preview the fixed-size README demo window:

```bash
cargo run --example demo
```

The default CPUI build runs the resident launcher in one process; the optional
GPUI build starts a separate UI process on demand. Use `--toggle` to show or
hide the launcher. Use `--rebuild-index` when starting the daemon to discard
the cached file index and scan the configured roots again.

Install a development build, desktop entry, and autostart entry for the chosen
UI backend:

```bash
./scripts/install-dev.sh --ui cpui   # default
./scripts/install-dev.sh --ui gpui
```

The script builds with only the selected Cargo feature (`ui-cpui` or
`ui-gpui`), installs the resulting binary as `qlix`, and restarts a running
Qlix daemon so the next toggle uses the newly installed backend.

The XDG GlobalShortcuts portal requires a stable application ID. If the portal
rejects the shortcut, bind `qlix --toggle` in GNOME keyboard
settings.
