import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { api, type Game } from '../../state/api';
import { games, gamesFailed } from '../../state/games';
import { notes, notesLoaded } from '../../state/notes';
import Library from './Library.svelte';
import Toasts from '../../shell/Toasts.svelte';
import { testGame } from '../../test/game';
import { until } from '../../test/frames';
import ShellHarness from '../../test/ShellHarness.svelte';

const g = (appid: number, name: string, o: Partial<Game> = {}): Game => testGame({ appid, name, playtimeMin: 100, ...o });
const list = [
  g(1, 'Alpha', { playtimeMin: 300, achUnlocked: 9, achTotal: 10 }),
  g(2, 'Bravo', { playtimeMin: 200 }),
  g(3, 'Charlie', { installed: false, playtimeMin: 5, coop: true }),
];

afterEach(() => {
  vi.restoreAllMocks();
  history.replaceState(null, '', location.pathname);
});
beforeEach(() => {
  notes.set({ tags: {}, games: {} });
  notesLoaded.set(true);
  games.set({ games: list, ownedAvailable: true });
  gamesFailed.set(false);
  vi.spyOn(api, 'games').mockResolvedValue({ games: list, ownedAvailable: true });
  vi.spyOn(api, 'notes').mockResolvedValue({ tags: {}, games: {} });
  vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
  vi.spyOn(api, 'gameInfo').mockResolvedValue({
    available: false,
    description: '',
    genres: [],
    controller: null,
    singleplayer: false,
    coop: false,
    remotePlayTogether: false,
    release: null,
    metacritic: null,
    screenshots: [],
  });
  vi.spyOn(api, 'gameAchievements').mockResolvedValue({ available: false, unlocked: 0, total: 0, list: [] });
  vi.spyOn(api, 'gameNews').mockResolvedValue({ items: [] });
  vi.spyOn(api, 'gameLocal').mockResolvedValue({ screenshots: [], saves: null });
});

