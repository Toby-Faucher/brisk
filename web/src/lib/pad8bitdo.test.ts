import { describe, expect, it } from 'vitest';
import { padReport } from '../test/hid';
import { battery, batteryByte, batteryText, EXTRAS, heldOf, padMode, reportLength } from './pad8bitdo';

/** As WebHID gives a report: the id apart. */
const read = <T>(f: (id: number, d: DataView) => T, raw: Uint8Array) => f(raw[0], new DataView(raw.buffer, 1));

describe('the report', () => {
  it.each([34, 12])('%i bytes: each extra button has its own bit', (length) => {
    expect(read(reportLength, padReport([], { length }))).toBe(length);
    expect(read(heldOf, padReport([], { length }))).toBe(0);
    EXTRAS.forEach((e, i) => expect(read(heldOf, padReport([e], { length }))).toBe(1 << i));
    expect(read(heldOf, padReport([...EXTRAS], { length }))).toBe(15);
  });

  it('the normal buttons next to them are not extra buttons', () => {
    const r = padReport();
    r[8] = 0xff & ~0x24; // A B X Y LB RB
    r[9] = 0xff;
    r[10] = 0xfc;
    expect(read(heldOf, r)).toBe(0);
  });

  it('a report without a report id has its id byte in the data', () => {
    const r = padReport(['PR'], { battery: 40 });
    const d = new DataView(r.buffer);
    expect(reportLength(0, d)).toBe(34);
    expect(heldOf(0, d)).toBe(8);
    expect(battery(batteryByte(0, d))).toEqual({ percent: 40, charging: false });
  });

  it('short, empty and foreign reports are not read', () => {
    for (let n = 1; n < 12; n++) expect(read(heldOf, padReport(['PL'], { length: n }))).toBe(-1);
    expect(heldOf(4, new DataView(new ArrayBuffer(0)))).toBe(-1);
    expect(heldOf(0, new DataView(new ArrayBuffer(0)))).toBe(-1);
    expect(read(heldOf, padReport(['PL'], { id: 9 }))).toBe(-1);
    for (const id of [1, 3, 4]) expect(read(heldOf, padReport(['PL'], { id }))).toBe(4);
  });
});

describe('the battery', () => {
  const of = (o: Parameters<typeof padReport>[1]) => battery(read(batteryByte, padReport([], o)));
  it('percentage, and charging from the top bit', () => {
    expect(of({ battery: 82 })).toEqual({ percent: 82, charging: false });
    expect(of({ battery: 5, charging: true })).toEqual({ percent: 5, charging: true });
    expect(of({ battery: 100, charging: true })).toEqual({ percent: 100, charging: false }); // full, as SDL says it
    expect(batteryText({ percent: 5, charging: true })).toBe('5%, charging');
  });
  it('older firmware has none, and nonsense is none', () => {
    expect(of({ length: 12 })).toBeNull();
    expect(of({ battery: 101 })).toBeNull();
  });
});

it('the mode comes from the USB ids in Gamepad.id', () => {
  expect(padMode('8BitDo Ultimate 2 Wireless (STANDARD GAMEPAD Vendor: 2dc8 Product: 6012)')).toBe('full');
  expect(padMode('8BitDo Ultimate 2 Wireless Controller (STANDARD GAMEPAD Vendor: 2dc8 Product: 310b)')).toBe('xbox');
  expect(padMode('8BitDo SN30 Pro (Vendor: 2dc8 Product: 6001)')).toBeNull();
  expect(padMode('Xbox Wireless Controller (STANDARD GAMEPAD Vendor: 045e Product: 6012)')).toBeNull();
});
