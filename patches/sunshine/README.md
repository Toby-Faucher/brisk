# Sunshine patches for brisk

`0001-brisk-tap.patch` adds an opt-in "tap": a session whose ANNOUNCE SDP contains `a=x-brisk.tap:1` gets its encoded
frames sent to a unix SEQPACKET socket (44-byte LE header + Annex B) instead of RTP/FEC/AES.
Design: `research/m2-tap-design.md` sections 1 and 2.

- Base tag: `v2026.914.233613`
- Base commit: `63d35f702ee9e362e43263742981836ec0710384`
- Touches: `src/stream.h`, `src/stream.cpp`, `src/rtsp.cpp` (98 added lines)

`0002-no-key-repeat-thread.patch` (`src/platform/virtualhid_input.cpp`, one setting) fixes keys that stay down
after you let go. The pinned libvirtualhid re-sends "down" every 50 ms for each held key, from its own thread.
When your key-up lands between its look at the held keys and its write, the "down" goes out last and the key
stays down until you press it again. The kernel drops every other one of those repeats, so turning them off
loses nothing. Upstream removed the thread (libvirtualhid issue 197, pull request 198), after our pinned tag.
Drop this patch when the pin moves to a Sunshine with that fix. `tools/key-race/run.sh <Sunshine checkout>`
shows the bug on a tree without the patch and passes on one with it.

`0003-live-bitrate.patch` (`src/globals.h`, `src/stream.cpp`, `src/video.cpp`, about 25 lines, on top of 0001) lets
the bridge change the encoder's bitrate while a session runs. FFmpeg reads the VAAPI bitrate only when it opens the
encoder, so Sunshine opens a new one. That is the path it already takes when the display changes: the session,
the capture and the frame numbers go on, and the first frame of the new encoder is a key frame.
`brisk-probe stream --tap --bitrate-steps` tries it on a real host and prints what each change did.

## Apply

The patch path is relative to the brisk checkout, not to the Sunshine tree, so set `BRISK_REPO` first.

    BRISK_REPO=/path/to/brisk
    git clone --branch v2026.914.233613 https://github.com/LizardByte/Sunshine ~/build/sunshine-brisk
    cd ~/build/sunshine-brisk
    git rev-parse HEAD            # must start with 63d35f7
    git submodule update --init --recursive
    git apply --check "$BRISK_REPO"/patches/sunshine/*.patch
    git apply "$BRISK_REPO"/patches/sunshine/*.patch

`scripts/sunshine-brisk.sh build` does all of this for you.

## License

The patches change Sunshine source, so they are a derivative work of Sunshine and are licensed under
Sunshine's GPL-3.0. The rest of brisk is MIT. The bridge does not link Sunshine: it only reads the socket.

## Behaviour (tap)

- Socket path: `$BRISK_TAP_SOCK`, else `$XDG_RUNTIME_DIR/brisk/tap.sock`. The bridge listens.
- Sunshine connects after the first video ping; if that fails it logs a warning and the session uses RTP.
- Header flags: b0 idr, b1 after_rfi, b2 no_capture_ts, b3 gap (this is the recovery IDR after drops).
- Send is `MSG_DONTWAIT|MSG_NOSIGNAL`. `EAGAIN`: drop frame, set `tap_need_idr`, raise `idr_events`,
  count it; non-IDR frames are skipped until an IDR passes. Any other error (EPIPE): `session::stop`.
- `session::join` calls `shutdown(SHUT_RDWR)` on the socket (bridge sees EOF); the fd is closed in `~session_t`, so the shared broadcast thread never sees a closed or reused fd.
- Linux-only (AF_UNIX SOCK_SEQPACKET, MSG_NOSIGNAL).

## Behaviour (live bitrate)

- Header flag b4 says this Sunshine takes bitrate messages. The bridge sends none without it.
- The message goes from the bridge to Sunshine on the tap socket: `"BRAT"`, then a u32 LE, the wanted bitrate in
  thousandths of the one the session started with. Only 1 to 1000 count, so it can never go over what was asked for.
- Sunshine reads it before each frame it sends, never waiting. The newest message wins.
- The encoder is replaced once the next captured picture waits. A new encoder is loaded with a blank image, which must
  never be sent. On a still screen the change waits for the next picture.

## [U] list (from the design note, still unverified)

- bawn's VAAPI SPS has a VUI or not (log the first SPS).
- AF_UNIX SEQPACKET send is atomic (whole message or EAGAIN); exact SO_SNDBUF limit formula;
  `net.unix.max_dgram_qlen` applying to seqpacket; IDR sizes of 100-500 KB fit.
- Extra kernel copy costs tens of microseconds.
- libstdc++ `steady_clock` is `CLOCK_MONOTONIC`.
- Impact of the shared broadcast thread when a normal Moonlight client streams at the same time.
- ffmpeg emits in-band SPS/PPS as Moonlight expects; build with gcc 16 needs `-DBUILD_WERROR=OFF`.
- This patch has not been fully compiled; only the two new functions were syntax-checked against stubs.
