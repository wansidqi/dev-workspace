#!/usr/bin/env bash
# Builds the optimised app and archives it under
# releases/<yyyy-MM-dd>_<HHmmss>_<name>/ so a new release never overwrites an
# older one and the folders sort by build time. <name> is a short feature name
# (kebab-case), e.g. releases/2026-11-22_153045_github-markdown/. Without a name
# the folder is just <yyyy-MM-dd>_<HHmmss>. If that folder already exists (the
# same second), -2, -3 ... is appended.
#
# Usage (from the repository root):
#   ./scripts/release.sh github-markdown
#   ./scripts/release.sh                  # no feature name
#
# Tuned for this machine by default (target-cpu=native). Override with:
#   RUSTFLAGS="-C target-cpu=x86-64-v3" ./scripts/release.sh

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

name_arg="${1:-}"
# Keep the feature name safe as a folder name: lowercase, letters, digits, hyphens.
feature="$(printf '%s' "$name_arg" | tr '[:upper:]' '[:lower:]' | sed -E 's/[^a-z0-9]+/-/g; s/^-+//; s/-+$//')"
stamp="$(date +%Y-%m-%d_%H%M%S)"
if [ -n "$feature" ]; then
  base="${stamp}_${feature}"
else
  base="$stamp"
fi

name="$base"
n=2
while [ -e "$root/releases/$name" ]; do
  name="${base}-$n"
  n=$((n + 1))
done
dir="$root/releases/$name"
mkdir -p "$dir"

# Default to a CPU-native release when RUSTFLAGS is not already set.
export RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native}"

cargo build --release -p app

exe="$root/target/release/devspace"
if [ ! -f "$exe" ]; then
  echo "missing $exe" >&2
  exit 1
fi

cp "$exe" "$dir/"

commit="$(git rev-parse --short HEAD)"
dirty=""
if [ -n "$(git status --porcelain)" ]; then
  dirty=" (uncommitted changes)"
fi
printf 'devspace build %s\ncommit %s%s\n' "$name" "$commit" "$dirty" > "$dir/BUILD.txt"

echo "Release saved to $dir"
