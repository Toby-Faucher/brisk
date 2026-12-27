import { describe, expect, it } from 'vitest';
import { nearest } from './padnav';

const box = (left: number, top: number, w = 80, h = 30) => ({ left, top, right: left + w, bottom: top + h });

describe('nearest', () => {
  // A menu: a button at the top right, two wide rows, then three small buttons in one row.
  const menu = [box(400, 0), box(0, 50, 480), box(0, 90, 480), box(0, 140), box(100, 140), box(200, 140)];

  it('goes to the row above or below, and along a row', () => {
    expect(nearest(menu, 0, 'down')).toBe(1);
    expect(nearest(menu, 1, 'down')).toBe(2);
    expect(nearest(menu, 2, 'up')).toBe(1);
    expect(nearest(menu, 3, 'right')).toBe(4);
    expect(nearest(menu, 5, 'left')).toBe(4);
    expect(nearest(menu, 5, 'up')).toBe(2);
  });

  it('stays at the edges', () => {
    expect(nearest(menu, 0, 'up')).toBeNull();
    expect(nearest(menu, 4, 'down')).toBeNull();
    expect(nearest(menu, 5, 'right')).toBeNull();
    expect(nearest(menu, 1, 'left')).toBeNull();
  });

  it('reaches every button from the first with up, down, left and right', () => {
    const seen = new Set([0]);
    for (const i of seen) for (const d of ['up', 'down', 'left', 'right'] as const) seen.add(nearest(menu, i, d) ?? i);
    expect(seen.size).toBe(menu.length);
  });
});
