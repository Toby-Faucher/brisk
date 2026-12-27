import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import '../styles/tokens.css';
import '../styles/base.css';
import '../themes/index.css';
import { PAD } from '../lib/padnav';
import History from '../modules/history/History.svelte';
import Home from '../modules/home/Home.svelte';
import Library from '../modules/library/Library.svelte';
import Machines from '../modules/machines/Machines.svelte';
import Settings from '../modules/settings/Settings.svelte';
import { api, type Game, type SessionRec } from '../state/api';
import { games } from '../state/games';
import type { Machine } from '../state/machines';
import { notes, notesLoaded } from '../state/notes';
import { DEFAULTS, settings } from '../state/settings';
import { until } from '../test/frames';
import { testGame } from '../test/game';
import ShellHarness from '../test/ShellHarness.svelte';

let pressed: number[] = [];
let plugged = true;
let reads = 0;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function tap(...bs: number[]) {
  for (const b of bs) {
    pressed = [b];
    await wait(80); // two looks at the pad
    pressed = [];
    await wait(80);
  }
}
const at = () => document.activeElement as HTMLElement;
const name = () => at().querySelector('.name')?.textContent ?? at().getAttribute('aria-label') ?? at().textContent?.trim();
const inDock = () => !!at().closest('.side');

const list: Game[] = [
  ...Array.from({ length: 30 }, (_, i) => testGame({ appid: 100 + i, name: `Here ${i}`, playtimeMin: 900 - i, lastPlayed: 9000 - i })),
  ...Array.from({ length: 12 }, (_, i) => testGame({ appid: 200 + i, name: `There ${i}`, installed: false, playtimeMin: 90 })),
];
const session = (i: number) =>
  ({
    appid: 100,
    gameId: '100',
    name: `Session ${i}`,
    started: 1e12 - i * 1e7,
    ended: 1e12 - i * 1e7 + 1e6,
    host: 'den',
    preset: 'auto',
    codec: 'h264',
    bitrateKbps: 1,
    stats: null,
  }) as unknown as SessionRec;
const machine = (id: string, state: Machine['state']) =>
  ({ id, name: id, state, canPower: true, sunshine: null, host: null, url: '', rttMs: null, vm: null }) as unknown as Machine;

beforeEach(async () => {
  await page.viewport(1280, 800);
  pressed = [];
  plugged = true;
  reads = 0;
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.spyOn(navigator, 'getGamepads').mockImplementation(() => {
    reads++;
    if (!plugged) return [null, null, null, null];
    const buttons = Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) }));
    return [{ id: 'pad', index: 0, connected: true, mapping: 'standard', buttons, axes: [0, 0, 0, 0] } as unknown as Gamepad];
  });
  settings.set({ ...DEFAULTS, ui: 'bento', mode: 'dark', shaders: false });
  notes.set({ tags: {}, games: {} });
  notesLoaded.set(true);
  games.set({ games: list, ownedAvailable: true });
  vi.spyOn(api, 'games').mockResolvedValue({ games: list, ownedAvailable: true });
  vi.spyOn(api, 'notes').mockResolvedValue({ tags: {}, games: {} });
  vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
  vi.spyOn(api, 'sessions').mockResolvedValue({ sessions: Array.from({ length: 9 }, (_, i) => session(i)) });
  vi.spyOn(api, 'session').mockResolvedValue({ session: session(0), series: [] });
  vi.spyOn(api, 'machines').mockResolvedValue({ machines: [machine('den', 'unreachable'), machine('attic', 'off')] });
});
afterEach(() => {
  localStorage.clear(); // the next test file starts with the settings of a new browser
  history.replaceState(null, '', location.pathname);
  vi.restoreAllMocks();
});

