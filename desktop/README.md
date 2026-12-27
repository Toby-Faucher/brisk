# Brisk trial shell (Electron)

A throwaway shell around the Brisk web app, to compare three ways forward: stay in Chrome, move to Electron, or
write a native client later. The page comes from your Brisk server; nothing of `web/` is copied here.

## Run it

    tar -xzf brisk-trial-0.1.0-linux-x64.tar.gz
    ./brisk-trial-0.1.0/brisk-trial

The first run asks for the server address: the one you open in Chrome. If Chrome needed a `?s=...` link to get in,
paste that whole link once. Only the address without it is saved, in `~/.config/brisk-trial/config.json`.

- **Menu**: Brisk > Measure 60 s (Ctrl+Alt+Shift+Period, works while the game holds the keyboard), Change server, Quit (Ctrl+Shift+Q). The bar hides in fullscreen.
- **Needs**: nothing Chrome does not already need on Arch. No root, no install.
- **X11 or Wayland**: picked from your session. To force one, add `--ozone-platform=x11` or `--ozone-platform=wayland`.
- **Video decode**: no switches are set. This Chromium already turns on VA-API decode for Intel and AMD. NVIDIA is
  skipped by Chromium, here and in Chrome. Both need the same VA-API driver (Intel: `intel-media-driver`; AMD: part
  of `mesa`).
- **Links to other sites** open in your normal browser. The shell itself never leaves your server.

## Remove it

    rm -rf brisk-trial-0.1.0 brisk-trial-0.1.0-linux-x64.tar.gz ~/.config/brisk-trial

Reports stay in `~/Downloads/brisk-measure-*.txt` until you delete them.

## Compare with Chrome

Use the same game, the same scene, the same quality, both fullscreen, both with Brisk's Stats card open, and only one
of them streaming. For the battery draw figure, unplug the charger for both runs.

Once, in Chrome: make a bookmark named `Brisk measure` and paste the whole line from `chrome-bookmarklet.txt` as its
address. Do not paste it into the address bar.

1. Quit this shell. Open the game in Chrome. Close other tabs.
2. In a terminal: `./brisk-trial-0.1.0/measure-chrome.sh`. It waits 20 s.
3. In Chrome, click the `Brisk measure` bookmark, then go fullscreen and play. The page half waits 15 s.
4. After about 80 s you have two files in `~/Downloads`: `brisk-measure-chrome-page-*` and
   `brisk-measure-chrome-machine-*`.
5. For the decoder name, open DevTools > More tools > Media on the stream tab afterwards, and note
   "Video decoder name". Also note "Video Decode" on `chrome://gpu`.

Do not open DevTools during the 60 s: it uses CPU of its own.

## What a report holds

Electron and Chromium versions, X11 or Wayland, GPU and driver, whether the video decoder is hardware, CPU and
memory per process, GPU engine time, temperatures, clocks, battery draw, the five busiest other programs by name,
and the page's decode, draw and frame numbers. No server address, no key, no window titles. Nothing is uploaded.

## For developers

    npm ci && npm test                  # pure parts
    ./pack.sh                           # the tar.gz and its SHA256, outside the repo
    test/server.py                      # local web app + WebTransport test video (needs aioquic)
    BRISK_TRIAL_BIN=.../brisk-trial KEYS=xdotool node test/e2e.js   # needs the server, a display, web/node_modules

Build the web app first (`npm --prefix ../web run build`). `KEYS` is `xdotool` on X11 or `wtype` on Wayland.
