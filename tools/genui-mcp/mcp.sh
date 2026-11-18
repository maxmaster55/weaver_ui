#!/usr/bin/env bash
# Starts the weaver-genui MCP server. On NixOS the windows it opens load
# Wayland, xkbcommon and GL at runtime, so put them on the library path.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# Agent hosts may sanitize the MCP environment. Recover desktop session
# variables without evaluating shell text from the session manager.
runtime="/run/user/$(id -u)"
if [ -z "${XDG_RUNTIME_DIR:-}" ] && [ -d "$runtime" ]; then
  export XDG_RUNTIME_DIR="$runtime"
fi
if [ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ] && [ -S "$runtime/bus" ]; then
  export DBUS_SESSION_BUS_ADDRESS="unix:path=$runtime/bus"
fi
if command -v systemctl >/dev/null; then
  while IFS='=' read -r key value; do
    case "$key" in
      XDG_RUNTIME_DIR|WAYLAND_DISPLAY|DISPLAY|DBUS_SESSION_BUS_ADDRESS)
        if [ -z "${!key:-}" ] && [ -n "$value" ]; then
          export "$key=$value"
        fi ;;
    esac
  done < <(systemctl --user show-environment 2>/dev/null || true)
fi
libs=""
if command -v nix >/dev/null; then
  for p in wayland libxkbcommon libGL; do
    out=$(nix eval --raw "nixpkgs#$p.outPath" 2>/dev/null || true)
    [ -d "$out/lib" ] && libs="$libs:$out/lib"
  done
fi
[ -d /run/opengl-driver/lib ] && libs="$libs:/run/opengl-driver/lib"
export LD_LIBRARY_PATH="${libs#:}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
# Installed (install.sh puts the binaries next to this script) or built here.
bin="$here/weaver-genui-mcp"
[ -x "$bin" ] || bin="$here/target/release/weaver-genui-mcp"
exec "$bin" "$@"