describe('Library', () => {
  it('Surprise me opens the panel of a game that matches the active filter', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.99);
    await render(Library);
    await userEvent.click(page.getByRole('button', { name: 'Installed', exact: true }));
    await userEvent.click(page.getByRole('button', { name: 'Surprise me' }));
    // Installed shows Alpha and Bravo only; the last one is picked, never Charlie
    await expect.element(page.getByRole('dialog').getByText('Bravo', { exact: true })).toBeInTheDocument();
  });

  it('Enter in the search opens the first result with Play focused, and starts nothing', async () => {
    const start = vi.spyOn(api, 'startStream');
    await render(Library);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'bra');
    await userEvent.keyboard('{Enter}');
    await expect.element(page.getByRole('dialog').getByText('Bravo', { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Play', exact: true })).toHaveFocus();
    expect(start).not.toHaveBeenCalled();
  });

  it('arrow keys walk the cards, and leave the search box alone except down', async () => {
    await render(Library);
    await expect.element(page.getByRole('button', { name: /^Alpha/ }).first()).toBeInTheDocument();
    const focus = () => document.activeElement?.querySelector('.name')?.textContent ?? document.activeElement?.getAttribute('aria-label');
    await userEvent.keyboard('{ArrowDown}');
    expect(focus()).toBe('Alpha');
    await userEvent.keyboard('{ArrowRight}');
    expect(focus()).toBe('Bravo');
    await userEvent.click(page.getByRole('searchbox', { name: 'Search games' }));
    await userEvent.keyboard('{ArrowRight}');
    expect(focus()).toBe('Search games');
    await userEvent.keyboard('{ArrowDown}');
    expect(focus()).not.toBe('Search games');
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'bra');
    await userEvent.keyboard('{ArrowDown}');
    expect(focus()).toBe('Bravo');
  });

  it('Surprise me says why when nothing matches', async () => {
    await render(Library);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'zzz');
    const b = page.getByRole('button', { name: 'Surprise me' });
    await expect.element(b).toHaveAttribute('aria-disabled', 'true');
    await expect.element(b).toHaveAttribute('title', 'No game matches the current filters');
  });

  it('opens with the tag filter from ?tag=', async () => {
    history.replaceState(null, '', '?tag=auto-coop');
    await render(Library);
    await expect.element(page.getByRole('button', { name: /^Co-op 1$/ })).toHaveAttribute('aria-pressed', 'true');
    expect(page.getByRole('button', { name: /^Alpha/ }).elements()).toHaveLength(0);
  });

  it('opens with one of your tags from ?tag=', async () => {
    const mine = {
      tags: { mine: { name: 'Mine', color: 'red' as const, symbol: 'star', note: '' } },
      games: { 2: { note: '', tags: ['mine'] } },
    };
    notes.set(mine);
    vi.spyOn(api, 'notes').mockResolvedValue(mine);
    history.replaceState(null, '', '?tag=mine');
    await render(Library);
    await expect.element(page.getByRole('button', { name: 'Mine', exact: true })).toHaveAttribute('aria-pressed', 'true');
    expect(page.getByRole('button', { name: /^Alpha/ }).elements()).toHaveLength(0);
  });

  it('ignores an unknown ?tag=', async () => {
    history.replaceState(null, '', '?tag=nope');
    await render(Library);
    await expect.element(page.getByRole('button', { name: /^Co-op 1$/ })).toBeInTheDocument();
    for (const n of ['Alpha', 'Bravo', 'Charlie'])
      expect(page.getByRole('button', { name: new RegExp(`^${n}`) }).elements().length).toBeGreaterThan(0);
    await expect.element(page.getByRole('button', { name: /^Co-op 1$/ })).toHaveAttribute('aria-pressed', 'false');
  });

  it('keeps ?tag= in step with the chips (other params, hash and state stay)', async () => {
    history.replaceState({ k: 1 }, '', '?tag=auto-coop&x=1#h');
    await render(Library);
    const len = history.length;
    await userEvent.click(page.getByRole('button', { name: /^Co-op 1$/ }));
    expect(location.search).toBe('?x=1');
    await userEvent.click(page.getByRole('button', { name: /^Co-op 1$/ }));
    expect(location.search).toBe('?x=1&tag=auto-coop');
    expect(location.hash).toBe('#h');
    expect(history.state).toEqual({ k: 1 });
    expect(history.length).toBe(len);
  });

  it('lists smart tags that match with counts, and filters by one', async () => {
    await render(Library);
    await expect.element(page.getByRole('button', { name: /^Co-op 1$/ })).toBeInTheDocument();
    expect(page.getByRole('button', { name: /^Controller/ }).elements()).toHaveLength(0);
    await userEvent.click(page.getByRole('button', { name: /^Co-op 1$/ }));
    await expect.element(page.getByRole('button', { name: /^Charlie/ })).toBeInTheDocument();
    expect(page.getByRole('button', { name: /^Alpha/ }).elements()).toHaveLength(0);
  });

  it('orders the shelves: fortnight, Installed, Almost done, Backlog, Not installed', async () => {
    const two = list.map((x) => (x.appid === 2 ? { ...x, playtime2wkMin: 30 } : x));
    games.set({ games: two, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: two, ownedAvailable: true });
    await render(Library);
    await expect.element(page.getByRole('heading', { name: /^Backlog \d+$/ })).toBeInTheDocument();
    const order = [...document.querySelectorAll('.shelf h4 > span:first-child')].map((h) => h.textContent!.replace(/\s*\d+$/, '').trim());
    expect(order).toEqual(['Played this fortnight', 'Installed', 'Almost done', 'Backlog', 'Not installed']);
  });

  it('Installed goes by last played, never played after that; a search and a picked sort keep their own order', async () => {
    const four = [
      g(7, 'Most', { playtimeMin: 900, lastPlayed: 100 }),
      g(8, 'Never', { playtimeMin: 0 }),
      g(9, 'Latest', { playtimeMin: 10, lastPlayed: 300 }),
      g(10, 'On now', { playtimeMin: 5, lastPlayed: 200, running: true }),
    ];
    games.set({ games: four, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: four, ownedAvailable: true });
    await render(Library);
    const names = () => [...document.querySelectorAll('[data-shelf="Installed"] .g > .name')].map((e) => e.textContent);
    await expect.poll(names).toEqual(['On now', 'Latest', 'Most', 'Never']);
    await userEvent.click(page.getByRole('combobox', { name: 'Sort games' }));
    await userEvent.click(page.getByRole('option', { name: 'Most played' }));
    await expect.poll(names).toEqual(['On now', 'Most', 'Latest', 'Never']);
    await userEvent.click(page.getByRole('combobox', { name: 'Sort games' }));
    await userEvent.click(page.getByRole('option', { name: 'Default order' }));
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'e'); // Never, Latest
    await expect.poll(names).toEqual(['Latest', 'Never']);
  });

  it('the sort dropdown reorders the shelves', async () => {
    const two = [g(7, 'Zed', { playtimeMin: 900 }), g(8, 'Able', { playtimeMin: 800 })];
    games.set({ games: two, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: two, ownedAvailable: true });
    await render(Library);
    const names = () => [...document.querySelectorAll('.shelf .name')].map((e) => e.textContent);
    await expect.poll(names).toEqual(['Zed', 'Able']);
    await userEvent.click(page.getByRole('combobox', { name: 'Sort games' }));
    await userEvent.click(page.getByRole('option', { name: 'A-Z' }));
    await expect.poll(names).toEqual(['Able', 'Zed']);
    await expect.element(page.getByRole('combobox', { name: 'Sort games' })).toHaveTextContent('A-Z');
  });

  it('Backlog and Almost done shelves show only with no search, filter or tag', async () => {
    const shelf = (n: string) => page.getByRole('heading', { name: new RegExp(`^${n} \\d+$`) }).elements().length;
    await render(Library);
    await expect.element(page.getByRole('heading', { name: /^Backlog \d+$/ })).toBeInTheDocument();
    expect(shelf('Almost done')).toBe(1);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'a');
    await expect.poll(() => shelf('Backlog')).toBe(0);
    expect(shelf('Almost done')).toBe(0);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), '');
    await expect.poll(() => shelf('Backlog')).toBe(1);
    await userEvent.click(page.getByRole('button', { name: 'Installed', exact: true }));
    await expect.poll(() => shelf('Backlog')).toBe(0);
    expect(shelf('Almost done')).toBe(0);
    await userEvent.click(page.getByRole('button', { name: 'All', exact: true }));
    await expect.poll(() => shelf('Backlog')).toBe(1);
    await userEvent.click(page.getByRole('button', { name: /^Co-op 1$/ }));
    await expect.poll(() => shelf('Backlog')).toBe(0);
    expect(shelf('Almost done')).toBe(0);
  });

  it('Refresh library asks for fresh data, shows busy, then settles', async () => {
    let done!: (v: { games: Game[]; ownedAvailable: boolean }) => void;
    const spy = vi.spyOn(api, 'games').mockImplementation(() => new Promise((r) => (done = r)));
    await render(Library);
    spy.mockClear();
    const b = page.getByRole('button', { name: 'Refresh library' });
    await userEvent.click(b);
    expect(spy).toHaveBeenCalledWith(true);
    await expect.element(b).toHaveAttribute('aria-busy', 'true');
    await expect.element(b).toHaveAttribute('aria-disabled', 'true');
    done({ games: list, ownedAvailable: true });
    await expect.element(b).not.toHaveAttribute('aria-busy', 'true');
    await expect.element(b).not.toHaveAttribute('aria-disabled', 'true');
  });

  it('Refresh library toasts when it fails', async () => {
    const spy = vi.spyOn(api, 'games').mockRejectedValue(new Error('down'));
    await render(Library);
    await render(Toasts);
    spy.mockClear();
    await userEvent.click(page.getByRole('button', { name: 'Refresh library' }));
    await expect.element(page.getByText('Could not refresh the library')).toBeInTheDocument();
  });
});

