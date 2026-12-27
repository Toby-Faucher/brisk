#!/bin/sh
# Installs or updates Brisk for this user, under ~/.local. No root. Run it from the unpacked folder.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
app=$HOME/.local/opt/brisk-desktop
bin=$HOME/.local/bin
entry=$data/applications/brisk-desktop.desktop

fail() {
  echo "$1" >&2
  exit 1
}

[ -x "$here/brisk-desktop" ] && [ -f "$here/resources/app/package.json" ] || fail "Run install.sh from the unpacked brisk-desktop folder."
[ "$here" != "$(readlink -f "$app")" ] || fail "This is the installed copy. Run install.sh from a newly unpacked folder."

# Is the installed app running?
if [ -d "$app" ]; then
  real=$(readlink -f "$app")
  for exe in /proc/[0-9]*/exe; do
    case $(readlink "$exe" 2>/dev/null || true) in
      "$real"/*) fail "Close Brisk first, then run this again." ;;
    esac
  done
fi

mkdir -p "$HOME/.local/opt" "$bin" "$data/applications"
rm -rf "$app.new" "$app.old"
cp -R "$here" "$app.new"
[ ! -e "$app" ] || mv "$app" "$app.old"
mv "$app.new" "$app"
rm -rf "$app.old"

ln -sfn "$app/brisk-desktop" "$bin/brisk-desktop"
ln -sfn "$app/update.sh" "$bin/brisk-desktop-update"
for size in 64 192; do
  mkdir -p "$data/icons/hicolor/${size}x$size/apps"
  cp "$app/resources/app/icons/$size.png" "$data/icons/hicolor/${size}x$size/apps/brisk-desktop.png"
done

# A path in Exec= is quoted, with these characters escaped (Desktop Entry Specification).
exec_path=$(printf '%s' "$app/brisk-desktop" | sed -e 's/["`$\\]/\\\\&/g' -e 's/%/%%/g')
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=Brisk
GenericName=Game streaming
Comment=Play your Brisk games
Exec="$exec_path"
Icon=brisk-desktop
Terminal=false
Categories=Game;
StartupNotify=true
StartupWMClass=brisk-desktop
Actions=change-server;

[Desktop Action change-server]
Name=Change server
Exec="$exec_path" --change-server
ENTRY

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$data/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -qtf "$data/icons/hicolor" >/dev/null 2>&1 || true

# The trial's saved server address and page settings come along, once. The caches do not.
if [ ! -e "$config/brisk-desktop" ] && [ -f "$config/brisk-trial/config.json" ]; then
  cp -a "$config/brisk-trial" "$config/brisk-desktop"
  (
    cd "$config/brisk-desktop"
    rm -rf Singleton* Cache 'Code Cache' GPUCache DawnGraphiteCache DawnWebGPUCache Crashpad
  )
  echo "Copied the trial's saved server address and settings."
fi

echo "Brisk $(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$app/resources/app/package.json") is installed. Start it from your launcher, or run $bin/brisk-desktop"
