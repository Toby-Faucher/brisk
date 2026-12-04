import { describe, expect, it, vi } from 'vitest';
import { CODE_TO_VK } from '../../lib/input';
import { CHORD_MS, COMMON, FULL, PAD, padActions, padChord, snap, step, stickyKeys, type PadView } from './osk';

const pad = (pressed: number[], axes: number[] = [0, 0, 0, 0]): PadView => ({
  buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) })),
  axes,
});

describe('key rows', () => {
  it('every key has a virtual-key code the host understands, and each appears once', () => {
    const all = [...COMMON, ...FULL].flat().map((k) => k.code);
    for (const c of all) expect(CODE_TO_VK[c], c).toBeDefined();
    expect(new Set(all).size).toBe(all.length);
  });
  it('the common rows have Esc, Tab, Enter, the arrows and F1 to F12', () => {
    const common = COMMON.flat().map((k) => k.code);
    for (const c of ['Escape', 'Tab', 'Enter', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'F1', 'F12']) expect(common).toContain(c);
  });
});

describe('stickyKeys', () => {
  it('a plain key is down then up with no modifiers', () => {
    const send = vi.fn();
    const k = stickyKeys(send);
    k.down('KeyA');
    k.up('KeyA');
    expect(send.mock.calls).toEqual([
      ['KeyA', true, 0],
      ['KeyA', false, 0],
    ]);
  });
  it('Ctrl then C is Ctrl+C, and Ctrl lets go after C', () => {
    const send = vi.fn();
    const k = stickyKeys(send);
    k.down('ControlLeft');
    k.up('ControlLeft'); // a modifier only changes on its down
    expect(k.held()).toEqual(new Set(['ControlLeft']));
    k.down('KeyC');
    k.up('KeyC');
    expect(send.mock.calls).toEqual([
      ['ControlLeft', true, 2],
      ['KeyC', true, 2],
      ['KeyC', false, 2],
      ['ControlLeft', false, 0],
    ]);
    expect(k.held().size).toBe(0);
  });
  it('a second tap on a modifier lets it go; releaseAll lets go of the rest', () => {
    const send = vi.fn();
    const k = stickyKeys(send);
    k.down('ShiftLeft');
    k.down('ShiftLeft');
    k.down('AltLeft');
    k.releaseAll();
    expect(send.mock.calls).toEqual([
      ['ShiftLeft', true, 1],
      ['ShiftLeft', false, 0],
      ['AltLeft', true, 4],
      ['AltLeft', false, 0],
    ]);
  });
});

describe('step', () => {
  const rows = [5, 9, 12, 2];
  it('wraps left and right in a row', () => {
    expect(step(rows, [0, 4], 'right')).toEqual([0, 0]);
    expect(step(rows, [0, 0], 'left')).toEqual([0, 4]);
  });
  it('moves between rows, clamping the column, and wraps', () => {
    expect(step(rows, [2, 11], 'down')).toEqual([3, 1]);
    expect(step(rows, [3, 1], 'down')).toEqual([0, 1]);
    expect(step(rows, [0, 3], 'up')).toEqual([3, 1]);
  });
});

describe('pad navigation', () => {
  it('reads A, B and a direction from the d-pad or the left stick', () => {
    expect(snap(pad([PAD.A, PAD.UP]))).toEqual({ a: true, b: false, dir: 'up' });
    expect(snap(pad([], [0.9, 0]))).toEqual({ a: false, b: false, dir: 'right' });
    expect(snap(pad([], [0.3, -0.3]))).toEqual({ a: false, b: false, dir: null });
    expect(snap({ buttons: [], axes: [] })).toEqual({ a: false, b: false, dir: null });
  });
  it('acts on edges only: a held direction moves once', () => {
    const rest = { a: false, b: false, dir: null };
    expect(padActions(rest, { a: false, b: false, dir: 'left' })).toEqual([{ type: 'move', dir: 'left' }]);
    expect(padActions({ a: false, b: false, dir: 'left' }, { a: false, b: false, dir: 'left' })).toEqual([]);
    expect(padActions(rest, { a: true, b: false, dir: null })).toEqual([{ type: 'press' }]);
    expect(padActions({ a: true, b: false, dir: null }, rest)).toEqual([{ type: 'release' }]);
    expect(padActions(rest, { a: false, b: true, dir: null })).toEqual([{ type: 'close' }]);
  });
});

describe('padChord', () => {
  it('Back + Start held for CHORD_MS fires once', () => {
    const c = padChord();
    const both = pad([PAD.BACK, PAD.START]);
    expect(c(both, 0)).toBe(false);
    expect(c(both, CHORD_MS - 1)).toBe(false);
    expect(c(both, CHORD_MS)).toBe(true);
    expect(c(both, CHORD_MS * 3), 'still held: no repeat').toBe(false);
    expect(c(pad([]), CHORD_MS * 3)).toBe(false);
    expect(c(both, CHORD_MS * 4)).toBe(false);
    expect(c(both, CHORD_MS * 5)).toBe(true);
  });
  it('one button, a short press or no pad does nothing', () => {
    const c = padChord();
    expect(c(pad([PAD.START]), 0)).toBe(false);
    expect(c(pad([PAD.START]), 5000)).toBe(false);
    expect(c(null, 6000)).toBe(false);
  });
});
