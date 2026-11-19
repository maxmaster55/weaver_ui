#!/usr/bin/env bash
# Install weaver-genui's agent windows on any Linux desktop, in one go:
#
#   git clone https://github.com/maxmaster55/weaver_ui && cd weaver_ui && ./install.sh
#
# It installs the system libraries the windows need (apt, dnf, pacman,
# zypper; NixOS builds in `nix develop`), Rust through rustup if cargo is
# missing or too old, builds the MCP server and window viewer, installs the
# fonts, registers the server with every agent it finds (Claude Code,
# Codex, opencode, Antigravity) and installs the agent skill.
#
# Options:
#   --style rune|pixel|system  window look (default: the one you picked before,
#                          else rune, after anomalyco/rune;
#                          pixel is pixel art; system follows Noctalia)
#   --no-deps              skip system packages
#   --no-fonts             skip the fonts (Inter, Geist Mono, pixel fonts)
#   --no-agents            skip registering with agents and the skill
#   --uninstall            remove everything this script installed
#
# Everything goes under your home directory; only system packages use sudo.
set -euo pipefail

repo="$(cd "$(dirname "$0")" && pwd)"
prefix="${XDG_DATA_HOME:-$HOME/.local/share}/weaver-genui"
config="${XDG_CONFIG_HOME:-$HOME/.config}/weaver-genui"
fonts_dir="${XDG_DATA_HOME:-$HOME/.local/share}/fonts/weaver-genui"
style= deps=1 fonts=1 agents=1 uninstall=0
min_rust="1.85"

while [ $# -gt 0 ]; do
  case "$1" in
    --style) style="${2:?--style needs pixel, rune or system}"; shift ;;
    --no-deps) deps=0 ;;
    --no-fonts) fonts=0 ;;
    --no-agents) agents=0 ;;
    --uninstall) uninstall=1 ;;
    -h|--help) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done
# Keep the look picked earlier unless --style says otherwise.
[ -n "$style" ] || style="$(head -n1 "$config/style" 2>/dev/null || true)"
[ -n "$style" ] || style=rune
case "$style" in pixel|rune|system) ;; *) echo "--style must be pixel, rune or system" >&2; exit 2 ;; esac

say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }
sudo_() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

skill_dirs() {
  echo "$HOME/.claude/skills"
  [ -d "$HOME/.codex" ] && echo "$HOME/.codex/skills"
  [ -d "${XDG_CONFIG_HOME:-$HOME/.config}/opencode" ] && echo "${XDG_CONFIG_HOME:-$HOME/.config}/opencode/skills"
  return 0
}

if [ "$uninstall" = 1 ]; then
  say "Removing weaver-genui"
  have claude && claude mcp remove -s user weaver-genui >/dev/null 2>&1 || true
  have agy && agy mcp remove weaver-genui >/dev/null 2>&1 || true
  for d in $(skill_dirs); do rm -rf "$d/weaver-genui"; done
  rm -rf "$prefix" "$fonts_dir" "$config"
  have fc-cache && fc-cache -f >/dev/null 2>&1 || true
  say "Done. Codex and opencode entries (if any) are left in their config files:"
  echo "    ~/.codex/config.toml [mcp_servers.weaver-genui], opencode.json mcp.weaver-genui"
  exit 0
fi

# 1. System libraries: windows draw with OpenGL on Wayland or X11.
nixos=0
[ -e /etc/NIXOS ] && nixos=1
if [ "$deps" = 1 ] && [ "$nixos" = 0 ]; then
  say "Installing system libraries"
  if have apt-get; then
    sudo_ apt-get update -qq
    sudo_ apt-get install -y -qq build-essential pkg-config git curl fontconfig \
      libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libgl1-mesa-dev libegl1 \
      libx11-dev libxcursor-dev libxrandr-dev libxi-dev
  elif have dnf; then
    sudo_ dnf install -y -q gcc pkgconf-pkg-config git curl fontconfig \
      libxkbcommon-devel libxkbcommon-x11 wayland-devel mesa-libGL-devel mesa-libEGL \
      libX11-devel libXcursor-devel libXrandr-devel libXi-devel
  elif have pacman; then
    sudo_ pacman -S --needed --noconfirm base-devel pkgconf git curl fontconfig \
      libxkbcommon libxkbcommon-x11 wayland mesa libx11 libxcursor libxrandr libxi
  elif have zypper; then
    sudo_ zypper --non-interactive install gcc pkg-config git curl fontconfig \
      libxkbcommon-devel libxkbcommon-x11-0 wayland-devel Mesa-libGL-devel Mesa-libEGL1 \
      libX11-devel libXcursor-devel libXrandr-devel libXi-devel
  else
    say "Unknown package manager: install a C toolchain, pkg-config, fontconfig,"
    echo "    libxkbcommon, wayland and OpenGL (Mesa) yourself, then rerun with --no-deps."
  fi
fi

