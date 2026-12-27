// A controller that moves the focus: reading the pads, going to the next control by where it is on screen, and `padNav`
// for one card (the stream's menu, its cards, the quit question). The app's pages use the same parts (shell/pageNav.ts).
import type { Attachment } from 'svelte/attachments';

export type Dir = 'up' | 'down' | 'left' | 'right';

/** The buttons used here (standard mapping). */
export const PAD = { A: 0, B: 1, Y: 3, LB: 4, RB: 5, BACK: 8, START: 9, UP: 12, DOWN: 13, LEFT: 14, RIGHT: 15 } as const;
const STICK = 0.6;

export type PadView = { buttons: readonly { pressed: boolean }[]; axes: readonly number[] };
/** `jump`: a shoulder button, left -1, right 1. */
export type PadSnap = { a: boolean; b: boolean; y: boolean; dir: Dir | null; jump: -1 | 0 | 1 };

/** What one pad says right now: A, B, Y, a shoulder button and a direction (d-pad or left stick, the way it leans most). */
export function snap(p: PadView): PadSnap {
  const on = (i: number) => !!p.buttons[i]?.pressed;
  const [x = 0, y = 0] = p.axes;
  const flat = Math.abs(x) > Math.abs(y);
  const dir: Dir | null =
    on(PAD.UP) || (!flat && y < -STICK)
      ? 'up'
      : on(PAD.DOWN) || (!flat && y > STICK)
        ? 'down'
        : on(PAD.LEFT) || (flat && x < -STICK)
          ? 'left'
          : on(PAD.RIGHT) || (flat && x > STICK)
            ? 'right'
            : null;
  return { a: on(PAD.A), b: on(PAD.B), y: on(PAD.Y), dir, jump: on(PAD.LB) ? -1 : on(PAD.RB) ? 1 : 0 };
}

/** All pads as one. */
export function merged(pads: readonly (PadView | null)[]): PadSnap {
  const all = pads.flatMap((p) => (p ? [snap(p)] : []));
  return {
    a: all.some((s) => s.a),
    b: all.some((s) => s.b),
    y: all.some((s) => s.y),
    dir: all.find((s) => s.dir)?.dir ?? null,
    jump: all.find((s) => s.jump)?.jump ?? 0,
  };
}

export type PadAction =
  | { type: 'move'; dir: Dir }
  | { type: 'press' }
  | { type: 'release' }
  | { type: 'close' }
  | { type: 'y' }
  | { type: 'jump'; by: -1 | 1 };

/** The actions between two snapshots: only edges count, so a held direction moves once. */
export function padActions(prev: PadSnap, cur: PadSnap): PadAction[] {
  const out: PadAction[] = [];
  if (cur.dir && cur.dir !== prev.dir) out.push({ type: 'move', dir: cur.dir });
  if (cur.jump && cur.jump !== prev.jump) out.push({ type: 'jump', by: cur.jump });
  if (cur.a && !prev.a) out.push({ type: 'press' });
  if (!cur.a && prev.a) out.push({ type: 'release' });
  if (cur.b && !prev.b) out.push({ type: 'close' });
  if (cur.y && !prev.y) out.push({ type: 'y' });
  return out;
}

/** Turns samples into actions. With `repeat` a direction that stays held goes on moving; a button never repeats. What is
 *  already held at the start (the button that closed the game) does nothing until it is let go. */
export function padSteps(first: PadSnap, repeat = false, delay = 400, every = 130) {
  let prev = first;
  let next = Infinity;
  return (cur: PadSnap, now: number): PadAction[] => {
    const acts = padActions(prev, cur);
    if (cur.dir !== prev.dir) next = cur.dir && repeat ? now + delay : Infinity;
    else if (cur.dir && now >= next) {
      next = now + every;
      acts.push({ type: 'move', dir: cur.dir });
    }
    prev = cur;
    return acts;
  };
}

export const livePads = (): readonly (PadView | null)[] =>
  typeof navigator !== 'undefined' && navigator.getGamepads ? navigator.getGamepads() : [];
/** Any button is down on any pad. */
export const anyPressed = (pads = livePads()) => pads.some((p) => p?.buttons.some((b) => b.pressed));

const POLL_MS = 33;

/** Runs `act` for what the pads do. There is no timer without a controller, and none while the page is hidden or another
 *  window has the keyboard. */
export function watchPads(act: (a: PadAction) => void, { pads = livePads, repeat = false } = {}): () => void {
  let timer: ReturnType<typeof setInterval> | undefined;
  const sync = () => {
    clearInterval(timer);
    if (document.hidden || !document.hasFocus() || !pads().some(Boolean)) return;
    const step = padSteps(merged(pads()), repeat);
    timer = setInterval(() => step(merged(pads()), performance.now()).forEach(act), POLL_MS);
  };
  const evs = ['gamepadconnected', 'gamepaddisconnected', 'focus', 'blur'];
  for (const n of evs) window.addEventListener(n, sync);
  document.addEventListener('visibilitychange', sync);
  sync();
  return () => {
    clearInterval(timer);
    for (const n of evs) window.removeEventListener(n, sync);
    document.removeEventListener('visibilitychange', sync);
  };
}