describe('a controller on the pages', () => {
  it('Home: every control can be reached, then the dock, and back to where it was', async () => {
    await render(ShellHarness, { props: { path: '/', page: Home } });
    await until(() => !!document.querySelector('.bento:not([data-hold])') && document.querySelectorAll('.mini').length === 4);
    await tap(PAD.DOWN);
    expect(at().closest('main')).not.toBeNull();
    const want = [...document.querySelectorAll<HTMLElement>('main :is(a[href], button:not(:disabled, .grip))')];
    const seen = new Set<Element>();
    // from each control in all four directions
    for (const todo = [at()]; todo.length; ) {
      const from = todo.pop()!;
      if (seen.has(from) || !want.includes(from)) continue;
      seen.add(from);
      for (const d of [PAD.DOWN, PAD.UP, PAD.LEFT, PAD.RIGHT]) {
        from.focus();
        await tap(d);
        todo.push(at());
      }
    }
    expect(want.filter((e) => !seen.has(e)).map((e) => e.outerHTML.slice(0, 80))).toEqual([]);

    const left = want.at(-1)!;
    left.focus();
    for (let i = 0; i < 6 && !inDock(); i++) await tap(PAD.DOWN);
    expect(at().getAttribute('aria-current')).toBe('page');
    await tap(PAD.RIGHT);
    expect(inDock()).toBe(true);
    expect(at().getAttribute('aria-current')).toBeNull();
    await tap(PAD.UP);
    expect(at().closest('main')).not.toBeNull();
  }, 60_000);

  it('B goes to the dock and back to the same control; A follows the link once', async () => {
    await render(ShellHarness, { props: { path: '/history', page: History } });
    await expect.poll(() => document.querySelectorAll('a.fill').length).toBe(9);
    await tap(PAD.DOWN, PAD.RIGHT);
    expect(name()).toMatch(/^Session 1/);
    await tap(PAD.B);
    expect(name()).toBe('History');
    await tap(PAD.B);
    expect(name()).toMatch(/^Session 1/);
    await tap(PAD.B, PAD.LEFT);
    const went = vi.fn((e: Event) => e.preventDefault());
    at().addEventListener('click', went);
    pressed = [PAD.A];
    await wait(900); // held: still one press
    pressed = [];
    expect(went).toHaveBeenCalledOnce();
  });

  it('History: A opens a session, B goes back to it in the list', async () => {
    await render(ShellHarness, { props: { path: '/history', page: History } });
    await expect.poll(() => document.querySelectorAll('a.fill').length).toBe(9);
    await tap(PAD.DOWN, PAD.RIGHT, PAD.A);
    await expect.element(page.getByRole('button', { name: 'History' })).toBeInTheDocument();
    await tap(PAD.B);
    await expect.poll(name).toMatch(/^Session 1/);
  });

  it('Machines: from card to card, down to its buttons, and B closes the details', async () => {
    await render(ShellHarness, { props: { path: '/machines', page: Machines } });
    await expect.element(page.getByRole('button', { name: 'Open attic details' })).toBeInTheDocument();
    await userEvent.hover(document.querySelector('.card.hc h4')!); // a card under the mouse is lifted: still the same row
    await tap(PAD.DOWN);
    expect(name()).toBe('Open den details');
    await tap(PAD.RIGHT);
    expect(name()).toBe('Open attic details');
    await tap(PAD.A);
    await expect.element(page.getByRole('dialog')).toBeInTheDocument();
    await tap(PAD.DOWN);
    expect(at().closest('[role="dialog"]')).not.toBeNull();
    await tap(PAD.B);
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
    await expect.poll(name).toBe('Open attic details');
    await tap(PAD.DOWN);
    expect(at().closest('.actions'), at().outerHTML).not.toBeNull();
  });

  it('the machine menu in the dock: A opens it, up and down move in it, B closes it', async () => {
    await render(ShellHarness, { props: { path: '/machines', page: Machines } });
    await expect.element(page.getByRole('button', { name: 'Open attic details' })).toBeInTheDocument();
    await tap(PAD.B);
    for (let i = 0; i < 8; i++) await tap(PAD.RIGHT);
    expect(at().classList.contains('pill')).toBe(true);
    await tap(PAD.A);
    await expect.element(page.getByRole('menu')).toBeInTheDocument();
    const first = name();
    await tap(PAD.DOWN);
    expect(at().getAttribute('role')).toMatch(/^menuitem/);
    expect(name()).not.toBe(first);
    await tap(PAD.B);
    await expect.element(page.getByRole('menu')).not.toBeInTheDocument();
    expect(at().classList.contains('pill')).toBe(true);
  });

  it('Library: the shoulder buttons go from shelf to shelf, once per press', async () => {
    await render(ShellHarness, { props: { path: '/library', page: Library } });
    const shelf = () => at().closest<HTMLElement>('.shelf')?.dataset.shelf;
    await expect.poll(() => document.querySelectorAll('.shelf .g').length).toBeGreaterThan(10);
    const shelves = [...document.querySelectorAll<HTMLElement>('.shelf')].map((s) => s.dataset.shelf);
    expect(shelves.length).toBeGreaterThan(1);
    await tap(PAD.RB);
    for (const [i, s] of shelves.entries()) {
      if (i || at().closest('.hero')) await tap(PAD.RB);
      expect(shelf()).toBe(s);
    }
    await tap(PAD.RB); // the last one: stays
    expect(shelf()).toBe(shelves.at(-1));
    pressed = [PAD.LB];
    await wait(900); // held
    pressed = [];
    await wait(80);
    expect(shelf()).toBe(shelves.at(-2));
    for (let i = 0; i < shelves.length; i++) await tap(PAD.LB);
    expect(at().closest('.hero')).not.toBeNull();
  });

  it('Library: a shelf that is scrolled sideways is entered at a card in view', async () => {
    await render(ShellHarness, { props: { path: '/library', page: Library } });
    await expect.poll(() => document.querySelectorAll('[data-shelf="Installed"] .g').length).toBeGreaterThan(5);
    const row = document.querySelector('[data-shelf="Installed"] .row')!;
    row.scrollLeft = 1500;
    // The cards for the new place are mounted once a frame has drawn, which on a loaded machine takes a while.
    const first = () => row.querySelector('.g .name')?.textContent;
    await until(() => first() !== 'Here 0');
    expect(first()).not.toBe('Here 0');
    document.querySelector<HTMLElement>('.hero .btn')!.focus();
    await tap(PAD.RB);
    expect(at().closest('[data-shelf="Installed"]')).not.toBeNull();
    expect(at().getBoundingClientRect().left).toBeGreaterThanOrEqual(row.getBoundingClientRect().left);
    expect(row.scrollLeft).toBeGreaterThan(1300);
  });

  describe("Library: a shelf's Show all", () => {
    const shelf = (s = 'Installed') => document.querySelector<HTMLElement>(`[data-shelf="${s}"]`)!;
    const toggle = () => shelf().querySelector<HTMLElement>('.more')!;
    const inView = () => {
      const r = at().getBoundingClientRect();
      return r.right > 0 && r.left < innerWidth && r.bottom > 0 && r.top < innerHeight;
    };
    /** The Library with the focus on the first card of the Installed shelf. */
    async function open(shown: Game[] = list) {
      games.set({ games: shown, ownedAvailable: true });
      vi.spyOn(api, 'games').mockResolvedValue({ games: shown, ownedAvailable: true });
      await render(ShellHarness, { props: { path: '/library', page: Library } });
      await expect.poll(() => shelf()?.querySelectorAll('.g').length ?? 0).toBeGreaterThan(5);
      shelf().querySelector<HTMLElement>('.g')!.focus();
    }

    it('Y opens and closes it, on the game that was chosen', async () => {
      await open();
      await tap(PAD.RIGHT, PAD.RIGHT, PAD.Y);
      await expect.poll(() => shelf().querySelector('.grid')).not.toBeNull();
      expect(name()).toBe('Here 2');
      expect(toggle().getAttribute('aria-expanded')).toBe('true');
      expect(toggle().textContent).toContain('Show less');
      await tap(PAD.Y);
      await expect.poll(() => shelf().querySelector('.row')).not.toBeNull();
      expect(name()).toBe('Here 2');
      expect(shelf().querySelector<HTMLElement>('.row')!.scrollLeft).toBe(0);
    });

    it('closing it far down the list brings the row to that game', async () => {
      await open();
      await tap(PAD.Y);
      await expect.poll(() => shelf().querySelector('.grid')).not.toBeNull();
      shelf().querySelectorAll<HTMLElement>('.g')[25].focus();
      await tap(PAD.Y);
      await expect.poll(() => shelf().querySelector('.row')).not.toBeNull();
      await expect.poll(name).toBe('Here 25');
      expect(shelf().querySelector<HTMLElement>('.row')!.scrollLeft).toBeGreaterThan(1000);
      expect(inView()).toBe(true);
    });

    it('the d-pad passes the button by, and Y away from a shelf does nothing', async () => {
      await open();
      const stops: Element[] = [];
      for (const d of [PAD.UP, PAD.DOWN, PAD.DOWN, PAD.UP, PAD.UP]) {
        await tap(d);
        stops.push(at());
      }
      expect(stops.filter((e) => e.matches('.more, .chev'))).toEqual([]);
      expect(stops.some((e) => e.closest('.hero'))).toBe(true);
      document.querySelector<HTMLElement>('.hero .btn')!.focus();
      await tap(PAD.Y);
      await tap(PAD.B, PAD.Y); // in the dock
      expect(document.querySelector('.shelf .grid')).toBeNull();
    });

    it('its Y shows on the shelf with the focus, only for a controller', async () => {
      await open();
      const keys = () => [...document.querySelectorAll<HTMLElement>('.more .key')].filter((e) => e.getClientRects().length > 0);
      await tap(PAD.RIGHT);
      expect(keys().map((e) => e.closest<HTMLElement>('.shelf')!.dataset.shelf)).toEqual(['Installed']);
      await expect.element(page.getByRole('button', { name: 'Show all' }).first()).toBeInTheDocument(); // not "YShow all"
      await userEvent.click(document.querySelector('main')!);
      shelf().querySelector<HTMLElement>('.g')!.focus();
      expect(keys()).toEqual([]);
    });

    it('a long list: the d-pad reaches "Show more", and A goes on to the games it adds', async () => {
      await open(Array.from({ length: 130 }, (_, i) => testGame({ appid: 300 + i, name: `Big ${i}`, playtimeMin: 900 - i })));
      await tap(PAD.Y);
      await expect.poll(() => shelf().querySelectorAll('.grid .g').length).toBe(60);
      shelf().querySelectorAll<HTMLElement>('.grid .g')[59].focus();
      await tap(PAD.DOWN);
      expect(at().textContent).toBe('Show 60 more');
      await tap(PAD.A);
      await expect.poll(name).toBe('Big 60');
      expect(shelf().querySelectorAll('.grid .g').length).toBe(120);
      // closing and opening again keeps the game, past the first page too
      shelf().querySelectorAll<HTMLElement>('.grid .g')[70].focus();
      await tap(PAD.Y);
      await expect.poll(name).toBe('Big 70');
      await tap(PAD.Y);
      await expect.poll(() => shelf().querySelector('.grid')).not.toBeNull();
      await expect.poll(name).toBe('Big 70');
    });
  });

  it('Library: the sort list opens with A, and B closes only the list', async () => {
    await render(ShellHarness, { props: { path: '/library', page: Library } });
    const sort = page.getByRole('combobox', { name: 'Sort games' });
    (sort.element() as HTMLElement).focus();
    await tap(PAD.A);
    await expect.element(page.getByRole('option', { name: 'A-Z' })).toBeInTheDocument();
    await tap(PAD.B);
    await expect.element(page.getByRole('option', { name: 'A-Z' })).not.toBeInTheDocument();
    expect(inDock()).toBe(false);
    await tap(PAD.A);
    await expect.element(page.getByRole('option', { name: 'A-Z' })).toBeInTheDocument();
    await tap(PAD.DOWN, PAD.A);
    await expect.element(sort).toHaveTextContent('A-Z');
  });
});

