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
git add -A
git -c user.name="$name" -c user.email="$email" commit -qm "Page built from $source"
git push -q -f "$url" gh-pages
rm -rf .git
