import { describe, expect, it } from 'vitest';
import { nextBox, PAD, padActions, padSteps, snap, type Dir, type PadSnap, type PadView } from './padnav';

const pad = (pressed: number[], axes: number[] = [0, 0, 0, 0]): PadView => ({
  buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) })),
  axes,
});
const rest: PadSnap = { a: false, b: false, y: false, dir: null, jump: 0 };

const box = (left: number, top: number, w = 80, h = 30) => ({ left, top, right: left + w, bottom: top + h });

/** From box `i` to one of the others; -1 at the edge. */
const to = (boxes: ReturnType<typeof box>[], i: number, dir: Dir) => {
  const others = boxes.filter((_, k) => k !== i);
  const at = nextBox(boxes[i], others, dir);
  return at < 0 ? -1 : boxes.indexOf(others[at]);
};

describe('the next box, in a menu', () => {
  // A menu: a button at the top right, two wide rows, then three small buttons in one row.
  const menu = [box(400, 0), box(0, 50, 480), box(0, 90, 480), box(0, 140), box(100, 140), box(200, 140)];

  it('goes to the row above or below, and along a row', () => {
    expect(to(menu, 0, 'down')).toBe(1);
    expect(to(menu, 1, 'down')).toBe(2);
    expect(to(menu, 2, 'up')).toBe(1);
    expect(to(menu, 3, 'right')).toBe(4);
    expect(to(menu, 5, 'left')).toBe(4);
    expect(to(menu, 5, 'up')).toBe(2);
  });

  it('stays at the edges', () => {
    expect(to(menu, 0, 'up')).toBe(-1);
    expect(to(menu, 4, 'down')).toBe(-1);
    expect(to(menu, 5, 'right')).toBe(-1);
    expect(to(menu, 1, 'left')).toBe(-1);
  });

  it('reaches every button from the first with up, down, left and right', () => {
    const seen = new Set([0]);
    for (const i of seen) for (const d of ['up', 'down', 'left', 'right'] as const) seen.add(Math.max(to(menu, i, d), 0));
    expect(seen.size).toBe(menu.length);
  });
});

describe('the next box, in shelves', () => {
  // a hero button, then two rows of cards, the second one scrolled sideways
  const boxes = [
    box(200, 0, 90, 40),
    ...[0, 152, 304].map((x) => box(x, 100, 138, 260)),
    ...[-60, 92, 244].map((x) => box(x, 420, 138, 260)),
  ];

  it('walks along a row and stops at its ends', () => {
    expect(to(boxes, 1, 'right')).toBe(2);
    expect(to(boxes, 3, 'left')).toBe(2);
    expect(to(boxes, 3, 'right')).toBe(-1);
    expect(to(boxes, 1, 'left')).toBe(-1);
  });
  it('goes to the nearest card of the next row', () => {
    expect(to(boxes, 0, 'down')).toBe(2);
    expect(to(boxes, 3, 'down')).toBe(6);
    expect(to(boxes, 5, 'up')).toBe(2);
    expect(to(boxes, 2, 'up')).toBe(0);
    expect(to(boxes, 0, 'up')).toBe(-1);
  });
  it('a tiny box beside this one is not above or below it', () => {
    const tiny = [box(0, 0, 1, 1), box(300, 0, 1, 1), box(0, 200)];
    expect(to(tiny, 0, 'down')).toBe(2);
    expect(to(tiny, 0, 'up')).toBe(-1);
  });
  it('goes sideways to a card that is taller than the button', () => {
    expect(to([box(0, 0), box(100, 0, 200, 300)], 0, 'right')).toBe(1);
  });
});

describe('reading a pad', () => {
  it('reads Y once per press', () => {
    expect(snap(pad([PAD.Y])).y).toBe(true);
    expect(padActions(rest, snap(pad([PAD.Y])))).toEqual([{ type: 'y' }]);
    expect(padActions(snap(pad([PAD.Y])), snap(pad([PAD.Y])))).toEqual([]);
  });

  it('reads A, B and a direction from the d-pad or the left stick', () => {
    expect(snap(pad([PAD.A, PAD.UP]))).toEqual({ a: true, b: false, y: false, dir: 'up', jump: 0 });
    expect(snap(pad([], [0.9, 0]))).toEqual({ a: false, b: false, y: false, dir: 'right', jump: 0 });
    expect(snap(pad([], [0.3, -0.3]))).toEqual({ a: false, b: false, y: false, dir: null, jump: 0 });
    expect(snap({ buttons: [], axes: [] })).toEqual({ a: false, b: false, y: false, dir: null, jump: 0 });
  });
  it('acts on edges only: a held direction moves once', () => {
    expect(padActions(rest, { a: false, b: false, y: false, dir: 'left', jump: 0 })).toEqual([{ type: 'move', dir: 'left' }]);
    expect(
      padActions({ a: false, b: false, y: false, dir: 'left', jump: 0 }, { a: false, b: false, y: false, dir: 'left', jump: 0 }),
    ).toEqual([]);
    expect(padActions(rest, { a: true, b: false, y: false, dir: null, jump: 0 })).toEqual([{ type: 'press' }]);
    expect(padActions({ a: true, b: false, y: false, dir: null, jump: 0 }, rest)).toEqual([{ type: 'release' }]);
    expect(padActions(rest, { a: false, b: true, y: false, dir: null, jump: 0 })).toEqual([{ type: 'close' }]);
  });
});

describe('steps', () => {
  const s = (o: Partial<PadSnap>): PadSnap => ({ ...rest, ...o });
  const names = (acts: ReturnType<typeof padActions>) => acts.map((a) => (a.type === 'move' ? a.dir : a.type));

  it('steps once, repeats a held direction when asked, never repeats A', () => {
    const step = padSteps(rest, true, 400, 100);
    const down = s({ dir: 'down' });
    expect([0, 300, 400, 450, 500].map((t) => names(step(down, t)))).toEqual([['down'], [], ['down'], [], ['down']]);
    expect(names(step(rest, 550))).toEqual([]);
    const a = s({ a: true });
    expect([names(step(a, 600)), names(step(a, 5000)), names(step(rest, 5001)), names(step(a, 5002))]).toEqual([
      ['press'],
      [],
      ['release'],
      ['press'],
    ]);
    const once = padSteps(rest);
    expect([0, 5000].map((t) => names(once(down, t)))).toEqual([['down'], []]);
  });
  it('ignores what was already down when the page opened', () => {
    const step = padSteps(s({ a: true, dir: 'left' }), true);
    expect([names(step(s({ a: true, dir: 'left' }), 0)), names(step(rest, 10)), names(step(s({ a: true }), 20))]).toEqual([
      [],
      ['release'],
      ['press'],
    ]);
  });
  it('A pressed while a direction is held does not move twice', () => {
    const step = padSteps(rest, true);
    expect([s({ dir: 'down' }), s({ dir: 'down', a: true }), s({ dir: 'down' })].map((x, i) => names(step(x, i * 10)))).toEqual([
      ['down'],
      ['press'],
      ['release'],
    ]);
  });
  it('reads the shoulder buttons, once per press', () => {
    const step = padSteps(rest, true);
    expect(snap(pad([PAD.LB])).jump).toBe(-1);
    expect(step(snap(pad([PAD.RB])), 0)).toEqual([{ type: 'jump', by: 1 }]);
    expect(step(snap(pad([PAD.RB])), 5000)).toEqual([]);
  });
  it('a stick between two directions goes the way it leans most', () => {
    expect(snap(pad([], [0.9, 0.7])).dir).toBe('right');
    expect(snap(pad([], [0.7, -0.9])).dir).toBe('up');
  });
});