describe('Library, coming back', () => {
  const leaveFor = (path: string) =>
    document.dispatchEvent(Object.assign(new Event('astro:before-swap'), { to: new URL(path, location.href) }));

  it('keeps the filter, the search and an opened shelf across another page', async () => {
    const many = Array.from({ length: 9 }, (_, i) => g(100 + i, `Game ${i}`));
    games.set({ games: many, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: many, ownedAvailable: true });
    const first = await render(Library);
    await userEvent.click(page.getByRole('button', { name: 'Installed', exact: true }));
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'game');
    await userEvent.click(page.getByRole('button', { name: 'Show all' }));
    leaveFor('/settings');
    first.unmount();

    const second = await render(Library);
    await expect.element(page.getByRole('searchbox', { name: 'Search games' })).toHaveValue('game');
    await expect.element(page.getByRole('button', { name: 'Installed', exact: true })).toHaveAttribute('aria-pressed', 'true');
    await expect.element(page.getByRole('button', { name: 'Show less' })).toBeInTheDocument();
    leaveFor(location.pathname); // the Library's own link: from the top again
    second.unmount();

    await render(Library);
    await expect.element(page.getByRole('searchbox', { name: 'Search games' })).toHaveValue('');
  });
});

describe('Library, by system', () => {
  const emu = (appid: number, name: string, emulator: string, system: string, o: Partial<Game> = {}) =>
    g(appid, name, { source: 'emu', emulator, system, ...o });
  const mixed = [
    ...list,
    emu(11, 'Kart', 'dolphin', 'wii', { coop: true }),
    emu(12, 'Racer', 'melonds', 'nds'),
    emu(13, 'Quest', 'new', 'ps2'),
  ];
  const use = (l: Game[]) => {
    games.set({ games: l, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: l, ownedAvailable: true });
  };
  const chips = () => [...document.querySelectorAll('[aria-label="Filter by system"] button')].map((b) => b.textContent);
  const chip = (name: string) => page.getByRole('group', { name: 'Filter by system' }).getByRole('button', { name, exact: true });
  const names = () => [...new Set([...document.querySelectorAll('.shelf .g > .name')].map((e) => e.textContent))].sort();

  it('is not there with one system', async () => {
    await render(Library);
    await expect.element(page.getByRole('button', { name: /^Alpha/ }).first()).toBeInTheDocument();
    expect(chips()).toEqual([]);
  });

  it('lists the systems of the games, filters by one, and a second press shows all again', async () => {
    use(mixed);
    await render(Library);
    await expect.poll(chips).toEqual(['Steam', 'DS', 'PS2', 'Wii']);
    await userEvent.click(chip('PS2'));
    await expect.element(chip('PS2')).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(names).toEqual(['Quest']);
    await userEvent.click(chip('PS2'));
    await expect.poll(names).toEqual(['Alpha', 'Bravo', 'Charlie', 'Kart', 'Quest', 'Racer']);
  });

  it('works together with the other filters, a tag and the search; Clear drops it too', async () => {
    use(mixed);
    await render(Library);
    await userEvent.click(chip('Steam'));
    await userEvent.click(page.getByRole('button', { name: 'Installed', exact: true }));
    await expect.poll(names).toEqual(['Alpha', 'Bravo']);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), 'bra');
    await expect.poll(names).toEqual(['Bravo']);
    await userEvent.fill(page.getByRole('searchbox', { name: 'Search games' }), '');
    await userEvent.click(page.getByRole('button', { name: 'All', exact: true }));
    await userEvent.click(page.getByRole('button', { name: /^Co-op 2$/ }));
    await expect.poll(names).toEqual(['Charlie']);
    await userEvent.click(chip('DS'));
    await userEvent.click(page.getByRole('button', { name: 'Clear search and filter' }));
    await expect.poll(() => names().length).toBe(6);
    await expect.element(chip('DS')).toHaveAttribute('aria-pressed', 'false');
  });

  it('is remembered across another page, and lets go when the system is gone', async () => {
    use(mixed);
    const first = await render(Library);
    await userEvent.click(chip('Wii'));
    const leave = new Event('astro:before-swap');
    document.dispatchEvent(Object.assign(leave, { to: new URL('/settings', location.href) }));
    first.unmount();
    const second = await render(Library);
    await expect.element(chip('Wii')).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(names).toEqual(['Kart']);
    use(mixed.filter((x) => x.appid !== 11));
    await expect.poll(names).toEqual(['Alpha', 'Bravo', 'Charlie', 'Quest', 'Racer']);
    document.dispatchEvent(Object.assign(new Event('astro:before-swap'), { to: new URL(location.href) })); // start fresh next time
    second.unmount();
  });
});

