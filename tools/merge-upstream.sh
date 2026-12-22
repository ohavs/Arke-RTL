#!/usr/bin/env bash
# Merges a release of upstream (a tag that is already fetched) into this fork's branch:
#   tools/merge-upstream.sh v0.15.0
# The files both sides always change are merged by what they hold; any other conflict is left in
# the working tree, named, and the script fails.
set -euo pipefail
tag=$1
cd "$(git rev-parse --show-toplevel)"

python=python3
command -v python3 > /dev/null || python=python
attributes=$(mktemp)
driver=$(mktemp)
trap 'rm -f "$attributes" "$driver"' EXIT
cp tools/merge-locale.py "$driver"
cat > "$attributes" <<'ATTRIBUTES'
crates/*/locales/*.yml merge=hebrew
third_party/README.md merge=union
ATTRIBUTES

if ! git -c core.attributesFile="$attributes" \
  -c merge.hebrew.driver="$python '$driver' %O %A %B" \
  merge --no-commit --no-ff "$tag"; then
  # Cargo writes the lock file again from the merged manifests, starting from upstream's.
  if git diff --name-only --diff-filter=U | grep -qx Cargo.lock; then
    git checkout --theirs Cargo.lock
    git add Cargo.lock
  fi
fi

files=$(git diff --name-only --diff-filter=U | tr '\n' ' ')
if [ -n "$files" ]; then
  echo "::error title=Merge conflict with $tag::$files"
  exit 1
fi
cargo metadata --format-version 1 > /dev/null
git add Cargo.lock
git commit --no-edit --quiet
