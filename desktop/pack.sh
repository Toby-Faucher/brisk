#!/usr/bin/env bash
# Builds brisk-trial-<version>-linux-x64.tar.gz: the official Electron build plus these few files.
# Usage: ./pack.sh [output folder]   (default ~/builds/brisk-electron-trial)
set -euo pipefail
cd "$(dirname "$0")"
out=${1:-$HOME/builds/brisk-electron-trial}
[ -x node_modules/electron/dist/electron ] || node node_modules/electron/install.js
version=$(node -p 'require("./package.json").version')
electron=$(cat node_modules/electron/dist/version)
[ "$electron" = "$(node -p 'require("./package.json").devDependencies.electron')" ] || {
  echo "node_modules has Electron $electron: run npm ci" >&2
  exit 1
}
name=brisk-trial-$version
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir=$stage/$name
cp -r node_modules/electron/dist "$dir"
mv "$dir/electron" "$dir/brisk-trial"
rm "$dir/resources/default_app.asar"
mkdir "$dir/resources/app"
cp -r package.json src "$dir/resources/app/"
cp README.md "$dir/README.md"
node src/bookmarklet.js >"$dir/chrome-bookmarklet.txt"
cat >"$dir/measure-chrome.sh" <<'RUN'
#!/bin/sh
# Uses the bundled Electron as Node, so nothing else needs installing.
here=$(dirname "$(readlink -f "$0")")
ELECTRON_RUN_AS_NODE=1 exec "$here/brisk-trial" "$here/resources/app/src/measure-chrome.js" "$@"
RUN
chmod +x "$dir/measure-chrome.sh"
mkdir -p "$out"
file=$name-linux-x64.tar.gz
tar -C "$stage" --owner=0 --group=0 -czf "$out/$file" "$name"
(cd "$out" && sha256sum "$file" | tee "$file.sha256")
echo "$out/$file"