describe('Library on a wide screen', () => {
  it('arrow keys and a controller walk a 2560 px shelf to its last card and down to the next one', async () => {
    await page.viewport(2560, 1440);
    const many = Array.from({ length: 80 }, (_, i) => g(200 + i, `Game ${i}`, { installed: i < 40, playtimeMin: 1000 - i }));
    games.set({ games: many, ownedAvailable: true });
    vi.spyOn(api, 'games').mockResolvedValue({ games: many, ownedAvailable: true });
    const buttons = Array.from({ length: 16 }, () => ({ pressed: false }));
    vi.spyOn(navigator, 'getGamepads').mockReturnValue([
      { connected: true, mapping: 'standard', buttons, axes: [0, 0] } as unknown as Gamepad,
    ]);
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    try {
      await render(ShellHarness, { props: { path: '/library', page: Library } }); // the Shell reads the controller
      const focus = () => document.activeElement?.querySelector('.name')?.textContent ?? document.activeElement?.getAttribute('aria-label');
      const cards = () => document.querySelectorAll('[data-shelf="Installed"] .g').length;
      await until(() => cards() > 15); // the shelf measures itself on a frame, then mounts what fits
      expect(cards()).toBeGreaterThan(15);
      const press = async (i: number, done: () => void) => {
        buttons[i].pressed = true;
        await expect.poll(focus).toBeDefined();
        await done();
        buttons[i].pressed = false;
        await new Promise((r) => setTimeout(r, 80));
      };
      await userEvent.keyboard('{ArrowDown}');
      expect(focus()).toBe('Game 0');
      for (let i = 1; i < 40; i++) {
        await userEvent.keyboard('{ArrowRight}');
        await expect.poll(focus).toBe(`Game ${i}`);
        await new Promise(requestAnimationFrame); // the shelf scrolls and mounts the next cards
      }
      await press(14, () => expect.poll(focus).toBe('Game 38'));
      const above = document.activeElement!.getBoundingClientRect().left;
      await press(13, () => expect.poll(focus).toMatch(/^Game [4-7]\d$/)); // straight down: a card of Not installed
      const { left, right } = document.activeElement!.getBoundingClientRect();
      expect(Math.abs(left - above)).toBeLessThan(138); // the one below, not the shelf's first
      expect(right).toBeLessThanOrEqual(2560);
    } finally {
      await page.viewport(1280, 800);
    }
  });
});

