# Qlix

A keyboard-first application and file launcher for Ubuntu 26.04.

![Qlix demo](docs/assets/qlix-demo.gif)


## Status

Early implementation. The first milestone provides a GPUI Kit window, XDG
desktop application discovery, fuzzy application search, launch support, and
the Linux integration seams for global shortcuts and single-instance toggling.
It also includes searchable logout, restart, and power-off actions.

The resident daemon does not keep GPUI or GPU resources loaded. Pressing the
hotkey starts a short-lived UI process. After hiding, it stays warm for 30
seconds so a quick reopen is immediate, then exits and releases GPU resources.

## Documentation

- [Requirements](docs/requirements.md)
- [Design](docs/design.md)
- [Implementation status](docs/implementation-status.md)
- [Agent instructions](AGENTS.md)

## Development

```bash
cargo run
```

Preview the fixed-size README demo window:

```bash
cargo run --example demo
```

The application runs a lightweight resident daemon and starts the GPUI UI on
demand. Use `--toggle` to show or hide the launcher. Use `--rebuild-index` when
starting the daemon to discard the cached file index and scan the configured
roots again.

Install a development build, desktop entry, and autostart entry:

```bash
./scripts/install-dev.sh
```

The XDG GlobalShortcuts portal requires a stable application ID. If the portal
rejects the shortcut, bind `qlix --toggle` in GNOME keyboard
settings.
