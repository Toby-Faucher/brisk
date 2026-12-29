# Environment variables

Every `BRISK_*` variable, and the few unprefixed ones, read by the code, scripts and tests. "hostd" means `crates/brisk-hostd`. Lists
(`BRISK_ALLOWED_*`) are split on commas and newlines; `#` starts a comment.

Fixed, not configurable: hostd listens on `127.0.0.1:8443` and checks the `Host` header against it
(`config.rs`, `auth.rs`); the service exposes it on the tailnet with `tailscale serve` (`docs/hosting-runbook.md`).

## Running (hostd, bridge, client)

| Variable | Meaning | Default | Read in |
|---|---|---|---|
| `BRISK_DIST` | Directory hostd serves (the built web UI). A command-line argument wins. | `web/dist` | `hostd/src/main.rs` |
| `BRISK_LOG` | Lowest log level hostd prints: `error`, `warn`, `info`, `debug` or `trace`. Anything else means `info`. | `info` | `hostd/src/log.rs` |
| `BRISK_STATIC` | `disk` or `embed`. `embed` needs a build with `--features embed`; anything else warns and uses disk. | `disk` | `hostd/src/site.rs` |
| `BRISK_DATA_DIR` | hostd's data: `prefs.json`, `sessions.jsonl`, `owned.json`, `desktop.json` (Play without Big Picture, see docs/ui-notes.md), `steam-windows.jsonl` and `steam-alerts.json` (Steam needs you, same file), `library.json` (emulator games; the old `emulators.json` is read once and migrated), `save-backups/` (copies of emulator saves, see docs/hosting-runbook.md). | `~/.local/share/brisk` | `hostd/src/config.rs` |
| `BRISK_STEAM_DIR` | Steam install, for the `appmanifest_*.acf` library and the art names in `appcache/appinfo.vdf`. | `~/.local/share/Steam` | `hostd/src/config.rs` |
| `BRISK_STEAM_KEY_FILE` | File with the Steam Web API key (0600). | `~/.config/brisk/steam-api-key` | `hostd/src/config.rs` |
| `BRISK_STEAM_API_BASE` | Steam Web API base URL (tests point it at a mock). | `https://api.steampowered.com` | `hostd/src/config.rs` |
| `BRISK_STEAM_STORE_BASE` | Steam store base URL (tests point it at a mock). | `https://store.steampowered.com` | `hostd/src/config.rs` |
| `BRISK_SGDB_BASE` | SteamGridDB API base URL (tests point it at a mock). | `https://www.steamgriddb.com/api/v2` | `hostd/src/steamgriddb.rs` |
| `BRISK_SGDB_KEY_FILE` | File with the SteamGridDB API key, one line (0600). Missing = art lookup off (read when art is needed, no restart). | `~/.config/brisk/steamgriddb-api-key` | `hostd/src/steamgriddb.rs` |
| `BRISK_GAMETDB_XML_URL` | URL of a plain `wiitdb.xml` for Wii and GameCube titles (no default; a `.zip` is refused). Optional: adds year, publisher, developer, languages and a better title to emulator games. | unset | `hostd/src/gametdb.rs` |
| `BRISK_MACHINES_FILE` | Hub machine list (`machines.json`, see `deploy/hub/machines.example.json`). Default path missing = single host. Set explicitly, a missing file is an error and hostd exits. | `~/.config/brisk/machines.json` | `hostd/src/config.rs`, `main.rs`, `machines.rs` |
| `BRISK_BRIDGE_BIN` | `brisk-bridge` binary hostd starts per stream. | `brisk-bridge` (on PATH) | `hostd/src/config.rs` |
| `BRISK_LISTEN` | Bridge address, `IPv4:PORT`; `scripts/brisk-up.sh` rejects `0.0.0.0`. | the Tailscale IPv4 on `:4433`, asked at each stream start | `hostd/src/config.rs`, `scripts/brisk-up.sh` |
| `BRISK_OUTPUT` | The sway output Sunshine captures, which Match my display switches to the stream's size. | the only active output (with several, nothing is switched) | `hostd/src/config.rs`, `hostd/src/output.rs` |
| `BRISK_OUTPUT_MODE` | `off`: never switch the output. `custom`: a size the output does not list is tried as a custom mode (it may leave a real screen black). | listed modes only | `hostd/src/config.rs`, `hostd/src/output.rs` |
| `BRISK_TLS_DIR` | Bridge certificate directory. | `~/.config/brisk/tls` | `hostd/src/config.rs` |
| `BRISK_APP` | Sunshine app id to stream while Play without Big Picture is off. Sunshine works each id out from the app's entry, so the same app can have another id on another machine. | `870779643` (Steam Big Picture on bawn) | `hostd/src/config.rs`, `scripts/brisk-up.sh` |
| `BRISK_DESKTOP_APP` | Sunshine app to stream while Play without Big Picture is on: its name (case does not matter) or its id. | `Desktop` | `hostd/src/config.rs`, `play.rs` |
| `BRISK_ALLOWED_HOSTS` | Extra accepted `Host` headers besides `localhost:8443`, `127.0.0.1:8443` and the tailnet name. | none | `hostd/src/config.rs` |
| `BRISK_ALLOWED_USERS` | Tailscale logins allowed to call `/api` without the secret (added to `~/.config/brisk/allowed-users`). | none | `hostd/src/config.rs`, `main.rs` |
| `BRISK_SECRET` | The API secret (at least 16 printable characters); meant for tests. | read from the secret file | `hostd/src/main.rs` |
| `BRISK_SECRET_FILE` | Where the persistent secret lives (created once, 0600). | `~/.config/brisk/secret` | `hostd/src/main.rs` |
| `BRISK_DOWNLOADS_DIR` | Directory for files dropped onto the Stream page (`files.rs`). | `~/Downloads/brisk` | `hostd/src/config.rs` `downloads_dir` |
| `BRISK_GAMES_DIR` | Games folder: one sub-folder per system (`wii`, `gamecube`, `nes`, ...), plus `.uploads/` for partial uploads. Scanned for games; uploads and `brisk-hostd add` put files here. | `~/Games` | `hostd/src/config.rs` `games_dir`, `ingest.rs` |
| `BRISK_SCAN_ON_START` | `1` scans the games folder once when hostd starts. | unset | `hostd/src/config.rs`, `main.rs` |
| `FLATPAK_USER_DIR` | Flatpak's own variable: where user installs are. A Flatpak app's card (Roblox, through Sober) shows only while it is installed here or in `FLATPAK_SYSTEM_DIR`. | `${XDG_DATA_HOME:-~/.local/share}/flatpak` | `hostd/src/config.rs` `flatpak_dirs`, `apps.rs` |
| `FLATPAK_SYSTEM_DIR` | Flatpak's own variable: where system installs are. | `/var/lib/flatpak` | `hostd/src/config.rs` `flatpak_dirs`, `apps.rs` |
| `BRISK_DOLPHIN_DIR` | Dolphin's config directory; the controller editor reads and rewrites `WiimoteNew.ini`, `GCPadNew.ini` and `Dolphin.ini` there (`controls.rs`). | `${XDG_CONFIG_HOME:-~/.config}/dolphin-emu` | `hostd/src/config.rs` `dolphin_dir` |
| `BRISK_MELONDS_DIR` | melonDS's config directory; the controller editor reads and rewrites the `[Instance0.Joystick]` table of `melonDS.toml` there, and a DS launch writes brisk's default file when there is none (`controls.rs`). `[Instance0.Window0]` says how the two screens are arranged, for the pop-out (`ds_screens.rs`). The saves list reads `SaveFilePath` and `SavestatePath` there (`saves.rs`). | `${XDG_CONFIG_HOME:-~/.config}/melonDS` | `hostd/src/config.rs` `melonds_dir` |
| `BRISK_PCSX2_DIR` | PCSX2's config directory. The controller editor reads and rewrites `[Pad1]` of `inis/PCSX2.ini` there. A PS2 launch puts brisk's pad on that port while it has no pad binding, and sets `ConfirmShutdown = false` (`controls.rs`). Play is refused until the file says setup is done and the BIOS folder (`bios/`) holds a BIOS. The saves list reads names, sizes and times under `sstates/` and `memcards/` (`saves.rs`). | `${XDG_CONFIG_HOME:-~/.config}/PCSX2` | `hostd/src/config.rs` `pcsx2_dir` |
| `BRISK_RPCS3_DIR` | RPCS3's config directory. The controller editor reads and rewrites `input_configs/global/brisk.yml` there, and a PS3 launch writes brisk's default when there is none, switches off the "Exit Game?" box in `GuiConfigs/CurrentSettings.ini` if that file does not mention it, and sets the four stick axes to `true` in `evdev_positive_axis.yml` (`controls.rs`). A scan reads installed titles under `dev_hdd0/game/` (`ingest.rs`), and the saves list reads names, sizes and times under `dev_hdd0/home/00000001/savedata/` (`saves.rs`). | `${XDG_CONFIG_HOME:-~/.config}/rpcs3` | `hostd/src/config.rs` `rpcs3_dir` |
| `BRISK_RA_KEY_FILE` | RetroAchievements login for the read-only progress panel: line 1 user name, line 2 Web API key, mode 600. No file = the feature is off. | `~/.config/brisk/retroachievements` | `hostd/src/config.rs` `ra_key_file`, `retroachievements.rs` |
| `BRISK_RA_BASE` | RetroAchievements API base (https, or http to loopback for tests). | `https://retroachievements.org/API` | `hostd/src/config.rs` `ra_base` |
| `BRISK_DOLPHIN_USER_DIR` | Dolphin's user directory (`StateSaves/`, `GC/`, `Wii/`). The saves list reads names, sizes and times there, and the game code at the start of a `.gci` file. Save backups read the saves. Neither ever writes. | `~/.dolphin-emu` if it exists, else `${XDG_DATA_HOME:-~/.local/share}/dolphin-emu` | `hostd/src/config.rs` `dolphin_user_dir`, `saves.rs` |
| `BRISK_PLAYTIME_POLL_S` | How often hostd checks which emulator games run, to count playtime into `playtime.json` (seconds, 5 to 15). | `15` | `hostd/src/config.rs`, `playtime.rs` |
| `BRISK_SPAWN_SCOPE` | `1` starts spawned programs (Steam launches) in their own `systemd-run --user --scope`. Set by `deploy/brisk-hostd.service`. | unset | `hostd/src/host.rs` |
| `BRISK_TAP_SOCK` | Unix socket where Sunshine's tap sends encoded frames. | `$XDG_RUNTIME_DIR/brisk/tap.sock` | `brisk-client/src/tap.rs` (used by `brisk-bridge` and `brisk-probe`) |
| `BRISK_VESPER_SOCK` | Game night: the Unix socket of `brisk-vesper`, which also gets the stream and gives back one gamepad ([game-night.md](game-night.md)). Unset or empty = off. | unset | `brisk-bridge/src/vesper.rs` |

