#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
APPLICATIONS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/autostart"

cargo build --manifest-path "${ROOT_DIR}/Cargo.toml" --release
mkdir -p "${BIN_DIR}" "${APPLICATIONS_DIR}" "${AUTOSTART_DIR}"
install -m 0755 "${ROOT_DIR}/target/release/qlix" "${BIN_DIR}/qlix"
cat > "${APPLICATIONS_DIR}/com.qyuzh.qlix.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Qlix
Comment=Search and launch applications and files
Exec="${BIN_DIR}/qlix" --hidden
Icon=system-search
Terminal=false
Categories=Utility;
StartupNotify=false
StartupWMClass=com.qyuzh.qlix
DESKTOP
chmod 0644 "${APPLICATIONS_DIR}/com.qyuzh.qlix.desktop"

cat > "${AUTOSTART_DIR}/com.qyuzh.qlix.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Qlix
Comment=Start the resident Qlix
Exec="${BIN_DIR}/qlix" --hidden
Terminal=false
X-GNOME-Autostart-enabled=true
DESKTOP
chmod 0644 "${AUTOSTART_DIR}/com.qyuzh.qlix.desktop"

printf 'Installed %s\n' "${BIN_DIR}/qlix"
printf 'Desktop entry: %s\n' "${APPLICATIONS_DIR}/com.qyuzh.qlix.desktop"
printf 'Autostart: %s\n' "${AUTOSTART_DIR}/com.qyuzh.qlix.desktop"
printf '\nIf the global shortcut portal is unavailable, bind this command in GNOME settings:\n  qlix --toggle\n'
