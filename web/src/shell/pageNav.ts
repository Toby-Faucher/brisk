// A controller on the app's own pages, and the arrow keys in the Library. Both go by where things are on screen: left and
// right along a row, up and down to the next row. The stream page is not one of these pages: there the pad is the game's
// (Shell.svelte never starts this on /stream).
import { livePads, nextBox, padDone, padFocus, watchPads, type Dir } from '../lib/padnav';

const CONTROL = ':is(a[href], button, input, select, textarea, [tabindex="0"]):not(:disabled, [data-nopad])';
/** Tabs and radio buttons are one Tab stop, with the others at tabindex -1; a controller goes to each of them. */
const SKIP = '[tabindex="-1"]:not([role="tab"], [role="radio"])';
/** What the page has besides its content: a drag handle only works with a mouse or keys, and the buttons in a shelf's
 *  heading and a card's Quit would sit between the cards (Y works "Show all"; a game's panel has Quit too). */
const ASIDE = '.grip, .shelf :not(.g, .page)';
const PAGE = `main ${CONTROL}, .wake button, .toasts button`;
const LIBRARY = ':is(.top input, .top button, .filters button, .hero button, .shelf .g, .shelf .page, .empty button)';
const DOCK = '.side :is(a.nav, .pill)';
const START = '.hero .btn, .g';
const NOTE = '.toasts .update button';

const all = (sel: string, root: ParentNode = document) =>
  [...root.querySelectorAll<HTMLElement>(sel)].filter((e) => e.getClientRects().length > 0 && !e.matches(SKIP));
const dialog = () =>
  [...document.querySelectorAll<HTMLElement>('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]')].at(-1);
/** An open dropdown or machine menu: it has its own arrow keys, so it gets those. */
const popup = () => document.querySelector('[role="listbox"][data-state="open"], .side [role="menu"]');
const focused = () => {
  const at = document.activeElement as HTMLElement | null;
  return at === document.body ? null : at;
};
const next = (at: HTMLElement, els: HTMLElement[], dir: Dir): HTMLElement | undefined => {
  const rest = els.filter((e) => e !== at);
  // A machine card's button is one hidden pixel. Sideways the card counts, or one lifted by the mouse is in no one's row.
  const flat = dir === 'left' || dir === 'right';
  const box = (e: HTMLElement) => ((flat && e.matches('.fill') && e.closest('.card')) || e).getBoundingClientRect();
  return rest[nextBox(box(at), rest.map(box), dir)];
};
const onScreen = (els: HTMLElement[]) => els.find((e) => e.getBoundingClientRect().top >= 0) ?? els[0];
/** Nothing chosen yet: Play in the hero, else the first card on screen; on a page without those, its first control. */
const start = (els: HTMLElement[]) => {
  const best = els.filter((e) => e.matches(START));
  return onScreen(best.length ? best : els.filter((e) => !e.matches('input')));
};

const KEYS: Record<string, Dir> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

/** Arrow keys in the Library. Not in a dialog (the screenshots use them) and not where they already mean something. */
function onKey(e: KeyboardEvent) {
  const dir = KEYS[e.key];
  if (!dir || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || dialog()) return;
  const t = e.target as HTMLElement;
  if (t.matches('textarea, select, [role="combobox"], [contenteditable="true"]')) return;
  if (t.matches('input') && dir !== 'down') return;
  const els = all(LIBRARY);
  const at = focused();
  let to: HTMLElement | undefined;
  if (t instanceof HTMLInputElement && t.value) to = document.querySelector<HTMLElement>('.shelf .g') ?? undefined; // from a search straight to its first result
  if (!to && at && els.includes(at)) to = next(at, els, dir);
  else if (!to && (dir === 'down' || dir === 'right')) to = onScreen(els.filter((x) => x.matches(START)));
  if (to) e.preventDefault(), to.focus();
}
export function libraryKeys(): () => void {
  window.addEventListener('keydown', onKey);
  return () => window.removeEventListener('keydown', onKey);
}