describe('when the pad is left alone', () => {
  const quiet = async () => {
    const n = reads;
    await wait(300);
    return reads - n;
  };

  it('on the stream page', async () => {
    await render(ShellHarness, { props: { path: '/stream' } });
    expect(await quiet()).toBe(0);
    window.dispatchEvent(new Event('gamepadconnected'));
    window.dispatchEvent(new Event('focus'));
    expect(await quiet()).toBe(0);
    await tap(PAD.DOWN, PAD.A);
    expect(at()).toBe(document.body);
  });

  it('without a controller, until one is connected', async () => {
    plugged = false;
    await render(ShellHarness, { props: { path: '/history', page: History } });
    expect(await quiet()).toBe(0);
    plugged = true;
    window.dispatchEvent(new Event('gamepadconnected'));
    expect(await quiet()).toBeGreaterThan(3);
    plugged = false;
    window.dispatchEvent(new Event('gamepaddisconnected'));
    expect(await quiet()).toBe(0);
  });

  it('after the page is gone', async () => {
    const r = await render(ShellHarness, { props: { path: '/history', page: History } });
    expect(await quiet()).toBeGreaterThan(3);
    await r.unmount();
    expect(await quiet()).toBe(0);
  });

  it("in Settings' controller tabs, which it does not go into", async () => {
    await render(ShellHarness, { props: { path: '/settings', page: Settings } });
    (page.getByRole('tab', { name: 'General' }).element() as HTMLElement).focus();
    await tap(PAD.RIGHT, PAD.RIGHT);
    expect(name()).toBe('Launch');
    await userEvent.click(page.getByRole('tab', { name: 'Controller' }));
    await tap(PAD.LEFT, PAD.B);
    expect(name()).toBe('Controller');
  });
});