## Game night (`brisk-vesper`)

| Variable | Meaning | Default | Read in |
|---|---|---|---|
| `BRISK_VESPER_SOCK` | The socket it listens on. The same value as the bridge's. | required | `vesper/src/main.rs` |
| `BRISK_VESPER_SERVER` | The Vesper server's address for games, `wss://<server>/ws/game`. `ws://` only to loopback, for tests. | required | `vesper/src/main.rs` |
| `BRISK_VESPER_TOKEN_FILE` | File with the token of `vesper-server game-token`, one line (0600). | required | `vesper/src/main.rs` |
| `BRISK_VESPER_MEDIA` | `ip:port` to send picture and sound to, in place of the address the server offers. For a server on the same network. | the server's own | `vesper/src/main.rs` |

## Build time (hostd `embed` feature)

| Variable | Meaning | Default | Read in |
|---|---|---|---|
| `BRISK_EMBED_DIR` | Built dist to compile in (absolute, or relative to the workspace root). | `web/dist` | `hostd/build.rs` |
| `BRISK_EMBED_STAMP` | Last-Modified (Unix seconds) of embedded files. | `SOURCE_DATE_EPOCH`, else build time | `hostd/build.rs` |

(`BRISK_EMBED_ABS` is set by `build.rs` for `embed.rs`; do not set it.)