export type Box = Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom'>;
const midX = (b: Box) => (b.left + b.right) / 2;
const midY = (b: Box) => (b.top + b.bottom) / 2;

/** Index of the box to go to from `from`, or -1 at the edge. `boxes` is without `from`. */
export function nextBox(from: Box, boxes: Box[], dir: Dir): number {
  const gap = (b: Box) =>
    ({ left: from.left - b.right, right: b.left - from.right, up: from.top - b.bottom, down: b.top - from.bottom })[dir];
  const all = boxes.map((b, i) => ({ b, i, gap: gap(b) }));
  const first = (list: typeof all, cost: (x: (typeof all)[number]) => number) => list.sort((p, q) => cost(p) - cost(q))[0]?.i ?? -1;
  if (dir === 'left' || dir === 'right') {
    // sideways stays in the row: only what is level with this box, and being out of line counts double
    const row = all.filter(
      ({ b, gap }) =>
        gap > -12 && b.bottom > from.top && b.top < from.bottom && (dir === 'left' ? midX(b) < midX(from) : midX(b) > midX(from)),
    );
    return first(row, ({ b, gap }) => Math.max(0, gap) + 2 * Math.abs(midY(b) - midY(from)));
  }
  // up and down go to the nearest row, and there to what is closest to straight ahead
  // a lifted card reaches a little into its neighbours; a small box beside this one is not below it
  const beyond = all.filter(({ b, gap }) => gap > -Math.min(12, (b.bottom - b.top) / 2));
  const near = Math.min(...beyond.map(({ gap }) => gap));
  return first(
    beyond.filter(({ gap }) => gap < near + 24),
    ({ b }) => Math.abs(midX(b) - midX(from)),
  );
}

/** Focus `e` for a controller: the ring shows even if the mouse was used last (base.css, `data-pad`). */
export function padFocus(e: HTMLElement) {
  document.documentElement.dataset.pad = '';
  e.focus();
}
/** The mouse is back: the ring is the browser's again. */
export const padDone = () => delete document.documentElement.dataset.pad;

const ITEMS = 'button:not(:disabled, [aria-disabled="true"]), a[href], input[type="range"], [role="option"]';
const STEP = 5; // the volume, per press

/** Lets a controller use what is in the element, for as long as it is there: the d-pad or left stick moves the focus, A
 *  presses, B goes back. `on` false: leave the pads alone. The on-screen keys have their own grid (KeysPanel.svelte). */
export function padNav({
  on = () => true,
  onback,
  pads = livePads,
  also,
}: {
  on?: () => boolean;
  onback?: () => void;
  pads?: typeof livePads;
  /** Controls outside the card that the pad goes to as well (a selector): the update notice beside a Stream card. */
  also?: string;
} = {}): Attachment<HTMLElement> {
  return (el) => {
    const items = () =>
      [...el.querySelectorAll<HTMLElement>(ITEMS), ...(also ? document.querySelectorAll<HTMLElement>(also) : [])].filter(
        (e) => e.offsetParent,
      );
    const focus = (e: HTMLElement | undefined) => {
      if (!e) return;
      if (e.role === 'option') {
        e.tabIndex = -1;
        e.dispatchEvent(new PointerEvent('pointermove', { bubbles: true })); // the list marks the row, as under a mouse
      }
      padFocus(e);
      e.scrollIntoView({ block: 'nearest' });
    };
    const move = (d: Dir) => {
      const all = items();
      const now = document.activeElement as HTMLElement | null;
      if (now instanceof HTMLInputElement && now.type === 'range' && (d === 'left' || d === 'right')) {
        now.valueAsNumber += d === 'right' ? STEP : -STEP;
        return void now.dispatchEvent(new Event('input', { bubbles: true }));
      }
      if (!now || !all.includes(now)) return focus(all[0]);
      const rest = all.filter((e) => e !== now);
      focus(
        rest[
          nextBox(
            now.getBoundingClientRect(),
            rest.map((e) => e.getBoundingClientRect()),
            d,
          )
        ],
      );
    };
    // The card is why the page is here: with a pad in hand its first button is ready.
    if (on() && !el.contains(document.activeElement) && pads().some(Boolean)) focus(items()[0]);
    const stop = watchPads(
      (a) => {
        if (!on()) return;
        if (a.type === 'move') move(a.dir);
        else if (a.type === 'close') onback?.();
        else if (a.type === 'press') {
          const now = document.activeElement as HTMLElement | null;
          if (now && items().includes(now)) now.click();
          else focus(items()[0]);
        }
      },
      { pads },
    );
    window.addEventListener('pointerdown', padDone);
    return () => {
      stop();
      window.removeEventListener('pointerdown', padDone);
      if (on()) padDone(); // else the page's own controller focus (pageNav) goes on
    };
  };
}
