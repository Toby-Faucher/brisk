import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { FakeHid, FakePad, padReport } from '../test/hid';
import { DEFAULT_ACTIONS, PadExtras, QUIET_MS, readActions, type Hid } from './padextras';

let hid: FakeHid;
let pad: FakePad;
let x: PadExtras;
let pressed: string[];
/** Lets every queued open and close finish: they are promises only. */
const settle = async () => {
  for (let i = 0; i < 30; i++) await Promise.resolve();
};
const now = () => get(x.state);
const start = async () => {
  const stop = x.start((e) => pressed.push(e));
  await settle();
  return stop;
};

beforeEach(() => {
  vi.useFakeTimers();
  hid = new FakeHid();
  pad = new FakePad();
  hid.allowed = [pad];
  x = new PadExtras(() => hid);
  pressed = [];
});
afterEach(() => vi.useRealTimers());

describe('presses', () => {
  it.each([34, 12])('%i byte reports: one press, however many reports hold it', async (length) => {
    await start();
    pad.send(padReport([], { length }));
    for (let i = 0; i < 50; i++) pad.send(padReport(['L4'], { length }));
    expect(pressed).toEqual(['L4']);
    pad.send(padReport(['L4', 'PR'], { length }));
    pad.send(padReport([], { length }));
    pad.send(padReport(['L4'], { length }));
    expect(pressed).toEqual(['L4', 'PR', 'L4']);
    expect(now()).toMatchObject({ link: 'live', held: 1, length });
  });

  it('a button already down when the page starts listening does nothing until it is pressed again', async () => {
    await start();
    pad.hold('L4');
    expect(pressed).toEqual([]);
    expect(now().held).toBe(1);
    pad.hold();
    pad.hold('L4');
    expect(pressed).toEqual(['L4']);
  });

  it('short, garbled and foreign reports in between change nothing', async () => {
    await start();
    pad.hold();
    pad.send(new Uint8Array(0));
    pad.send(padReport(['PL'], { length: 5 }));
    pad.send(padReport(['PL'], { length: 12 })); // a long report cut short
    pad.send(padReport(['PL'], { id: 0x77 }));
    pad.send(new Uint8Array(64).fill(0xff));
    expect(pressed).toEqual([]);
    expect(now()).toMatchObject({ link: 'live', held: 0, length: 34, battery: { percent: 82 } });
  });
});

describe('what it says about the pad', () => {
  it('the battery, and older firmware without one', async () => {
    await start();
    pad.send(padReport([], { battery: 40, charging: true }));
    expect(now().battery).toEqual({ percent: 40, charging: true });
    hid.unplug(pad);
    const old = new FakePad();
    hid.plug(old);
    await settle();
    old.send(padReport([], { length: 12 }));
    expect(now()).toMatchObject({ link: 'live', length: 12, battery: null });
  });

  it('reports it cannot read: only their length', async () => {
    await start();
    expect(now()).toMatchObject({ link: 'waiting', length: 0 });
    pad.send(padReport([], { length: 9 }));
    expect(now()).toMatchObject({ link: 'waiting', length: 9, held: 0, battery: null });
    pad.hold();
    expect(now()).toMatchObject({ link: 'live', length: 34 });
  });

  it('a report that says nothing new tells nobody', async () => {
    await start();
    pad.hold();
    let told = -1; // the store speaks once on subscribe
    x.state.subscribe(() => told++);
    for (let i = 0; i < 1000; i++) pad.hold();
    expect(told).toBe(0);
  });
});

describe('coming and going', () => {
  it('unplugged with a button down: nothing stays down, and back again it is no press', async () => {
    await start();
    pad.hold();
    pad.hold('R4');
    hid.unplug(pad);
    expect(now()).toMatchObject({ link: 'absent', held: 0, battery: null, length: 0 });
    const again = new FakePad(); // the browser makes a new object for each plug
    hid.plug(again);
    await settle();
    again.hold('R4');
    expect(pressed).toEqual(['R4']);
    again.hold();
    again.hold('R4');
    expect(pressed).toEqual(['R4', 'R4']);
  });

  it('asleep: the battery and what was down go after a while, and one report brings it back without a press', async () => {
    await start();
    pad.hold();
    pad.hold('PL');
    vi.advanceTimersByTime(QUIET_MS + 6000);
    expect(now()).toMatchObject({ link: 'live', quiet: true, held: 0, battery: null });
    pad.hold('PL');
    expect(now()).toMatchObject({ quiet: false, held: 4, battery: { percent: 82 } });
    expect(pressed).toEqual(['PL']);
  });

  it('closed when the last listener goes, open again for the next one, even at once', async () => {
    const stop = await start();
    const stop2 = x.start();
    stop();
    stop(); // a second call counts for nothing
    await settle();
    expect(pad.opened).toBe(true);
    stop2();
    await settle();
    expect(pad.opened).toBe(false);
    expect(now().link).toBe('off');
    const stop3 = await start();
    stop3();
    await start(); // from one page to another
    expect(pad.opened).toBe(true);
    pad.hold();
    pad.hold('L4');
    expect(pressed).toEqual(['L4']);
    expect(vi.getTimerCount()).toBe(1);
  });

  it('unplugged while it opens', async () => {
    let fail!: (e: Error) => void;
    pad.open = () => new Promise((_, no) => (fail = no));
    await start();
    hid.unplug(pad);
    fail(new Error('gone'));
    await settle();
    expect(now().link).toBe('absent');
  });

  it('a pad the computer does not let the browser open', async () => {
    pad.refuse = true;
    await start();
    expect(now().link).toBe('blocked');
    pad.refuse = false;
    await x.allow();
    expect(now().link).toBe('waiting');
  });

  it('opens only the gamepad interface, or all when none says it is one; never another device', async () => {
    const mouse = new FakePad(undefined, undefined, [{ usagePage: 1, usage: 2 }]);
    const other = new FakePad(0x2dc8, 0x310b);
    hid.allowed = [mouse, pad, other];
    const stop = await start();
    expect([mouse.opened, pad.opened, other.opened]).toEqual([false, true, false]);
    stop();
    hid.allowed = [mouse, other];
    await start();
    expect([mouse.opened, other.opened]).toEqual([true, false]);
  });
});

describe('asking', () => {
  it('asks once, and not at all when the page may use the pad already', async () => {
    hid.allowed = [];
    hid.offered = [pad];
    expect(await x.allow()).toBe(true);
    expect(await x.allow()).toBe(true);
    expect(hid.asked).toBe(1);
    expect(pad.opens).toBe(0); // nobody listens yet
  });
  it('nothing picked, or no WebHID at all', async () => {
    hid.allowed = [];
    expect(await x.allow()).toBe(false);
    const none = new PadExtras(() => undefined as Hid | undefined);
    const stop = none.start();
    expect(await none.allow()).toBe(false);
    stop();
    expect(get(none.state).link).toBe('off');
  });
});

it('saved actions: what is missing or unknown gets its default', () => {
  expect(readActions(undefined)).toEqual(DEFAULT_ACTIONS);
  expect(readActions({ L4: 'none', PL: 'format-disk', PR: 'shot', X: 'menu' })).toEqual({
    L4: 'none',
    R4: 'stats',
    PL: 'none',
    PR: 'shot',
  });
});