const send = (key: string) =>
  (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
const ARROW: Record<Dir, string> = { left: 'ArrowLeft', right: 'ArrowRight', up: 'ArrowUp', down: 'ArrowDown' };
const BACK: Record<Dir, Dir> = { left: 'right', right: 'left', up: 'down', down: 'up' };

/** A controller on every page but the stream: d-pad or left stick moves (and repeats while held), A presses, B is Escape,
 *  and with nothing to close or go back to it goes between the page and the navigation. The shoulder buttons go from shelf to
 *  shelf, and Y opens or closes "Show all" on the shelf with the focus. */
export function pageNav(): () => void {
  let left: HTMLElement | null = null; // where the page was left for the navigation
  let under: HTMLElement | null = null; // and where it was left for the update notice

  const page = () => all(PAGE).filter((e) => !e.matches(ASIDE));
  const toDock = () => {
    const els = all(DOCK);
    const to = els.find((e) => e.ariaCurrent === 'page') ?? els[0];
    if (!to) return;
    left = focused();
    padFocus(to);
  };
  const toPage = () => {
    const els = page();
    const to = left && els.includes(left) ? left : start(els);
    if (to) padFocus(to);
  };
  /** The way from the page to the navigation: down to a dock, left to a sidebar. */
  const dockSide = (): Dir => {
    const r = document.querySelector('.side')?.getBoundingClientRect();
    if (!r) return 'down';
    if (r.width > r.height) return r.top > innerHeight / 2 ? 'down' : 'up';
    return r.left < innerWidth / 2 ? 'left' : 'right';
  };

  function move(dir: Dir) {
    if (popup()) return void send(ARROW[dir]);
    const box = dialog();
    const at = focused();
    if (!box && at?.closest('.side')) {
      const to = next(at, all(DOCK), dir);
      // From a dock at the bottom up, or past the end of a side or top bar: the update notice, so that a long page does
      // not have to be walked to its end to get there.
      const note = !to && dir === (dockSide() === 'down' ? 'up' : 'down') ? all(NOTE)[0] : undefined;
      if (note) (under = left), padFocus(note);
      else if (dir === BACK[dockSide()]) toPage();
      else if (to) padFocus(to);
      return;
    }
    const els = box ? all(CONTROL, box) : page();
    if (!at || !els.includes(at)) {
      const to = box ? els[0] : start(els);
      if (to) padFocus(to);
      else if (!box) toDock(); // a page with nothing to press
      return;
    }
    // The update notice floats over the page, so where it is says nothing: the page's own controls come first, down past
    // the last of them is the notice, and up from it is the control that was left.
    const inNote = !!at.closest('.update');
    let to = inNote && dir === 'up' && under?.isConnected ? under : next(at, inNote ? els : els.filter((e) => !e.closest('.update')), dir);
    if (!to && !inNote && !box && dir === 'down') {
      to = all(NOTE)[0];
      if (to) under = at;
    }
    if (to) padFocus(to);
    else if (!box && dir === dockSide()) toDock();
  }

  function press() {
    const at = focused();
    if (popup()) return at?.matches('[role^="menuitem"]') ? at.click() : void send('Enter');
    if (!at || at === dialog()) return move('down'); // nothing chosen yet: show where we are first
    if (at.matches('[aria-haspopup="listbox"]')) return void send('Enter'); // a dropdown opens on a key, not on a click
    // the tab last used there may be one that reads the pad itself, with no way out
    if (at.matches('.side a[href="/settings"]')) (at as HTMLAnchorElement).hash = 'general';
    at.click();
  }

  function back() {
    const at = focused();
    const typed = at instanceof HTMLInputElement && !!at.value && at.type === 'search';
    const busy = popup() || dialog() || typed;
    if (!send('Escape') || busy) return;
    if (at?.closest('.side')) return toPage();
    const up = page().find((e) => e.matches('.top .back')); // one session in History: back to the list
    if (up) up.click();
    else toDock();
  }

  /** The next stop above or below: the hero, then each shelf at its first card in view. */
  function jump(by: -1 | 1) {
    if (popup() || dialog()) return;
    const stops = [...document.querySelectorAll<HTMLElement>('main :is(.hero, .shelf)')];
    if (!stops.length) return;
    const at = focused();
    const inPage = at?.closest('main') ? at : left;
    const mine = stops.findIndex((s) => s.contains(inPage));
    let to = mine + by;
    if (mine < 0) {
      const y = inPage?.isConnected ? inPage.getBoundingClientRect().top : 0;
      const below = stops.findIndex((s) => s.getBoundingClientRect().top >= y);
      to = by > 0 ? (below < 0 ? stops.length - 1 : below) : (below < 0 ? stops.length : below) - 1;
    }
    const stop = stops[to];
    if (!stop) return;
    const edge = (stop.querySelector('.row') ?? stop).getBoundingClientRect().left;
    const els = all(START, stop);
    const card = els.find((e) => e.getBoundingClientRect().left >= edge) ?? els[0];
    if (card) padFocus(card);
  }

  /** "Show all" or "Show less", whichever the shelf with the focus has. The d-pad passes that button by. */
  function showAll() {
    if (popup() || dialog()) return;
    focused()?.closest('.shelf')?.querySelector<HTMLElement>('.more')?.click();
  }

  const stop = watchPads(
    (a) => {
      if (document.querySelector('[data-own-pad]')) return; // Settings' controller pages read the pad themselves
      if (a.type === 'move') move(a.dir);
      else if (a.type === 'press') press();
      else if (a.type === 'close') back();
      else if (a.type === 'jump') jump(a.by);
      else if (a.type === 'y') showAll();
    },
    { repeat: true, pads: () => livePads().filter((p) => (p as Gamepad | null)?.mapping === 'standard') },
  );
  window.addEventListener('pointerdown', padDone);
  return () => {
    stop();
    window.removeEventListener('pointerdown', padDone);
    padDone();
  };
}
