#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
APPLICATIONS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/autostart"

UI_BACKEND="cpui"

usage() {
    cat <<'USAGE'
Usage: ./scripts/install-dev.sh [--ui cpui|gpui]

Options:
  --ui cpui    Build and install the CPU-rendered CPUI backend (default)
  --ui gpui    Build and install the GPUI Kit backend
  -h, --help   Show this help
USAGE
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --ui)
            if [[ $# -lt 2 ]]; then
                echo "error: --ui requires 'gpui' or 'cpui'" >&2
                usage >&2
                exit 2
            fi
            UI_BACKEND="$2"
            shift 2
            ;;
        --ui=*)
            UI_BACKEND="${1#*=}"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

case "${UI_BACKEND}" in
    gpui)
        UI_FEATURE="ui-gpui"
        ;;
    cpui)
        UI_FEATURE="ui-cpui"
        ;;
    *)
        echo "error: unsupported UI backend '${UI_BACKEND}' (expected 'gpui' or 'cpui')" >&2
        usage >&2
        exit 2
        ;;
esac

INSTALLED_BIN="${BIN_DIR}/qlix"
INSTALLED_PATTERN="^${INSTALLED_BIN}( |$)"
WAS_RUNNING=0
if pgrep -f "${INSTALLED_PATTERN}" >/dev/null 2>&1; then
    WAS_RUNNING=1
fi

cargo build \
    --manifest-path "${ROOT_DIR}/Cargo.toml" \
    --release \
    --no-default-features \
    --features "${UI_FEATURE}" \
    --bin qlix

mkdir -p "${BIN_DIR}" "${APPLICATIONS_DIR}" "${AUTOSTART_DIR}"
install -m 0755 "${ROOT_DIR}/target/release/qlix" "${INSTALLED_BIN}"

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

if [[ "${WAS_RUNNING}" -eq 1 ]]; then
    pkill -f "${INSTALLED_PATTERN}" 2>/dev/null || true
    for _ in $(seq 1 50); do
        if ! pgrep -f "${INSTALLED_PATTERN}" >/dev/null 2>&1; then
            break
        fi
        sleep 0.1
    done
    sleep 0.2
    nohup "${INSTALLED_BIN}" --hidden >/dev/null 2>&1 &
    disown || true
fi

printf 'Installed %s (UI backend: %s, feature: %s)\n' "${INSTALLED_BIN}" "${UI_BACKEND}" "${UI_FEATURE}"
printf 'Desktop entry: %s\n' "${APPLICATIONS_DIR}/com.qyuzh.qlix.desktop"
printf 'Autostart: %s\n' "${AUTOSTART_DIR}/com.qyuzh.qlix.desktop"
if [[ "${WAS_RUNNING}" -eq 1 ]]; then
    printf 'Restarted the running Qlix daemon with the new build.\n'
fi
printf '\nIf the global shortcut portal is unavailable, bind this command in GNOME settings:\n  qlix --toggle\n'