## Scripts

| Variable | Meaning | Default | Read in |
|---|---|---|---|
| `BRISK_ROOT` | Checkout holding `target/` and `web/dist`. | the script's checkout | `scripts/brisk-service.sh` |
| `BRISK_UNIT_DIR` | systemd user unit directory. | `~/.config/systemd/user` | `scripts/brisk-service.sh` |
| `BRISK_TS_NAME` | Skip the `tailscale status` lookup and use this name. | looked up | `scripts/brisk-service.sh` |
| `BRISK_UP_WAIT` | Seconds `update` waits for hostd to come up. | `45` | `scripts/brisk-service.sh` |
| `BRISK_RUSTUP_TIMEOUT` | Seconds for `rustup toolchain install` in `update`. | `900` | `scripts/brisk-service.sh` |
| `BRISK_DOWN_WAIT` | Seconds `brisk-down.sh` waits for the bridge to exit. | `60` | `scripts/brisk-down.sh` |
| `BRISK_EXIT_WAIT` | Seconds `brisk-up.sh`'s exit cleanup waits for the bridge to finish cancelling. | `90` | `scripts/brisk-common.sh` |
| `BRISK_SB` | Path of `sunshine-brisk.sh` (a stub in tests). | `scripts/sunshine-brisk.sh` | `scripts/brisk-common.sh` (read by `brisk-up.sh`, `brisk-down.sh`, `brisk-service.sh`) |
| `SB_DROPIN_DIR` | Directory of Sunshine's systemd drop-in (`brisk.conf`). | `~/.config/systemd/user/app-dev.lizardbyte.app.Sunshine.service.d` | `scripts/sunshine-brisk.sh`, `brisk-common.sh` |
| `SB_PREFIX` | Install prefix of the patched Sunshine. | `~/.local/opt/sunshine-brisk` | `scripts/sunshine-brisk.sh` |
| `SB_SRC` | Sunshine clone the patch is applied to. | `~/build/sunshine-brisk-build` | `scripts/sunshine-brisk.sh` |
| `SB_PATCH` | One patch to apply instead of all of them. | every `patches/sunshine/*.patch` | `scripts/sunshine-brisk.sh` |
| `SB_SERVERINFO` | Sunshine `serverinfo` URL for the idle check (a stub in tests). | `http://127.0.0.1:47989/serverinfo` | `scripts/sunshine-brisk.sh` |
| `SB_JOBS` | Parallel jobs for the patched Sunshine build, 1 to 6 (bawn hung at unbounded `-j`). | `3` | `scripts/sunshine-brisk.sh` |
| `FORCE` | `1` restarts even when a stream may be live: `sunshine-brisk.sh` restarts Sunshine when it is busy or gives no answer, `brisk-service.sh install` and `update` restart hostd. | unset | `scripts/sunshine-brisk.sh`, `scripts/brisk-service.sh` |
| `BRISK_RESTART_GAP` | Seconds to wait between two Sunshine restarts. | `100` | `scripts/brisk-common.sh` |
| `BRISK_NO_CAP` | `1` runs cargo and npm without the systemd memory cap of `scripts/capped.sh`, for CI. | unset | `scripts/capped.sh` (added in a later change) |
| `WORDING_ROOT` | Repo root that `check-wording.sh` scans (its test points it at a temp tree). | the script's checkout | `scripts/check-wording.sh` |
| `WORDING_BANNED` | Banned phrase list, relative to the root. | `scripts/wording-banned.txt` | `scripts/check-wording.sh` |
| `WORDING_ALLOW` | Allowlist of real uses, relative to the root. | `scripts/wording-allow.txt` | `scripts/check-wording.sh` |
| `PURE_ALLOW_FILE` | Allowlist path for `check-pure-rust.sh` (its test points it at a stub). | `scripts/pure-rust-allow.txt` | `scripts/check-pure-rust.sh` |

