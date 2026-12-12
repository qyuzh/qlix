#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
APPLICATIONS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/autostart"

cargo build --manifest-path "${ROOT_DIR}/Cargo.toml" --release
mkdir -p "${BIN_DIR}" "${APPLICATIONS_DIR}" "${AUTOSTART_DIR}"
install -m 0755 "${ROOT_DIR}/target/release/ubuntu-launcher" "${BIN_DIR}/ubuntu-launcher"
cat > "${APPLICATIONS_DIR}/io.github.ubuntu_launcher.Launcher.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Ubuntu Launcher
Comment=Search and launch applications and files
Exec="${BIN_DIR}/ubuntu-launcher" --hidden
Icon=system-search
Terminal=false
Categories=Utility;
StartupNotify=false
StartupWMClass=io.github.ubuntu_launcher.Launcher
DESKTOP
chmod 0644 "${APPLICATIONS_DIR}/io.github.ubuntu_launcher.Launcher.desktop"

cat > "${AUTOSTART_DIR}/io.github.ubuntu_launcher.Launcher.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Ubuntu Launcher
Comment=Start the resident Ubuntu launcher
Exec="${BIN_DIR}/ubuntu-launcher" --hidden
Terminal=false
X-GNOME-Autostart-enabled=true
DESKTOP
chmod 0644 "${AUTOSTART_DIR}/io.github.ubuntu_launcher.Launcher.desktop"

printf 'Installed %s\n' "${BIN_DIR}/ubuntu-launcher"
printf 'Desktop entry: %s\n' "${APPLICATIONS_DIR}/io.github.ubuntu_launcher.Launcher.desktop"
printf 'Autostart: %s\n' "${AUTOSTART_DIR}/io.github.ubuntu_launcher.Launcher.desktop"
printf '\nIf the global shortcut portal is unavailable, bind this command in GNOME settings:\n  ubuntu-launcher --toggle\n'
