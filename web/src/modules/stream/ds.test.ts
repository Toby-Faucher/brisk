import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ABS_MAX } from '../../lib/input';
import {
  DEFAULT_LAYOUT,
  POP_KEY,
  canCut,
  cut,
  loadPop,
  menuBar,
  picture,
  savePop,
  toHost,
  turnMore,
  unturn,
  type Rect,
  type Turn,
} from './ds';

/** Made by running melonDS 1.1's own ScreenLayout::Setup: w, h, layout, rotation, gap, swap, integer, aspect ids, then
 *  the top and the bottom screen as x0, y0, x1, y1. */
const REF = JSON.parse(readFileSync(new URL('./fixtures/melonds-layouts.json', import.meta.url), 'utf8')) as number[][];
const whole = (w: number, h: number): Rect => ({ x: 0, y: 0, w, h });

describe('cut', () => {
  it('matches melonDS for every layout, rotation, gap, swap, integer scaling and aspect it was run with', () => {
    expect(REF.length).toBe(144);
    for (const [w, h, layout, rotation, gap, swap, integer, aspectTop, aspectBottom, ...at] of REF) {
      const l = { layout, rotation, gap, sizing: 0, swap: !!swap, integerScaling: !!integer, aspectTop, aspectBottom };
      const got = cut(l, whole(w, h))!;
      for (const [i, r] of [got.top, got.bottom].entries()) {
        const [x0, y0, x1, y1] = at.slice(i * 4, i * 4 + 4);
        const name = `${JSON.stringify(l)} ${w}x${h} screen ${i}`;
        // Inside melonDS's rectangle, and less than a pixel short of it on every side.
        for (const [inner, outer] of [
          [r.x, x0],
          [r.y, y0],
          [x1, r.x + r.w],
          [y1, r.y + r.h],
        ]) {
          expect(inner - outer, name).toBeGreaterThanOrEqual(-0.03);
          expect(inner - outer, name).toBeLessThan(1.03);
        }
      }
    }
  });

  it('starts below the menu bar and inside the bars of a scaled picture', () => {
    const p = picture(1920, 1080, [1280, 960]); // a 4:3 host in a 16:9 stream: bars left and right
    expect(p).toEqual({ x: 240, y: 0, w: 1440, h: 1080 });
    const r = cut(DEFAULT_LAYOUT, { ...p, y: 24, h: 1056 })!;
    expect(r.top).toEqual({ x: 608, y: 24, w: 704, h: 528 });
    expect(r.bottom).toEqual({ x: 608, y: 552, w: 704, h: 528 });
  });

  it('integer scaling counts host pixels, not stream pixels', () => {
    const l = { ...DEFAULT_LAYOUT, integerScaling: true };
    // The host runs at 2560x1440 (3x fits), the stream at half that.
    expect(cut(l, whole(1280, 720), 2)!.top).toEqual({ x: 448, y: 72, w: 384, h: 288 });
    expect(cut(l, whole(200, 150))).toBeNull(); // not even 1x fits
  });

  it('refuses the hybrid layout and every sizing but Even', () => {
    expect(canCut(DEFAULT_LAYOUT)).toBe(true);
    for (const l of [{ layout: 3 }, { sizing: 1 }, { sizing: 3 }, { sizing: 5 }])
      expect(cut({ ...DEFAULT_LAYOUT, ...l }, whole(1920, 1080))).toBeNull();
  });
});

describe('menuBar', () => {
  const column = (...rows: [number, number][]) =>
    new Uint8ClampedArray(rows.flatMap(([n, v]) => Array.from({ length: n }, () => [v, v, v, 255]).flat()));
  it('is the height of what is not black at the top of the edge', () => {
    expect(menuBar(column([28, 236], [80, 0]))).toBe(28);
    expect(menuBar(column([31, 49], [80, 6])), 'a dark theme, and video noise in the black').toBe(31);
  });
  it('is 0 without one', () => {
    expect(menuBar(column([108, 0]))).toBe(0);
    expect(menuBar(column([108, 120])), 'a picture up to the edge').toBe(0);
    expect(menuBar(column([10, 200], [1, 0], [97, 200])), 'one dark row is a line, not the end').toBe(0);
  });
});

