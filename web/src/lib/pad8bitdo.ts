// The 8BitDo Ultimate 2's own input report: what the Gamepad API leaves out (L4, R4, the back paddles, the battery).
//
// The layout is ported from SDL, src/joystick/hidapi/SDL_hidapi_8bitdo.c (HIDAPI_Driver8BitDo_HandleStatePacket and
// InitDevice). This is an altered version: TypeScript, one controller, no sticks, motion or rumble. SDL's notice:
//
//   Simple DirectMedia Layer
//   Copyright (C) 1997-2026 Sam Lantinga <slouken@libsdl.org>
//
//   This software is provided 'as-is', without any express or implied
//   warranty.  In no event will the authors be held liable for any damages
//   arising from the use of this software.
//
//   Permission is granted to anyone to use this software for any purpose,
//   including commercial applications, and to alter it and redistribute it
//   freely, subject to the following restrictions:
//
//   1. The origin of this software must not be misrepresented; you must not
//      claim that you wrote the original software. If you use this software
//      in a product, an acknowledgment in the product documentation would be
//      appreciated but is not required.
//   2. Altered source versions must be plainly marked as such, and must not be
//      misrepresented as being the original software.
//   3. This notice may not be removed or altered from any source distribution.

export const VENDOR = 0x2dc8;
/** The mode that sends this report. In the receiver's other mode (310b) the pad is an Xbox pad and has no HID report. */
export const PRODUCT = 0x6012;

export const EXTRAS = ['L4', 'R4', 'PL', 'PR'] as const;
export type Extra = (typeof EXTRAS)[number];

/** Firmware 1.03 and later send 34 bytes; 1.02 sent 12, with the buttons but without a battery level. */
export const FULL_LENGTH = 34;
export const OLD_LENGTH = 12;
/** 3: firmware without the enhanced mode, 4: enhanced over USB, 1: enhanced over Bluetooth. */
const REPORT_IDS = [1, 3, 4];

/** The report's length as SDL counts it. WebHID takes the report id off the front, or says 0 when there is none. */
export const reportLength = (id: number, d: DataView) => d.byteLength + (id ? 1 : 0);

/** Which extra buttons are down, bit n for EXTRAS[n], or -1 for a report this does not know. Runs for every report (up to
 *  1000 a second), so it makes no objects. */
export function heldOf(id: number, d: DataView): number {
  if (reportLength(id, d) < OLD_LENGTH) return -1;
  const at = id ? -1 : 0; // SDL's offsets count the report id
  if (!REPORT_IDS.includes(id || d.getUint8(0))) return -1;
  const b8 = d.getUint8(8 + at);
  const b10 = d.getUint8(10 + at);
  return (b10 & 0x01 ? 1 : 0) | (b10 & 0x02 ? 2 : 0) | (b8 & 0x20 ? 4 : 0) | (b8 & 0x04 ? 8 : 0);
}

/** The battery byte of a report `heldOf` knows, or -1 when it carries none. */
export const batteryByte = (id: number, d: DataView) => (reportLength(id, d) < FULL_LENGTH ? -1 : d.getUint8(id ? 13 : 14));

export type Battery = { percent: number; charging: boolean };

/** The top bit says charging, the rest is the percentage. */
export function battery(byte: number): Battery | null {
  const percent = byte & 0x7f;
  if (byte < 0 || percent > 100) return null;
  return { percent, charging: byte > 0x7f && percent < 100 };
}

/** "82%", or "82%, charging". */
export const batteryText = (b: Battery) => `${b.percent}%${b.charging ? ', charging' : ''}`;

/** `Gamepad.id` holds the USB ids as "Vendor: 2dc8 Product: 6012". */
export type PadMode = 'full' | 'xbox' | null;
/** `full`: the mode that sends the report above. `xbox`: an 8BitDo pad in another mode, which does not. */
export function padMode(gamepadId: string): PadMode {
  if (!/\b2dc8\b/i.test(gamepadId)) return null;
  return /\b6012\b/.test(gamepadId) ? 'full' : /\b310b\b/i.test(gamepadId) ? 'xbox' : null;
}
