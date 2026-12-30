#!/usr/bin/env bash
# Builds the optimised app and archives it under releases/<branch>/, where
# <branch> is the current git branch with unsafe characters replaced by '-'
# (e.g. feature/http-backend -> releases/feature-http-backend/). Rebuilding a
# branch replaces that branch's folder, so there is one build per branch.
#
# Usage (from the repository root):
#   ./scripts/release.sh
#
# Tuned for this machine by default (target-cpu=native). Override with:
#   RUSTFLAGS="-C target-cpu=x86-64-v3" ./scripts/release.sh

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

branch="$(git rev-parse --abbrev-ref HEAD)"
if [ -z "$branch" ] || [ "$branch" = "HEAD" ]; then
  echo "could not determine the current git branch" >&2
  exit 1
fi
# Keep the branch name safe as a folder name: lowercase, letters, digits, hyphens.
folder="$(printf '%s' "$branch" | tr '[:upper:]' '[:lower:]' | sed -E 's/[^a-z0-9]+/-/g; s/^-+//; s/-+$//')"
if [ -z "$folder" ]; then
  echo "branch name '$branch' has no usable characters for a folder name" >&2
  exit 1
fi

# Default to a CPU-native release when RUSTFLAGS is not already set.
export RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native}"

cargo build --release -p app

exe="$root/target/release/devspace"
if [ ! -f "$exe" ]; then
  echo "missing $exe" >&2
  exit 1
fi

dir="$root/releases/$folder"
rm -rf "$dir"
mkdir -p "$dir"
cp "$exe" "$dir/"

commit="$(git rev-parse --short HEAD)"
dirty=""
if [ -n "$(git status --porcelain)" ]; then
  dirty=" (uncommitted changes)"
fi
printf 'devspace build %s\nbranch %s\ncommit %s%s\n' "$folder" "$branch" "$commit" "$dirty" > "$dir/BUILD.txt"

echo "Release saved to $dir"
