#!/bin/sh
# Removes what install.sh put under ~/.local. The settings stay unless --purge is given.
set -eu

data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
app=$HOME/.local/opt/brisk-desktop
bin=$HOME/.local/bin
purge=
case ${1:-} in
  '') ;;
  --purge) purge=1 ;;
  *) echo "Usage: uninstall.sh [--purge]" >&2; exit 2 ;;
esac

if [ -d "$app" ]; then
  real=$(readlink -f "$app")
  for exe in /proc/[0-9]*/exe; do
    case $(readlink "$exe" 2>/dev/null || true) in
      "$real"/*) echo "Close Brisk first, then run this again." >&2; exit 1 ;;
    esac
  done
fi

rm -f "$data/applications/brisk-desktop.desktop"
for size in 64 192; do rm -f "$data/icons/hicolor/${size}x$size/apps/brisk-desktop.png"; done
rm -f "$bin/brisk-desktop" "$bin/brisk-desktop-update"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$data/applications" >/dev/null 2>&1 || true
if [ -n "$purge" ]; then
  rm -rf "$config/brisk-desktop"
  echo "Brisk and its settings are removed."
else
  echo "Brisk is removed. Settings stay in $config/brisk-desktop (--purge removes them)."
fi
# Last, since this script may be the copy inside it.
rm -rf "$app" "$app.new" "$app.old"
