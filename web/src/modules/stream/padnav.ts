// A controller on the stream's own buttons: the menu, the quit question and the cards. The d-pad or left stick moves the
// focus, A presses, B goes back. The on-screen keys have their own grid (KeysPanel.svelte).
import type { Attachment } from 'svelte/attachments';
import { padActions, snap, type Dir, type PadSnap, type PadView } from './osk';

type Box = { left: number; right: number; top: number; bottom: number };

/** The box to go to from `boxes[at]`: the nearest one wholly past it in `d`, where being out of line counts double. Null at the edge. */
export function nearest(boxes: Box[], at: number, d: Dir): number | null {
  const a = boxes[at];
  const mid = (b: Box): [number, number] => [(b.left + b.right) / 2, (b.top + b.bottom) / 2];
  const [ax, ay] = mid(a);
  let best: number | null = null;
  let least = Infinity;
  boxes.forEach((b, i) => {
    const gap = { left: a.left - b.right, right: b.left - a.right, up: a.top - b.bottom, down: b.top - a.bottom }[d];
    if (i === at || gap < -1) return; // touching boxes may overlap by a rounding
    if ((d === 'left' || d === 'right') && (b.bottom <= a.top || b.top >= a.bottom)) return; // sideways stays in the row
    const [x, y] = mid(b);
    const off = d === 'left' || d === 'right' ? Math.abs(y - ay) : Math.max(0, b.left - a.right, a.left - b.right) + Math.abs(x - ax) / 100;
    const cost = Math.max(0, gap) + 2 * off;
    if (cost < least) (least = cost), (best = i);
  });
  return best;
}

export const livePads = (): readonly (PadView | null)[] =>
  typeof navigator !== 'undefined' && navigator.getGamepads ? navigator.getGamepads() : [];
/** Any button is down on any pad. */
export const anyPressed = (pads = livePads()) => pads.some((p) => p?.buttons.some((b) => b.pressed));

const ITEMS = 'button:not(:disabled, [aria-disabled="true"]), a[href], input[type="range"], [role="option"]';
const STEP = 5; // the volume, per press

/** Lets a controller use what is in the element, for as long as it is there. `on` false: leave the pads alone. */
export function padNav({
  on = () => true,
  onback,
  pads = livePads,
}: {
  on?: () => boolean;
  onback?: () => void;
  pads?: typeof livePads;
} = {}): Attachment<HTMLElement> {
  return (el) => {
    const merged = (): PadSnap => {
      const all = pads().flatMap((p) => (p ? [snap(p)] : []));
      return { a: all.some((s) => s.a), b: all.some((s) => s.b), dir: all.find((s) => s.dir)?.dir ?? null };
    };
    const items = () => [...el.querySelectorAll<HTMLElement>(ITEMS)].filter((e) => e.offsetParent);
    const focus = (e: HTMLElement | undefined) => {
      if (!e) return;
      if (e.role === 'option') {
        e.tabIndex = -1;
        e.dispatchEvent(new PointerEvent('pointermove', { bubbles: true })); // the list marks the row, as under a mouse
      }
      document.documentElement.dataset.pad = ''; // the ring shows even if the mouse was used last (base.css)
      e.focus();
      e.scrollIntoView({ block: 'nearest' });
    };
    const move = (d: Dir) => {
      const all = items();
      const now = document.activeElement as HTMLElement | null;
      if (now instanceof HTMLInputElement && now.type === 'range' && (d === 'left' || d === 'right')) {
        now.valueAsNumber += d === 'right' ? STEP : -STEP;
        return void now.dispatchEvent(new Event('input', { bubbles: true }));
      }
      const at = now ? all.indexOf(now) : -1;
      if (at < 0) return focus(all[0]);
      const next = nearest(
        all.map((e) => e.getBoundingClientRect()),
        at,
        d,
      );
      if (next !== null) focus(all[next]);
    };
    let prev = merged(); // what is held as it appears (the button that opened it) does nothing
    // The card is why the page is here: with a pad in hand its first button is ready.
    if (on() && !el.contains(document.activeElement) && pads().some(Boolean)) focus(items()[0]);
    let raf = requestAnimationFrame(function loop() {
      raf = requestAnimationFrame(loop);
      const cur = merged();
      const acts = on() ? padActions(prev, cur) : [];
      prev = cur;
      for (const a of acts) {
        if (a.type === 'move') move(a.dir);
        else if (a.type === 'close') onback?.();
        else if (a.type === 'press') {
          const now = document.activeElement as HTMLElement | null;
          if (now && items().includes(now)) now.click();
          else focus(items()[0]);
        }
      }
    });
    const mouse = () => delete document.documentElement.dataset.pad;
    window.addEventListener('pointerdown', mouse);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('pointerdown', mouse);
      mouse();
    };
  };
}
