#!/usr/bin/env bash
# Update weaver-genui to the latest version on your machine:
#
#   cd weaver_ui && ./update.sh
#
# It pulls the newest code, then reruns install.sh, which rebuilds the MCP
# server and window viewer, refreshes the skill and examples, and keeps the
# window style you picked. System packages are skipped, since the
# first install already set them up; pass --deps to redo them too. Any other
# option goes straight to install.sh (for example --style pixel).
set -euo pipefail

repo="$(cd "$(dirname "$0")" && pwd)"
cd "$repo"
say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }

skip=(--no-deps) pass=()
for arg in "$@"; do
  case "$arg" in
    --deps) skip=() ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) pass+=("$arg") ;;
  esac
done

if [ -d .git ]; then
  before="$(git rev-parse --short HEAD)"
  if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
    say "You have local changes; stashing them first (git stash pop brings them back)"
    git stash push -m "weaver-genui update.sh $(date +%F)" >/dev/null
  fi
  say "Pulling the latest weaver-genui"
  git pull --ff-only
  after="$(git rev-parse --short HEAD)"
  if [ "$before" = "$after" ]; then
    echo "    Already up to date ($after); reinstalling anyway."
  else
    echo "    $before -> $after:"
    git log --oneline --no-decorate "$before..$after" | sed 's/^/      /' | head -n 20
  fi
else
  say "Not a git checkout; reinstalling from the files here"
fi

exec "$repo/install.sh" ${skip[@]+"${skip[@]}"} ${pass[@]+"${pass[@]}"}
