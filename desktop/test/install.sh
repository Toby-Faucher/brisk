#!/usr/bin/env bash
# Install, update and uninstall in an empty home folder. No display needed.
# Usage: test/install.sh brisk-desktop-<version>-linux-x64.tar.gz   (made by pack.sh)
# Uses desktop-file-validate when it is on PATH.
set -euo pipefail
tarball=$(readlink -f "$1")
work=$(mktemp -d)
pids=()
# shellcheck disable=SC2329 # the trap calls it
cleanup() {
  [ ${#pids[@]} = 0 ] || kill "${pids[@]}" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
export HOME=$work/home
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
mkdir -p "$HOME"
failed=0
check() { # check "name" command...
  local name=$1
  shift
  if "$@" >/dev/null 2>&1; then echo "PASS  $name"; else
    echo "FAIL  $name"
    failed=$((failed + 1))
  fi
}
app=$HOME/.local/opt/brisk-desktop
entry=$HOME/.local/share/applications/brisk-desktop.desktop
version() { sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$app/resources/app/package.json"; }
# shellcheck disable=SC2329 # called through check
has() { grep -qF -- "$2" <<<"$1"; }

mkdir -p "$work/unpacked"
tar -xzf "$tarball" -C "$work/unpacked"
unpacked=$(echo "$work"/unpacked/brisk-desktop-*)
old=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$unpacked/resources/app/package.json")

# What the trial left, and hostd's own folders, which must stay as they are.
mkdir -p "$HOME/.config/brisk-trial/Local Storage" "$HOME/.config/brisk-trial/Cache" "$HOME/.config/brisk" "$HOME/.local/share/brisk"
echo '{"server":"https://box.example"}' >"$HOME/.config/brisk-trial/config.json"
echo settings >"$HOME/.config/brisk-trial/Local Storage/leveldb"
ln -s nowhere "$HOME/.config/brisk-trial/SingletonLock"
echo hostd >"$HOME/.config/brisk/secret"

check "install" sh "$unpacked/install.sh"
check "the command is in ~/.local/bin" test -x "$HOME/.local/bin/brisk-desktop"
check "the update command is beside it" test -x "$HOME/.local/bin/brisk-desktop-update"
check "launcher entry" test -f "$entry"
check "icons" test -f "$HOME/.local/share/icons/hicolor/192x192/apps/brisk-desktop.png" -a -f "$HOME/.local/share/icons/hicolor/64x64/apps/brisk-desktop.png"
check "the entry points at the installed app" grep -qxF "Exec=\"$app/brisk-desktop\"" "$entry"
check "window class and icon names match" grep -qxF StartupWMClass=brisk-desktop "$entry"
if command -v desktop-file-validate >/dev/null; then
  check "desktop-file-validate is silent" test -z "$(desktop-file-validate "$entry" 2>&1)"
else
  echo "SKIPPED  desktop-file-validate is not installed"
fi
check "the trial's server address came along" grep -q box.example "$HOME/.config/brisk-desktop/config.json"
check "and the page's settings" test -f "$HOME/.config/brisk-desktop/Local Storage/leveldb"
check "but not its lock or caches" test ! -e "$HOME/.config/brisk-desktop/SingletonLock" -a ! -L "$HOME/.config/brisk-desktop/SingletonLock" -a ! -e "$HOME/.config/brisk-desktop/Cache"

echo '{"server":"https://mine.example"}' >"$HOME/.config/brisk-desktop/config.json"
check "installing again" sh "$unpacked/install.sh"
check "keeps the settings" grep -q mine.example "$HOME/.config/brisk-desktop/config.json"
check "leaves no half copies" test ! -e "$app.new" -a ! -e "$app.old"
# shellcheck disable=SC2016 # expanded by the inner shell
check "refuses to run from the installed copy" bash -c '! sh "$1/install.sh"' _ "$app"

# A process from the installed app stands in for the app being open.
ELECTRON_RUN_AS_NODE=1 "$app/brisk-desktop" -e 'setTimeout(() => {}, 60000)' &
running=$!
pids+=("$running")
sleep 1
out=$(sh "$unpacked/install.sh" 2>&1 || true)
check "refuses while Brisk is open" has "$out" "Close Brisk first"
out=$(sh "$app/uninstall.sh" 2>&1 || true)
check "uninstall refuses too" has "$out" "Close Brisk first"
check "and nothing was removed" test -x "$app/brisk-desktop"
kill "$running"
wait "$running" 2>/dev/null || true

# A newer build, as a release would carry it.
make_release() { # make_release version folder
  local v=$1 out=$2 name=brisk-desktop-$1
  mkdir -p "$out" "$work/stage"
  cp -r "$unpacked" "$work/stage/$name"
  sed -i "s/\"version\": *\"[^\"]*\"/\"version\": \"$v\"/" "$work/stage/$name/resources/app/package.json"
  tar -C "$work/stage" -czf "$out/$name-linux-x64.tar.gz" "$name"
  (cd "$out" && sha256sum "$name-linux-x64.tar.gz" >"$name-linux-x64.tar.gz.sha256")
  rm -rf "$work/stage"
}
make_release 9.0.0 "$work/file"
file=$work/file/brisk-desktop-9.0.0-linux-x64.tar.gz
echo "0000000000000000000000000000000000000000000000000000000000000000  x" >"$file.sha256.bad"
cp "$file.sha256" "$file.sha256.good"
cp "$file.sha256.bad" "$file.sha256"
out=$("$HOME/.local/bin/brisk-desktop-update" "$file" 2>&1 || true)
check "update from a file with a wrong SHA256 is refused" has "$out" "does not match"
check "and changes nothing" test "$(version)" = "$old"
rm "$file.sha256"
out=$("$HOME/.local/bin/brisk-desktop-update" "$file" 2>&1 || true)
check "a file without its .sha256 is refused" has "$out" "beside it"
cp "$file.sha256.good" "$file.sha256"
check "update from a file" "$HOME/.local/bin/brisk-desktop-update" "$file"
check "installs the newer version" test "$(version)" = 9.0.0

# The GitHub path, against a stand-in for the releases API.
make_release 10.0.0 "$work/www"
cat >"$work/serve.js" <<'JS'
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const dir = process.argv[2];
const base = 'http://127.0.0.1:18488';
const asset = (name) => ({ name, browser_download_url: `${base}/${name}` });
const release = (v, extra) => ({ tag_name: `desktop-v${v}`, assets: [asset(`brisk-desktop-${v}-linux-x64.tar.gz`), asset(`brisk-desktop-${v}-linux-x64.tar.gz.sha256`)], ...extra });
http
  .createServer((q, res) => {
    if (q.url === '/releases') return res.end(JSON.stringify([release('10.0.0'), release('11.0.0', { draft: true }), { tag_name: 'v12.0.0', assets: [] }]));
    if (q.url === '/none') return res.end('[]');
    const f = path.join(dir, path.basename(q.url));
    if (!fs.existsSync(f)) return res.writeHead(404).end();
    res.end(fs.readFileSync(f));
  })
  .listen(18488, '127.0.0.1');
JS
ELECTRON_RUN_AS_NODE=1 "$unpacked/brisk-desktop" "$work/serve.js" "$work/www" &
pids+=("$!")
sleep 1
sums=$work/www/brisk-desktop-10.0.0-linux-x64.tar.gz.sha256
cp "$sums" "$sums.good"
cp "$file.sha256.bad" "$sums"
out=$(BRISK_UPDATE_API=http://127.0.0.1:18488/releases "$HOME/.local/bin/brisk-desktop-update" 2>&1 || true)
check "a release whose SHA256 does not match is refused" has "$out" "does not match"
check "and changes nothing" test "$(version)" = 9.0.0
cp "$sums.good" "$sums"
check "update from the newest release" env BRISK_UPDATE_API=http://127.0.0.1:18488/releases "$HOME/.local/bin/brisk-desktop-update"
check "installs it, skipping drafts and other tags" test "$(version)" = 10.0.0
out=$(BRISK_UPDATE_API=http://127.0.0.1:18488/releases "$HOME/.local/bin/brisk-desktop-update" 2>&1)
check "then says it is up to date" has "$out" "up to date"
out=$(BRISK_UPDATE_API=http://127.0.0.1:18488/none "$HOME/.local/bin/brisk-desktop-update" 2>&1)
check "says so when nothing is published" has "$out" "No desktop release"
out=$(BRISK_UPDATE_API=http://example.test/releases "$HOME/.local/bin/brisk-desktop-update" 2>&1 || true)
check "refuses plain http" has "$out" "not https"

check "uninstall" sh "$app/uninstall.sh"
check "removes the app, commands, entry and icons" test ! -e "$app" -a ! -L "$HOME/.local/bin/brisk-desktop" -a ! -L "$HOME/.local/bin/brisk-desktop-update" -a ! -e "$entry" -a ! -e "$HOME/.local/share/icons/hicolor/192x192/apps/brisk-desktop.png"
check "keeps the settings" test -f "$HOME/.config/brisk-desktop/config.json"
sh "$unpacked/install.sh" >/dev/null
check "uninstall --purge" sh "$app/uninstall.sh" --purge
check "removes the settings too" test ! -e "$HOME/.config/brisk-desktop"
check "hostd's folders are untouched" test -f "$HOME/.config/brisk/secret" -a -d "$HOME/.local/share/brisk"

# A home folder with a space and the characters a .desktop file must escape.
export HOME="$work/odd home \$x"
mkdir -p "$HOME"
check "install into a home with a space and a dollar sign" sh "$unpacked/install.sh"
if command -v desktop-file-validate >/dev/null; then
  check "its launcher entry is valid too" test -z "$(desktop-file-validate "$HOME/.local/share/applications/brisk-desktop.desktop" 2>&1)"
fi

[ "$failed" = 0 ] && echo "all passed" || echo "$failed FAILED"
exit $((failed > 0))
