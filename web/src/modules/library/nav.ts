// Arrow keys and a controller move between the Library's controls by where they are on screen: left and right along a
// row, up and down to the nearest thing in the next row. Tab, Enter and Escape stay the browser's.
export type Dir = 'left' | 'right' | 'up' | 'down';
export type Box = Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom'>;

const midX = (b: Box) => (b.left + b.right) / 2;
const midY = (b: Box) => (b.top + b.bottom) / 2;

/** Index of the box to go to from `from`, or -1 at the edge. */
export function nextBox(from: Box, boxes: Box[], dir: Dir): number {
  const sign = dir === 'left' || dir === 'up' ? -1 : 1;
  const all = boxes.map((b, i) => ({ b, i }));
  if (dir === 'left' || dir === 'right') {
    // the same row: its middle is level with this box
    const row = all.filter(({ b }) => midY(b) > from.top && midY(b) < from.bottom && (midX(b) - midX(from)) * sign > 1);
    return row.sort((a, b) => (midX(a.b) - midX(b.b)) * sign)[0]?.i ?? -1;
  }
  const gap = (b: Box) => (dir === 'down' ? b.top - from.bottom : from.top - b.bottom);
  const beyond = all.filter(({ b }) => gap(b) > -12); // a lifted card reaches a little into its neighbours
  const near = Math.min(...beyond.map(({ b }) => gap(b)));
  const row = beyond.filter(({ b }) => gap(b) < near + 24);
  return row.sort((a, b) => Math.abs(midX(a.b) - midX(from)) - Math.abs(midX(b.b) - midX(from)))[0]?.i ?? -1;
}

const PAGE = ':is(.top input, .top button, .filters button, .hero button, .shelf .g, .empty button)';
const IN_DIALOG = ':is(a[href], button, input, select, textarea, [tabindex="0"])';
const shown = (e: HTMLElement) => e.getClientRects().length > 0;
const dialog = () =>
  [...document.querySelectorAll<HTMLElement>('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]')].at(-1);

/** Focus the next control that way. False when there is none. */
function move(dir: Dir, pad = false): boolean {
  const box = dialog();
  const els = [...(box ?? document).querySelectorAll<HTMLElement>(box ? IN_DIALOG : PAGE)].filter(shown);
  const at = document.activeElement as HTMLElement | null;
  let to: HTMLElement | undefined;
  if (at && at !== document.body && at !== box && els.includes(at)) {
    const rest = els.filter((e) => e !== at);
    to =
      rest[
        nextBox(
          at.getBoundingClientRect(),
          rest.map((e) => e.getBoundingClientRect()),
          dir,
        )
      ];
  } else if (dir === 'down' || dir === 'right' || pad) {
    // nothing chosen yet: Play in the hero, else the first card on screen
    const start = els.filter((e) => box || e.matches('.hero .btn, .g'));
    to = start.find((e) => e.getBoundingClientRect().top >= 0) ?? start[0];
  }
  if (!to) return false;
  if (pad) document.documentElement.dataset.pad = ''; // show the ring even if the mouse was used last
  to.focus();
  return true;
}

const KEYS: Record<string, Dir> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

/** Arrow keys on the page. Not in a dialog (the screenshots use them) and not where they already mean something. */
function onKey(e: KeyboardEvent) {
  const dir = KEYS[e.key];
  if (!dir || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || dialog()) return;
  const t = e.target as HTMLElement;
  if (t.matches('textarea, select, [role="combobox"], [contenteditable="true"]')) return;
  if (t.matches('input') && dir !== 'down') return;
  // from a search straight to its first result
  const first = t instanceof HTMLInputElement && t.value ? document.querySelector<HTMLElement>('.shelf .g') : null;
  if (first) return void (e.preventDefault(), first.focus());
  if (move(dir)) e.preventDefault();
}

/** What a pad asks for: a direction, `ok` (A) or `back` (B). Standard mapping. */
export type PadAct = Dir | 'ok' | 'back';
type PadLike = { buttons: readonly { pressed: boolean }[]; axes: readonly number[]; connected: boolean };
const STICK = 0.6;
export function padAct(p: PadLike): PadAct | null {
  const on = (i: number) => p.buttons[i]?.pressed;
  const [x = 0, y = 0] = p.axes;
  if (on(0)) return 'ok';
  if (on(1)) return 'back';
  const flat = Math.abs(x) > Math.abs(y);
  if (on(12) || (!flat && y < -STICK)) return 'up';
  if (on(13) || (!flat && y > STICK)) return 'down';
  if (on(14) || (flat && x < -STICK)) return 'left';
  if (on(15) || (flat && x > STICK)) return 'right';
  return null;
}

/** Turns samples into steps: once on press, then a direction repeats while it is held. A and B never repeat, and what is
 *  already held at the start (the button that closed the game) does nothing until it is let go. */
export function padSteps(first: PadAct | null, delay = 400, every = 130) {
  let held = first;
  let next = Infinity;
  return (act: PadAct | null, now: number): PadAct | null => {
    if (act !== held) {
      held = act;
      next = act === 'ok' || act === 'back' ? Infinity : now + delay;
      return act;
    }
    if (!act || now < next) return null;
    next = now + every;
    return act;
  };
}

const POLL_MS = 33;
const pads = () => (navigator.getGamepads?.() ?? []).filter((p): p is Gamepad => !!p?.connected && p.mapping === 'standard');
const readPads = () => pads().map(padAct).find(Boolean) ?? null;

/** Arrow keys and controllers for as long as the Library is open. Nothing runs without a controller, and nothing while
 *  the page is hidden or another window has the keyboard. */
export function libraryNav(): () => void {
  let timer: ReturnType<typeof setInterval> | undefined;
  const stop = () => (clearInterval(timer), (timer = undefined));
  const sync = () => {
    stop();
    if (document.hidden || !document.hasFocus() || !pads().length) return;
    const step = padSteps(readPads());
    timer = setInterval(() => {
      const act = step(readPads(), performance.now());
      if (!act) return;
      const at = document.activeElement as HTMLElement | null;
      if (act === 'ok') at?.click();
      else if (act === 'back')
        (at ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      else move(act, true);
    }, POLL_MS);
  };
  const mouse = () => delete document.documentElement.dataset.pad;
  const evs: [EventTarget, string, EventListener][] = [
    [window, 'keydown', onKey as EventListener],
    [window, 'pointerdown', mouse],
    ...['gamepadconnected', 'gamepaddisconnected', 'focus', 'blur'].map((n) => [window, n, sync] as [EventTarget, string, EventListener]),
    [document, 'visibilitychange', sync],
  ];
  for (const [t, n, f] of evs) t.addEventListener(n, f);
  sync();
  return () => {
    stop();
    mouse();
    for (const [t, n, f] of evs) t.removeEventListener(n, f);
  };
}
