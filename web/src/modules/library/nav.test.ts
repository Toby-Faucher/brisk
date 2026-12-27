import { describe, expect, it } from 'vitest';
import { type Box, nextBox, padAct, padSteps } from './nav';

const b = (left: number, top: number, w = 138, h = 260): Box => ({ left, top, right: left + w, bottom: top + h });
// a hero button, then two rows of cards, the second one scrolled sideways
const boxes = [b(200, 0, 90, 40), b(0, 100), b(152, 100), b(304, 100), b(-60, 420), b(92, 420), b(244, 420)];
const from = (i: number, dir: Parameters<typeof nextBox>[2]) => nextBox(boxes[i], boxes, dir);

describe('nextBox', () => {
  it('walks along a row and stops at its ends', () => {
    expect(from(1, 'right')).toBe(2);
    expect(from(3, 'left')).toBe(2);
    expect(from(3, 'right')).toBe(-1);
    expect(from(1, 'left')).toBe(-1);
  });
  it('goes to the nearest card of the next row', () => {
    expect(from(0, 'down')).toBe(2);
    expect(from(3, 'down')).toBe(6);
    expect(from(5, 'up')).toBe(2);
    expect(from(2, 'up')).toBe(0);
    expect(from(0, 'up')).toBe(-1);
  });
});

const pad = (pressed: number[], axes = [0, 0]) => ({
  connected: true,
  axes,
  buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: pressed.includes(i) })),
});

describe('controller', () => {
  it('reads A, B, the d-pad and the left stick', () => {
    expect(padAct(pad([]))).toBeNull();
    expect(padAct(pad([0]))).toBe('ok');
    expect(padAct(pad([1]))).toBe('back');
    expect(padAct(pad([13]))).toBe('down');
    expect(padAct(pad([], [0.9, 0.3]))).toBe('right');
    expect(padAct(pad([], [0.3, 0.3]))).toBeNull();
  });
  it('steps once, repeats a held direction, never repeats A', () => {
    const s = padSteps(null, 400, 100);
    expect([s('down', 0), s('down', 300), s('down', 400), s('down', 450), s('down', 500)]).toEqual(['down', null, 'down', null, 'down']);
    expect([s('ok', 600), s('ok', 5000), s(null, 5001), s('ok', 5002)]).toEqual(['ok', null, null, 'ok']);
  });
  it('ignores a button that was already down when the page opened', () => {
    const s = padSteps('ok');
    expect([s('ok', 0), s(null, 10), s('ok', 20)]).toEqual([null, null, 'ok']);
  });
});
