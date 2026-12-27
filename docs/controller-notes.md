# Controller notes (M3)

Gamepad input from the browser to Sunshine, and rumble back. Code: `web/src/lib/gamepad.ts`
(page), `crates/brisk-bridge/src/input.rs` (bridge), `ControlSession::on_feedback`
(`crates/brisk-client/src/control.rs`). Tests: `web/src/lib/gamepad.test.ts`,
`crates/brisk-bridge/tests/gamepad.rs`.

## What Sunshine needs (checked in ~/build/sunshine-brisk, 7.1.431 + libvirtualhid)

- **No arrival packet is needed.** A multi-controller packet (`0x0C`) whose
  `activeGamepadMask` has the pad's own bit set allocates the pad if it is not allocated yet
  (input.cpp `passthrough(PNV_MULTI_CONTROLLER_PACKET)`, "still supported for legacy clients").
  A packet with that bit clear frees it and is not applied as a state. Only the pad's own bit is
  read; the bridge still sends the full mask, as moonlight does. `SS_CONTROLLER_ARRIVAL` (type,
  capabilities, supported buttons) only feeds the profile choice below; Brisk does not send it.
- **gcmap does not gate anything.** nvhttp.cpp reads `gcmap` from the launch query and process.cpp
  only exports it to the app as `SUNSHINE_CLIENT_GCMAP`. Brisk now sends `gcmap=1` (pad 0), as
  moonlight sends its attached-pad mask; pads attach on their packets either way.
- **Virtual pad type.** `~/.config/sunshine/sunshine.conf` on bawn has no `gamepad` line, so it is
  the default `auto`. With `auto` and no arrival packet (type unknown, no capabilities)
  virtualhid_input.cpp `profile_for_metadata` picks **Xbox Series** (`xseries`). An arrival with
  `LI_CTYPE_XBOX` would pick the same. An **Xbox One** pad needs `gamepad = xone` in
  sunshine.conf (not changed by this work: see "For Toby").
- **Controller input on.** `controller` defaults to true (config.cpp); no setting needed.
- **No deadzone in Sunshine.** `normalize_axis` scales i16 straight to -1..1 for the virtual pad.
  The page adds none either: the virtual pad behaves like a real one and games apply their own.
