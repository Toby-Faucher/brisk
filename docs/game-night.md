# Game night: the stream in a Vesper call

With this on, the game you stream with brisk is also in a [Vesper](https://github.com/Toby-Faucher/vesper) call. Everyone in the call
sees and hears it, and one person at a time plays it with their gamepad. It is a prototype, and it is off until you set it up.

**Read [What is not safe yet](#what-is-not-safe-yet) first.** Whoever has the pad acts on this machine as you.

## How it fits

```text
Sunshine --> brisk-bridge --> your brisk page, as always
                 |  ^
      H.264, Opus|  |one gamepad        Unix socket
                 v  |
             brisk-vesper <--> Vesper server <--> the call
```

- `brisk-bridge` sends the frames and sound it already has to a Unix socket. Nothing is encoded twice. The code is
  `crates/brisk-bridge/src/vesper.rs`.
- `brisk-vesper` (`vesper/`) listens on that socket and joins the call. It is a program of its own because WebRTC here needs `aws-lc`, which is C
  and assembly, and the bridge stays pure Rust.
- From the socket the bridge takes a pad's state, "nobody plays" and "send a key frame", and nothing else. The pad goes where the page's
  own pad goes, as gamepad 4. Guide is masked out here and on the Vesper server.

## Turn it on

You need a Vesper server with games on. Its `docs/game-night.md` says how, and gives you a token.

1. Build the sender: `. scripts/capped.sh; capped cargo build --release --manifest-path vesper/Cargo.toml`.
2. Put the token in a file that only you can read (mode 600).
3. Give hostd `BRISK_VESPER_SOCK`, for example in a drop-in of its unit, and restart it. The bridge inherits it.
4. Start `brisk-vesper` as the same user with the variables in [env.md](env.md#game-night-brisk-vesper).
5. Start a stream in brisk with H.264 as its codec, **at most 60 fps and 30 Mbit/s**: the Vesper server refuses more, and says so to the person who
   brought the game in. Some presets are over it (Crisp is 40 Mbit/s, Balanced at 1440p is 36). Leave the page open: the game is in the call only while it streams.
6. In Vesper, a moderator presses **Bring a game in**.

To turn it off, stop `brisk-vesper`, remove `BRISK_VESPER_SOCK` and restart hostd. Nothing else was changed.

## What happens when

| Event | Result |
|---|---|
| `brisk-vesper` is not running | The stream goes on as always. The bridge tries the socket again each second. |
| The call is slow to take frames | The bridge drops frames for the call only. When it takes them again, the bridge asks Sunshine for one key frame. |
| The stream uses HEVC or AV1 | It is not offered to the call, and the bridge logs why. |
| No pad message for 1 second while something is held | Everything is let go (`input.rs`, the same rule as for the page). |
| The connection of the player, or of whoever brought the game in, to the Vesper server drops | The pad is taken back. The host gives it out again. |
| The player leaves, or the pad is taken back | Everything is let go and gamepad 4 is unplugged. |
| The media connection to the Vesper server breaks, even for a moment | Everything is let go and the game leaves the call. `brisk-vesper` logs it and is ready again after 5 seconds. Press **Bring a game in** again. |
| The stream ends | The game leaves the call. |

The friend's pad does not rumble.

## What is not safe yet

- **The picture and the pad do not stop when the game is not in front.** If the game quits or crashes, the call sees what is behind it, and the
  player can steer it: Big Picture, or the desktop.
- **Steam is signed in as you.** The player can reach its store, its friends and its chats with a pad, unless this machine has a Steam account of its own.
- Sunshine can turn a long press on Back into Guide (`back_button_timeout`). Leave that setting out of its config: brisk cannot see it.
- Other buttons may open Steam's screens. Not checked.

## Checked, and not

Verified on one machine with a made-up picture, sound and pad, through a real Vesper server and Chromium: the picture and sound arrive, the
pad arrives, and it is let go when it is taken back or the player leaves. The numbers are in Vesper's `docs/game-night.md`.

Not verified: a real game, Sunshine's own H.264, a real gamepad, and the internet.
