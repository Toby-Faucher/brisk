#!/usr/bin/env bash
# Builds brisk-desktop-<version>-linux-x64.tar.gz: the official Electron build plus these few files.
# Usage: ./pack.sh [output folder]   (default ~/builds/brisk-desktop)
set -euo pipefail
cd "$(dirname "$0")"
out=${1:-$HOME/builds/brisk-desktop}
[ -x node_modules/electron/dist/electron ] || node node_modules/electron/install.js
version=$(node -p 'require("./package.json").version')
electron=$(cat node_modules/electron/dist/version)
[ "$electron" = "$(node -p 'require("./package.json").devDependencies.electron')" ] || {
  echo "node_modules has Electron $electron: run npm ci" >&2
  exit 1
}
name=brisk-desktop-$version
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir=$stage/$name
cp -r node_modules/electron/dist "$dir"
mv "$dir/electron" "$dir/brisk-desktop"
rm "$dir/resources/default_app.asar"
mkdir -p "$dir/resources/app/icons"
cp -r package.json src "$dir/resources/app/"
cp ../web/public/favicon.png "$dir/resources/app/icons/64.png"
cp ../web/public/favicon-192.png "$dir/resources/app/icons/192.png"
cp README.md install.sh uninstall.sh update.sh "$dir/"
chmod 755 "$dir/install.sh" "$dir/uninstall.sh" "$dir/update.sh"
mkdir -p "$out"
file=$name-linux-x64.tar.gz
tar -C "$stage" --owner=0 --group=0 -czf "$out/$file" "$name"
(cd "$out" && sha256sum "$file" | tee "$file.sha256")
echo "$out/$file"