describe('the pointer', () => {
  const frame = [1920, 1080] as const;
  const { top, bottom } = cut(DEFAULT_LAYOUT, whole(1920, 1080))!;
  const at = (dx: number, dy: number) => ({ x: bottom.x + (dx / 256) * bottom.w, y: bottom.y + (dy / 192) * bottom.h });
  const toFrame = (p: { x: number; y: number } | null) => p && { x: (p.x / ABS_MAX) * frame[0], y: (p.y / ABS_MAX) * frame[1] };

  it.each([0, 1, 2, 3] as Turn[])('lands on the same DS pixel turned %i quarters, at any size and place', (t) => {
    // Clockwise turns: where a place on the picture shows up.
    const shown = (u: number, v: number) =>
      (
        [
          [u, v],
          [1 - v, u],
          [1 - u, 1 - v],
          [v, 1 - u],
        ] as const
      )[t];
    for (const scale of [0.4, 1, 2.3])
      for (const [dx, dy] of [
        [1, 1],
        [255, 1],
        [40, 150],
        [128, 96],
        [254, 190],
      ]) {
        const [w, h] = t % 2 ? [192 * scale, 256 * scale] : [256 * scale, 192 * scale];
        const box = { left: 33, top: 7, width: w, height: h };
        const [u, v] = shown(dx / 256, dy / 192);
        const got = toFrame(toHost([33 + u * w, 7 + v * h], box, bottom, t, bottom, frame, false))!;
        expect(Math.abs(got.x - at(dx, dy).x)).toBeLessThan(0.1);
        expect(Math.abs(got.y - at(dx, dy).y)).toBeLessThan(0.1);
      }
  });

  it('unturn undoes a turn, and four turns are none', () => {
    expect(unturn(1, 0, 1)).toEqual([0, 0]); // turned right, the picture's top left is at the top right
    expect(unturn(1, 1, 2)).toEqual([0, 0]);
    expect(unturn(0, 1, 3)).toEqual([0, 0]);
    expect([0, 1, 2, 3].map((t) => turnMore(t as Turn))).toEqual([1, 2, 3, 0]);
  });

  it('is only the bottom screen, unless a drag left it: then it stays on the edge', () => {
    const page = { left: 0, top: 0, width: 960, height: 540 }; // the main window, showing the whole frame at half size
    const all = whole(...frame);
    const onTop = [480, 100] as const;
    expect(toHost(onTop, page, all, 0, bottom, frame, false)).toBeNull();
    const p = toFrame(toHost(onTop, page, all, 0, bottom, frame, true))!;
    expect(p.y).toBeCloseTo(bottom.y, 0);
    expect(p.y).toBeGreaterThan(top.y + top.h - 1);
    const far = toFrame(toHost([99999, 99999], page, all, 0, bottom, frame, true))!;
    expect([Math.round(far.x), Math.round(far.y)]).toEqual([bottom.x + bottom.w - 1, bottom.y + bottom.h - 1]);
    expect(toHost([1, 1], { ...page, width: 0 }, all, 0, bottom, frame, true)).toBeNull();
  });
});

describe('what is remembered', () => {
  const store = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) });
  afterEach(() => store.clear());
  it('round trips, and starts with the bottom screen upright', () => {
    expect(loadPop()).toMatchObject({ screen: 'bottom', turn: 0, width: 640, height: 480 });
    const p = { screen: 'top', turn: 3, width: 500, height: 700, left: -1200, top: 40 } as const;
    savePop(p);
    expect(loadPop()).toEqual(p);
  });
  it('nonsense in storage falls back field by field', () => {
    store.set(POP_KEY, '{"screen":"side","turn":7,"width":3,"height":"x","left":null}');
    expect(loadPop()).toEqual({ screen: 'bottom', turn: 0, width: 120, height: 480, left: undefined, top: undefined });
    store.set(POP_KEY, '{{');
    expect(loadPop().screen).toBe('bottom');
  });
});
