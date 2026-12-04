// On-screen keys for the Stream page: the key rows, sticky modifiers, controller navigation and
// the controller chord that opens them. Pure logic; KeysPanel.svelte draws it. Keys go to the host
// by `KeyboardEvent.code`, like physical keys (lib/input.ts CODE_TO_VK).

export type Key = { code: string; label: string; w?: number };

const k = (code: string, label: string, w?: number): Key => ({ code, label, ...(w ? { w } : {}) });
const keys = (codes: string, prefix: string) => [...codes].map((c) => k(`${prefix}${c}`, c));

/** Always shown: the keys games ask for most. */
export const COMMON: Key[][] = [
  [k('Escape', 'Esc', 1.5), k('Tab', 'Tab', 1.5), k('Enter', 'Enter', 1.5), k('Backspace', '⌫', 1.5), k('Space', 'Space', 3)],
  [
    k('ArrowLeft', '←'),
    k('ArrowUp', '↑'),
    k('ArrowDown', '↓'),
    k('ArrowRight', '→'),
    k('PageUp', 'PgUp'),
    k('PageDown', 'PgDn'),
    k('Home', 'Home'),
    k('End', 'End'),
    k('Delete', 'Del'),
  ],
  Array.from({ length: 12 }, (_, i) => k(`F${i + 1}`, `F${i + 1}`)),
];

/** "All keys": a US QWERTY board (codes are physical keys, so the host's layout decides the letter). */
export const FULL: Key[][] = [
  [k('Backquote', '`'), ...keys('1234567890', 'Digit'), k('Minus', '-'), k('Equal', '=')],
  [...keys('QWERTYUIOP', 'Key'), k('BracketLeft', '['), k('BracketRight', ']'), k('Backslash', '\\')],
  [...keys('ASDFGHJKL', 'Key'), k('Semicolon', ';'), k('Quote', "'")],
  [k('ShiftLeft', 'Shift', 1.5), ...keys('ZXCVBNM', 'Key'), k('Comma', ','), k('Period', '.'), k('Slash', '/')],
  [k('ControlLeft', 'Ctrl', 1.5), k('MetaLeft', 'Win', 1.5), k('AltLeft', 'Alt', 1.5)],
];

/** Modifier code -> its bit in lib/input.ts `modifiers` (shift 1, ctrl 2, alt 4, meta 8). */
export const MOD_BITS: Record<string, number> = { ShiftLeft: 1, ControlLeft: 2, AltLeft: 4, MetaLeft: 8 };

export type Send = (code: string, down: boolean, mods: number) => void;

/**
 * Sticky modifiers: a tap on Shift, Ctrl, Alt or Win holds it down on the host until the next
 * ordinary key has gone up (one shot), so Ctrl then C is Ctrl+C. A second tap lets go.
 */
export function stickyKeys(send: Send) {
  const held = new Set<string>();
  const mods = () => [...held].reduce((m, c) => m | MOD_BITS[c], 0);
  const releaseMods = () => {
    for (const c of [...held]) {
      held.delete(c);
      send(c, false, mods());
    }
  };
  return {
    held: () => new Set(held),
    down(code: string) {
      if (code in MOD_BITS) {
        const on = !held.delete(code);
        if (on) held.add(code);
        send(code, on, mods());
        return;
      }
      send(code, true, mods());
    },
    up(code: string) {
      if (code in MOD_BITS) return; // a modifier changes on its down only
      send(code, false, mods());
      releaseMods();
    },
    /** Lets go of every held modifier (the panel closed). */
    releaseAll: releaseMods,
  };
}

export type Dir = 'up' | 'down' | 'left' | 'right';

/** Moves `at` (row, column) on `rows` (each entry a row length); the column is clamped to the new row. */
export function step(rows: number[], [r, c]: [number, number], d: Dir): [number, number] {
  if (d === 'left' || d === 'right') {
    const n = rows[r];
    return [r, (c + (d === 'right' ? 1 : n - 1)) % n];
  }
  const nr = (r + (d === 'down' ? 1 : rows.length - 1)) % rows.length;
  return [nr, Math.min(c, rows[nr] - 1)];
}

/** The pad buttons the panel uses (standard mapping). */
export const PAD = { A: 0, B: 1, BACK: 8, START: 9, UP: 12, DOWN: 13, LEFT: 14, RIGHT: 15 } as const;
const STICK = 0.6;

export type PadView = { buttons: readonly { pressed: boolean }[]; axes: readonly number[] };
export type PadSnap = { a: boolean; b: boolean; dir: Dir | null };

/** What one pad says to the panel right now: A, B and a direction (d-pad or left stick). */
export function snap(p: PadView): PadSnap {
  const on = (i: number) => !!p.buttons[i]?.pressed;
  const [x = 0, y = 0] = p.axes;
  const dir: Dir | null =
    on(PAD.UP) || y < -STICK
      ? 'up'
      : on(PAD.DOWN) || y > STICK
        ? 'down'
        : on(PAD.LEFT) || x < -STICK
          ? 'left'
          : on(PAD.RIGHT) || x > STICK
            ? 'right'
            : null;
  return { a: on(PAD.A), b: on(PAD.B), dir };
}

export type PadAction = { type: 'move'; dir: Dir } | { type: 'press' } | { type: 'release' } | { type: 'close' };

/** The actions between two snapshots: only edges count, so a held direction moves once. */
export function padActions(prev: PadSnap, cur: PadSnap): PadAction[] {
  const out: PadAction[] = [];
  if (cur.dir && cur.dir !== prev.dir) out.push({ type: 'move', dir: cur.dir });
  if (cur.a && !prev.a) out.push({ type: 'press' });
  if (!cur.a && prev.a) out.push({ type: 'release' });
  if (cur.b && !prev.b) out.push({ type: 'close' });
  return out;
}

export const CHORD_MS = 600;

/** Back + Start held together for CHORD_MS toggles the keys once; both must go up before it can fire again. */
export function padChord() {
  let since: number | null = null;
  let fired = false;
  return (p: PadView | null, t: number): boolean => {
    const both = !!p?.buttons[PAD.BACK]?.pressed && !!p?.buttons[PAD.START]?.pressed;
    if (!both) {
      since = null;
      fired = false;
      return false;
    }
    since ??= t;
    if (fired || t - since < CHORD_MS) return false;
    fired = true;
    return true;
  };
}