# 2. Rust (rustup when cargo is missing or older than $min_rust).
if [ "$nixos" = 0 ]; then
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
  rust_ok=0
  if have cargo; then
    v="$(cargo --version | awk '{print $2}')"
    [ "$(printf '%s\n%s\n' "$min_rust" "$v" | sort -V | head -1)" = "$min_rust" ] && rust_ok=1
  fi
  if [ "$rust_ok" = 0 ]; then
    say "Installing Rust with rustup"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    . "$HOME/.cargo/env"
  fi
fi

# 3. Build the MCP server and the window viewer.
say "Building the MCP server and window viewer (a few minutes the first time)"
cd "$repo/tools/genui-mcp"
if [ "$nixos" = 1 ] && [ -f "$repo/flake.nix" ]; then
  nix develop "$repo" -c cargo build --release --locked
elif [ "$nixos" = 1 ]; then
  nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#pkg-config nixpkgs#gcc -c cargo build --release --locked
else
  cargo build --release --locked
fi
mkdir -p "$prefix"
install -m 755 target/release/weaver-genui-mcp target/release/weaver-genui target/release/weaver-genui-view mcp.sh "$prefix/"
cp -r examples "$prefix/"
cp -r "$repo/examples/lessons" "$prefix/examples/"

# 4. Fonts (all OFL): Inter and Geist Mono for the Rune look, from the Rune
#    repo; the pixel faces from Google Fonts via the Glowgrid repo.
if [ "$fonts" = 1 ]; then
  say "Installing the fonts"
  mkdir -p "$fonts_dir"
  rune="https://raw.githubusercontent.com/anomalyco/rune/dev"
  glow="https://raw.githubusercontent.com/maxmaster55/pixal_design_system/main/fonts"
  for url in "$rune/crates/rune/assets/Inter-Regular.ttf" "$rune/crates/rune/assets/Inter-Medium.ttf" \
             "$rune/crates/rune/assets/Inter-SemiBold.ttf" "$rune/www/public/fonts/geist-mono.ttf" \
             "$glow/PixelifySans/PixelifySans-Regular.ttf" "$glow/PixelifySans/PixelifySans-Bold.ttf" \
             "$glow/Silkscreen/Silkscreen-Regular.ttf" "$glow/VT323/VT323-Regular.ttf" \
             "$glow/IBMPlexSans/IBMPlexSans-Regular.ttf" "$glow/IBMPlexSans/IBMPlexSans-SemiBold.ttf"; do
    f="$fonts_dir/$(basename "$url")"
    [ -f "$f" ] || curl -fsSL "$url" -o "$f" \
      || echo "    could not download $(basename "$url") (windows fall back to system fonts)"
  done
  have fc-cache && fc-cache -f "$fonts_dir" >/dev/null 2>&1 || true
fi

# 5. The window style.
mkdir -p "$config"
echo "$style" > "$config/style"

# 6. Register with agents and install the skill.
server="$prefix/mcp.sh"
if [ "$agents" = 1 ]; then
  say "Registering the MCP server with your agents"
  if have claude; then
    claude mcp remove -s user weaver-genui >/dev/null 2>&1 || true
    claude mcp add -s user weaver-genui -- "$server" && echo "    Claude Code: done (run /mcp to check)"
  fi
  if have agy; then
    agy mcp remove weaver-genui >/dev/null 2>&1 || true
    agy mcp add weaver-genui "$server" && echo "    Antigravity: done"
  fi
  if [ -d "$HOME/.codex" ] || have codex; then
    mkdir -p "$HOME/.codex"
    toml="$HOME/.codex/config.toml"
    touch "$toml"
    if ! grep -q '^\[mcp_servers\.weaver-genui\]' "$toml"; then
      printf '\n[mcp_servers.weaver-genui]\ncommand = "%s"\n' "$server" >> "$toml"
    fi
    echo "    Codex: done ($toml)"
  fi
  oc="${XDG_CONFIG_HOME:-$HOME/.config}/opencode/opencode.json"
  if [ -d "$(dirname "$oc")" ] || have opencode; then
    mkdir -p "$(dirname "$oc")"
    python3 - "$oc" "$server" <<'PY' && echo "    opencode: done ($oc)"
import json, os, sys
path, server = sys.argv[1], sys.argv[2]
cfg = json.load(open(path)) if os.path.exists(path) and os.path.getsize(path) else {}
cfg.setdefault("$schema", "https://opencode.ai/config.json")
cfg.setdefault("mcp", {})["weaver-genui"] = {"type": "local", "command": [server], "enabled": True}
json.dump(cfg, open(path, "w"), indent=2)
PY
  fi
  for d in $(skill_dirs); do
    mkdir -p "$d"
    rm -rf "$d/weaver-genui"
    cp -r "$repo/tools/genui-mcp/skill/weaver-genui" "$d/"
  done
  echo "    Skill: installed for $(skill_dirs | tr '\n' ' ')"
fi

say "Installed. Try it:"
echo "    python3 $prefix/examples/demo.py      # opens four example windows"
echo "    echo pixel > $config/style             # pixel-art look instead"
echo "    echo system > $config/style            # follow your desktop theme instead"