- **Rumble.** The virtual pad's force feedback becomes `gamepad_feedback_msg_t::make_rumble(
  client_relative_index, low, high)`, sent as control message `0x010b`
  (`0xC0FFEE`, controller u16, low u16, high u16, LE) only when the values change; trigger motors
  as `0x5500` (controller, left, right). `client_relative_index` is the `controllerNumber` the
  client used, i.e. Brisk's slot. Sunshine drops feedback until the control peer is connected.
- Back held alone emulating Home: `back_button_timeout` defaults to -1 ms (off).

## Wire format (page <-> bridge)

Same WebTransport bidirectional stream as keys and mouse (docs/m2-notes.md "Input"): frames
`len u8` + body, body = `kind u8` + fields, little-endian.

Page to bridge:

| kind | body | meaning |
|---|---|---|
| `0x15` gamepad | `slot u8 (0..3), buttons u16, lt u8, rt u8, lx i16, ly i16, rx i16, ry i16` | one pad's whole state; sticks up = positive |
| `0x16` gamepad gone | `slot u8` | the pad was unplugged / the page is going |

`buttons` are Moonlight `buttonFlags` (A 0x1000, B 0x2000, X 0x4000, Y 0x8000, up/down/left/right
0x0001/0x0002/0x0004/0x0008, Start 0x0010, Back 0x0020, L3 0x0040, R3 0x0080, LB 0x0100,
RB 0x0200, Home 0x0400). Any other bit (0x0800), a slot over 3 or a wrong length: `bad`.

Bridge to page (the bridge now writes on this stream; before M3 it never did):

| kind | body | meaning |
|---|---|---|
| `0x20` rumble | `slot u8, low u16, high u16, left u16, right u16` | newest motor values for that pad, 0 = stop |

Rumble rides the input stream rather than a datagram: audio datagrams carry no kind byte, and a
"stop" must never be lost. The bridge keeps only the newest values per slot (a `watch`), so a slow
page cannot back the control loop up; each stream gets the current values when it opens.

## Page (`gamepad.ts`)

- With no pad attached, looks for one every 250 ms (`IDLE_POLL_MS`) and at once on `gamepadconnected`. With one,
  polls `navigator.getGamepads()` every 4 ms (`POLL_MS`) plus once per animation frame, only while
  `document.hasFocus()` and visible (the Gamepad API only updates for a focused page). Only
  `mapping === "standard"` pads; up to 4, each in the lowest free slot.
- Mapping: buttons by the standard index table above (6/7 are the analog triggers, 0..1 ->
  0..255); axes 0/1 left stick, 2/3 right stick, -1..1 -> i16 (negative x 32768, positive x
  32767), Y negated.
- Sends a pad's state on a button change, on a return to exactly neutral, or when a stick axis
  moved at least 64/32768 (`STICK_STEP`) or a trigger 2/255 (`TRIGGER_STEP`) since the last
  frame; and again every 100 ms while anything is off neutral and every 250 ms idle (with the
  current values, so a slow drift still lands). This is a send threshold, not a deadzone: values
  are never altered. The stream is reliable, so the resends are belt and braces (they repair a
  state the bridge's full queue dropped, and keep its 1 s held-input watchdog quiet); the bridge
  drops exact repeats.
- Backpressure: the pad shares the keyboard/mouse writer. While it is backed up
  (`desiredSize <= 0`) a frame whose buttons did not change is refused and not marked sent (the
  next poll tries the newest state); button changes, releases and removals always go. So a pad
  cannot starve keys, which are never refused either.
- Release: window `blur` and a hidden tab send neutral for every pad off neutral (still
  attached; polling resumes with the real state on focus). `pagehide`, `gamepaddisconnected`, the
  stream stopping (`Input.release`) and the transport closing send neutral (if needed) and
  `0x16` gone.
- Rumble: `vibrationActuator.playEffect("dual-rumble", {duration: 1000, startDelay: 0,
  strongMagnitude: low/65535, weakMagnitude: high/65535})`; with trigger values and an actuator
  listing `trigger-rumble` (Chrome on Windows), `trigger-rumble` with `leftTrigger`/`rightTrigger`
  too. Replayed every 500 ms while on, so a long rumble lasts and a lost page stops within 1 s.
  All zero, blur, gone: `reset()`. Nothing plays while the page is unfocused; the newest values
  play on the next focused poll. Values for a slot are kept while no pad sits there (the bridge
  sends the current values when the stream opens, maybe before the first poll) and played when
  the pad appears.
- UI: a small controller icon in the ghost bar while a pad is attached; its tooltip says
  "<name> · slot N" (name = `Gamepad.id` without Chrome's "(STANDARD GAMEPAD Vendor ...)" tail).

## Bridge (`input.rs`)

- `0x15` -> `InputEvent::Gamepad` with the bridge's `activeGamepadMask` (bit per attached slot).
  `0x16` -> neutral (if the pad was not) with its bit set, then the removal (bit clear).
- Queue: a state identical to the pad's last queued one is dropped. Stick/trigger changes replace
  that pad's newest queued state if it has the same buttons (`coalesced`, latest wins); a button
  change is always its own packet, so a press-and-release inside one send window both reach
  Sunshine. Pad states count against the 32 droppable events; a state dropped there is not
  remembered, so the page's next resend brings it back. Removals are never dropped.
- Send loop: a pad state that times out (`Timeout`, `InputQueue::timed_out`) goes back to the
  front unless the next queued state of that pad has the same buttons (then only analog values are
  lost and newer ones follow). A press whose release is already queued is therefore retried: both
  edges reach Sunshine.
- Ownership: each key, button and pad remembers the stream (`StreamId`) that last sent it (a
  repeat or resend moves it to that stream). A stream's end or its 1 s silence touches only its
  own: a reloaded page's new stream keeps its keys and its pads even while the old stream is still
  timing out.
- Held: a pad off neutral counts as held, so a stream silent for 1 s (`HOLD_TIMEOUT`) sends its
  pads neutral (still attached; the next state from the page goes through).
- Stream end (tab closed, reload, lost connection): neutral for its pads off neutral, then a
  removal per pad it owns; the rumble of every detached slot (also after `0x16`) is cleared
  (Sunshine sends no stop for a pad it freed).
- Shutdown: after the key and button releases, a removal (bit clear) for every slot attached this
  session. Not a neutral with the bit set: on a pad Sunshine already freed that would attach a
  fresh one for a moment.
- Rumble: `ControlSession::on_feedback` hands each `Rumble`/`RumbleTriggers` to
  `Shared::rumble`; slots over 3 are ignored. Each input stream has a writer task
  (`write_rumble`) that sends a `0x20` frame per slot whose values changed.

## M3 gate: "5% controller input loss causes no stuck inputs"

Queue-level test `five_percent_loss_leaves_nothing_stuck`: 60 s of 4 ms polls over two pads where
pad states are lost the ways the bridge can lose them: 5% of sends time out (`timed_out`) and
keyboard bursts fill the queue so pad states are dropped there (`make_room`); the page resends every
100 ms. After the player lets go, Sunshine's view of both pads is neutral.
`every_a_press_and_release_reaches_sunshine_despite_merging_and_timeouts` counts A edges: 500 taps,
each inside one coalescing window with stick motion around it, 20% send timeouts: every press and
release reaches Sunshine. In the real path page to
bridge is a QUIC stream and bridge to Sunshine is reliable ENet, so loss shows up as delay, not as
lost presses. A netem run on the real path is still to do [U].

## [U] for the live test

- Chrome's `navigator.getGamepads()` refresh rate for the 8BitDo 2.4G receiver on Toby's laptop
  (Chrome samples its gamepad backend itself; the 4 ms poll only bounds the page's part).
- That the virtual Xbox Series pad appears on bawn (`libvirtualhid`, uinput, user in `input`),
  that Steam/games see it, and that buttons, sticks (Y direction) and triggers land right.
- Rumble end to end: that a game's rumble reaches Sunshine's feedback queue for slot 0, and that
  the 8BitDo vibrates through `dual-rumble` over the 2.4G receiver; that replaying the effect every
  500 ms is smooth (no felt gaps).
- Input-to-photon latency for controller input (M3 gate's first half): not measured here.

## 8BitDo Ultimate 2: extra buttons and battery (2026-12-27)

L4, R4 and the back paddles PL and PR can each do something on the stream, and the pad's battery shows in the ghost bar.
Off until turned on in Settings > Controller. Nothing changes for the host or the bridge: `gamepad.ts` still reads every
normal button, and an extra button is never part of what it sends. **[U] No real pad was tried: every test uses made-up
reports laid out as SDL's driver reads them.**

### What the pad sends

WebHID, vendor `2dc8`, product `6012`. Layout from SDL's `SDL_hidapi_8bitdo.c` (Zlib, see `THIRD-PARTY.md`), offsets with
the report id as byte 0. WebHID takes the id off the front, so `pad8bitdo.ts` puts the count right again.

| Byte | Holds |
|---|---|
| 0 | report id: 4 over USB, 1 over Bluetooth, 3 from firmware without the enhanced mode |
| 8 | bit `0x20` PL, bit `0x04` PR (the rest are normal buttons) |
| 10 | bit `0x01` L4, bit `0x02` R4 |
| 14 | battery: top bit charging, the rest percent. Only in the 34 byte report |

- 34 bytes: firmware 1.03 or newer. 12 bytes: 1.02, with the buttons and without the battery; Settings says so.
- Shorter reports, other ids, and a short report after a long one are ignored.

### Which mode the pad is in

Read in the Chromium source on 2026-12-27, not tried:

- The receiver has two modes. `2dc8:310b` is an Xbox pad: Linux's `xpad` driver takes it, there is no HID report, and so no
  extra buttons and no battery. `2dc8:6012` sends the report above.
- Chrome has a standard layout for `6012` on macOS only. On Linux it has none, so there `mapping` should be empty and
  Brisk skips the pad's normal buttons, as it does for any pad without a layout. Settings says so when it sees it. If that
  is what a real pad does, playing and the extra buttons need a small layout of our own for this mode.
- Neither layout ever reports more than 17 buttons, so the Gamepad API cannot give the extra ones and only WebHID presses
  anything. That also means one press can never come in twice. The controller test still names any button past the 17.
- A button mapped to something else in the pad itself (its own shortcuts or 8BitDo's software) also sends that normal
  button, and the game gets that one. Clear the mapping on the pad to stop it.

### Page (`padextras.ts`)

- The pad is open only while the Stream page or the controller test is there. It may send 1000 reports a second; one that
  says nothing new costs a few byte reads, makes no objects and tells nobody.
- Only a press does something, once, when the button goes down. What is down in the first report (a reload, a replug) is not
  a press. Without the focus a press does nothing, and it is no press when the focus comes back.
- Unplugged: held buttons and battery are forgotten; plugged in again it reopens by itself. No report for 30 s: asleep, the
  battery goes from the bar until the next report.
- Chrome remembers the permission only for a pad with a serial number. Without one it asks again after each replug: the
  tip in the bar and Settings say so, and Settings has a Connect button.
- Fullscreen from a button: Chrome wants a click or key within the last few seconds to enter it. Leaving always works.
- Not offered on a phone, in a browser without WebHID, or with another pad.

### Linux: let the browser open the pad

The browser reads `/dev/hidraw*`, which only root may open by default. Valve's `steam-devices` package has the rule for
8BitDo already, so with Steam installed there may be nothing to do. On NixOS that is `hardware.steam-hardware.enable = true;`.
Without it, put this in `/etc/udev/rules.d/60-8bitdo.rules`:

    KERNEL=="hidraw*", ATTRS{idVendor}=="2dc8", MODE="0660", TAG+="uaccess"
    KERNEL=="hidraw*", KERNELS=="*2DC8:*", MODE="0660", TAG+="uaccess"

Then `sudo udevadm control --reload` and plug the receiver in again. The file's number must be below 73, or `uaccess` does
nothing. The desktop app needs the same rule.