describe('Library Steam banner', () => {
  const banner = () => page.getByText('Could not reach Steam', { exact: false });

  it('shows loading, not the Steam banner, while the games have not arrived', async () => {
    games.set(null);
    vi.spyOn(api, 'games').mockReturnValue(new Promise(() => {})); // held: no machine known yet
    await render(Library);
    await expect.element(page.getByLabelText('Loading games')).toBeInTheDocument();
    expect(banner().elements()).toHaveLength(0);
  });

  it('shows the banner only when the machine that answered says Steam is unreachable', async () => {
    games.set({ games: list, ownedAvailable: false });
    await render(Library);
    await expect.element(banner()).toBeInTheDocument();
  });
});

describe('Library ?open=', () => {
  it('opens the panel of a known game and clears the param', async () => {
    history.replaceState(null, '', '?open=2');
    await render(Library);
    await expect.element(page.getByRole('dialog').getByText('Bravo', { exact: true })).toBeInTheDocument();
    expect(location.search).toBe('');
  });

  it('still opens ?open= when a refresh failed but the old list is there', async () => {
    gamesFailed.set(true);
    history.replaceState(null, '', '?open=2');
    await render(Library);
    await expect.element(page.getByRole('dialog').getByText('Bravo', { exact: true })).toBeInTheDocument();
  });

  it('ignores an unknown ?open= (and clears it)', async () => {
    history.replaceState(null, '', '?open=999');
    await render(Library);
    await expect.element(page.getByRole('button', { name: 'Surprise me' })).toBeInTheDocument();
    expect(page.getByRole('dialog').elements()).toHaveLength(0);
    expect(location.search).toBe('');
  });
});
