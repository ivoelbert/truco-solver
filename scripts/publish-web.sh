#!/bin/sh
# Replaces the published page (branch gh-pages) with dist/.
set -eu
cd "$(dirname "$0")/.."
[ -f dist/data/equity.bin ] || { echo "run scripts/build-web.sh first"; exit 1; }
url=$(git remote get-url origin)
name=$(git config user.name) email=$(git config user.email)
source=$(git rev-parse --short HEAD)
cd dist
rm -rf .git
git init -q -b gh-pages
save() { git -c user.name="$name" -c user.email="$email" commit -qm "$1"; }
# GitHub refuses very large uploads, so send the data in parts to a side branch first.
ls data | split -l 50 - .git/part-
for part in .git/part-*; do
  sed 's|^|data/|' "$part" | git add --pathspec-from-file=-
  save "Data"
  git push -q -f "$url" HEAD:gh-pages-upload
done
git add -A
save "Page built from $source"
git push -q -f "$url" HEAD:gh-pages
git push -q "$url" --delete gh-pages-upload
rm -rf .git
