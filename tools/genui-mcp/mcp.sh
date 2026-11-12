#!/usr/bin/env bash
# Starts the weaver-genui MCP server. On NixOS the windows it opens load
# Wayland, xkbcommon and GL at runtime, so put them on the library path.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
libs=""
if command -v nix >/dev/null; then
  for p in wayland libxkbcommon libGL; do
    out=$(nix eval --raw "nixpkgs#$p.outPath" 2>/dev/null || true)
    [ -d "$out/lib" ] && libs="$libs:$out/lib"
  done
fi
[ -d /run/opengl-driver/lib ] && libs="$libs:/run/opengl-driver/lib"
export LD_LIBRARY_PATH="${libs#:}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$here/target/release/weaver-genui-mcp" "$@"
