#!/bin/sh
# Updates the installed app. The web page needs no update: it comes from your Brisk server.
#   brisk-desktop-update                 the newest desktop-v* release on GitHub, if newer
#   brisk-desktop-update FILE.tar.gz     a file you already have, with FILE.tar.gz.sha256 beside it
# Either way the SHA256 is checked before anything is unpacked. Close Brisk first.
set -eu

# Everything is in main, so install.sh may replace this very file while it runs.
main() {
  here=$(dirname -- "$(readlink -f -- "$0")")
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT

  if [ $# -gt 0 ]; then
    file=$(readlink -f -- "$1")
  else
    ELECTRON_RUN_AS_NODE=1 "$here/brisk-desktop" "$here/resources/app/src/update.js" "$tmp"
    file=$(find "$tmp" -maxdepth 1 -name 'brisk-desktop-*.tar.gz')
    [ -n "$file" ] || exit 0 # nothing newer: update.js said so
  fi
  [ -f "$file" ] && [ -f "$file.sha256" ] || {
    echo "Need the file and its .sha256 beside it." >&2
    exit 1
  }
  want=$(cut -d' ' -f1 <"$file.sha256")
  got=$(sha256sum <"$file" | cut -d' ' -f1)
  [ "$want" = "$got" ] || {
    echo "The SHA256 does not match: the file is damaged or not the one published. Nothing changed." >&2
    exit 1
  }
  mkdir "$tmp/unpacked"
  tar -xzf "$file" -C "$tmp/unpacked"
  sh "$tmp"/unpacked/brisk-desktop-*/install.sh
}

main "$@"
exit
