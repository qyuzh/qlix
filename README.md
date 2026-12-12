# Qlix

A keyboard-first application and file launcher for Ubuntu 26.04.

![Qlix demo](docs/assets/qlix-demo.gif)


## Status

Early implementation. The first milestone provides a GPUI Kit window, XDG
desktop application discovery, fuzzy application search, launch support, and
the Linux integration seams for global shortcuts and single-instance toggling.
It also includes searchable logout, restart, and power-off actions.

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

The application is intended to run as a resident launcher. Use `--toggle` to
ask an existing instance to show or hide itself. Use `--rebuild-index` to
discard the cached file index and scan the configured roots again.

Install a development build, desktop entry, and autostart entry:

```bash
./scripts/install-dev.sh
```

The XDG GlobalShortcuts portal requires a stable application ID. If the portal
rejects the shortcut, bind `qlix --toggle` in GNOME keyboard
settings.