## Tests and web checks

| Variable | Meaning | Default | Read in |
|---|---|---|---|
| `BRISK_HOST`, `BRISK_APP` | Live test only (`cargo test -p brisk-client --test live_stream -- --ignored`): paired Sunshine host and app id (`BRISK_APP` is required). | host `127.0.0.1` | `brisk-client/tests/live_stream.rs` |
| `BRISK_RA_WII_FILE`, `BRISK_RA_WII_HASH` | Ignored golden test only (`cargo test -p brisk-hostd rahash -- --ignored`): a real Wii disc file and its hash from `dolphin-tool verify -a rchash`. Both are required. | unset | `hostd/src/rahash.rs` |
| `BRISK_CHROMIUM` | `chrome-headless-shell` for the web checks and browser tests. | The shell for the installed `playwright-core` (`web/scripts/browser.mjs`) | `web/scripts/*.mjs`, `web/vitest.config.ts` |
| `BRISK_HOSTD` | `brisk-hostd` binary for `ui-smoke.mjs`. | `target/release/brisk-hostd` | `web/scripts/ui-smoke.mjs` |
| `BRISK_SMOKE_ALLOW_SKIP` | `1` makes the smoke's "port 8443 taken" skip exit 0 instead of 3. | unset | `web/scripts/ui-smoke.mjs` |
| `BRISK_CLIP_OUT` | Directory where `replay.test.ts` writes its MP4s for `clip-check.mjs`. | unset (not written) | `web/src/modules/stream/replay.test.ts` |
| `BRISK_NOTIFY_CHILD`, `BRISK_ENV_OUT` | Internal: set by hostd's own `notify.rs` tests for their child processes. | | `hostd/src/notify.rs` |

Not environment variables, although they match the pattern: `__BRISK_COMMIT__` is a Vite define (short git hash, from
`web/astro.config.mjs`), and `BRISK_DROPIN` is a shell variable in `scripts/brisk-common.sh` (derived from `SB_DROPIN_DIR`). `BUSY_OK` and
`ALLOW_DEAD` are internal to `sunshine-brisk.sh`.
