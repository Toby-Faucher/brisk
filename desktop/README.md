# Brisk desktop app

Brisk in its own window, with a launcher entry and an icon. It is a thin Electron shell: the page comes from your
Brisk server, so the app updates with the server. Nothing of `web/` is copied here.

## Install

    tar -xzf brisk-desktop-0.2.0-linux-x64.tar.gz
    ./brisk-desktop-0.2.0/install.sh

No root. It goes to `~/.local/opt/brisk-desktop`, with `brisk-desktop` and `brisk-desktop-update` in `~/.local/bin`
and **Brisk** in your launcher. The unpacked folder can then be deleted. Running `install.sh` from a newer file
updates it. If you used the trial shell, its server address and page settings come along.

The first start asks for the server address: the one you open in the browser. If the browser needed a `?s=...` link
to get in, paste that whole link once. Only the address without it is saved, in `~/.config/brisk-desktop/config.json`.

## Use

There is no menu bar. Right-click (outside a game) for the menu, or press Ctrl+Alt+Shift+Comma.

| Keys | Does | On the stream page |
|---|---|---|
| F11 | full screen | works |
| Ctrl+Alt+Shift+Comma | menu | works |
| Ctrl+Alt+Shift+Period | Measure 60 s | works |
| Ctrl+R, F5 | reload | off: the game gets them |
| Ctrl+= , Ctrl+- , Ctrl+0 | zoom | off |
| Ctrl+Shift+Q | quit | off |

In Brisk's full screen the keys go to the game: on Wayland all of them, these shortcuts too. Tap Esc for the game,
hold it to leave.

- **Change server**: in the menu, or right-click Brisk in launchers that show actions, or `brisk-desktop --change-server`.
- **Can't reach Brisk**: shown when the server is down, restarting or Tailscale is off. It asks again every few
  seconds and opens Brisk when the server answers.
- **Window**: size, maximized and full screen are remembered. Place is remembered on X11; on Wayland the compositor
  places windows. A tiling compositor also picks the size.
- **DS pop-out**: a window of its own, at the size you left it where the compositor lets a window choose. It closes
  with the main window.
- **Screen sleep**: while a game streams, Brisk asks the desktop to stay awake (Settings > Streaming, on by default).
- **Help and diagnostics > Measure 60 s** writes CPU, memory, GPU and decoder numbers to `~/Downloads`. It names no
  server or key, and nothing is uploaded. Start it first, then go full screen.
- **Controller extras**: Settings > Controller > Turn on asks nothing here; the app hands that one controller to Brisk's
  own page. Linux must let you open it: see the udev rule in `docs/controller-notes.md`.
- **Video decode**: no switches are set. This Chromium turns on VA-API decode for Intel and AMD by itself (Intel:
  `intel-media-driver`; AMD: part of `mesa`). NVIDIA is skipped by Chromium, here and in Chrome.
- **X11 or Wayland**: picked from your session. To force one, add `--ozone-platform=x11` or `--ozone-platform=wayland`.

## Keys and your compositor

On Wayland, Brisk's full screen asks the compositor to stop taking shortcuts (`keyboard-shortcuts-inhibit`). That is
the only way an app can get them, and it is all or nothing. It applies only in Brisk's own full screen (its button or
a click on the video), not with F11 alone.

In mango (read in its source, not tried there):

- Your key bindings, VT switching included, go to the game while Brisk is in full screen. Hold Esc to get them back.
- These stay with mango: mouse bindings and touchpad gestures, keys that a window rule passes to another program
  (`globalkeybinding`), and everything if you set `allow_shortcuts_inhibit=0`, globally or in a window rule.

Other compositors decide for themselves; some ask first, some ignore the request.

## Update

    brisk-desktop-update                                   # from the GitHub releases
    brisk-desktop-update brisk-desktop-X.Y.Z-linux-x64.tar.gz   # from a file you have, with its .sha256

Close Brisk first. No release is published yet, so today only the second form does anything.

The command form looks for the newest release tagged `desktop-vX.Y.Z` on this repository (drafts and pre-releases are
skipped), downloads the `.tar.gz` and `.tar.gz.sha256` over https, checks the SHA256 and runs `install.sh`. The
checksum catches a damaged download. It is not a signature: trusting an update means trusting the GitHub account.
There is no automatic check and nothing runs in the background.

Electron ships Chromium, so a new Chromium with security fixes needs a new build of this app.

## Remove

    ~/.local/opt/brisk-desktop/uninstall.sh            # keeps the settings
    ~/.local/opt/brisk-desktop/uninstall.sh --purge    # removes them too

The trial, if you still have it: `rm -rf brisk-trial-0.1.0 brisk-trial-0.1.0-linux-x64.tar.gz ~/.config/brisk-trial`

## Safety

The window is sandboxed and context isolated, without Node and without a bridge to the shell. It only loads your
server; other https links open in your normal browser. It may use full screen, pointer and keyboard lock, the
clipboard, the microphone, screen wake lock and one USB controller (the 8BitDo Ultimate 2, `2dc8:6012`, for its extra
buttons and battery), and nothing else. A certificate that is not trusted is not accepted.

## For developers

    npm ci && npm test                     # pure parts
    ./pack.sh                              # the tar.gz and its SHA256, outside the repo
    test/install.sh FILE.tar.gz            # install, update and uninstall in an empty home
    test/server.py                         # local web app + WebTransport test video (needs aioquic)
    BRISK_DESKTOP_BIN=.../brisk-desktop KEYS=xdotool node test/e2e.js   # needs the server, a display, web/node_modules

Build the web app first (`npm --prefix ../web run build`). `KEYS` is `xdotool` on X11 or `wtype` on Wayland; the top
of `test/e2e.js` says what each needs.

To publish an update later: bump `version` in `package.json`, run `./pack.sh`, and attach both files to a release
tagged `desktop-vX.Y.Z`.
