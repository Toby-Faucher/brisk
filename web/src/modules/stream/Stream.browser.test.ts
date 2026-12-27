// The Stream page around a game started without Big Picture. The WebTransport goes to a closed port, so no video.
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi, type MockInstance } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { navigate } from 'astro:transitions/client';
import { ApiError, api, type PlayInfo, type StreamInfo } from '../../state/api';
import Toasts from '../../shell/Toasts.svelte';
import { refreshGames } from '../../state/games';
import { testGame } from '../../test/game';
import LaunchNotice from './LaunchNotice.svelte';
import Stream from './Stream.svelte';
import { UI_IDS } from '../../themes/registry';
import '../../styles/tokens.css';
import '../../styles/base.css';
import '../../themes/index.css';

const idle: StreamInfo = { state: 'idle', preset: null, codec: null, appid: null, wt: null, hash: null };
const live: StreamInfo = {
  state: 'live',
  preset: 'balanced',
  codec: 'h264',
  appid: 10,
  gameId: 'steam:10',
  wt: 'https://127.0.0.1:4469/x',
  hash: '00'.repeat(32),
};
const info = (phase: NonNullable<PlayInfo['game']>['phase'], o: Partial<PlayInfo> = {}): PlayInfo => ({
  desktop: true,
  live: true,
  steamShown: false,
  game: { id: 'steam:10', name: 'Half-Life', phase, message: null },
  error: null,
  ...o,
});

beforeEach(() => {
  vi.mocked(navigate).mockClear();
  vi.spyOn(api, 'stream').mockResolvedValue(live);
  vi.spyOn(api, 'games').mockResolvedValue({ games: [], ownedAvailable: true });
  vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
});
afterEach(() => vi.restoreAllMocks());

describe('Stream, without Big Picture', () => {
  it('goes back to the Library when the game ends, and leaves stopping to hostd', async () => {
    const stop = vi.spyOn(api, 'stopStream').mockResolvedValue(idle);
    const play = vi.spyOn(api, 'play').mockResolvedValue(info('running'));
    await render(Toasts);
    await render(Stream);
    await expect.poll(() => play.mock.calls.length).toBeGreaterThan(0);
    expect(navigate).not.toHaveBeenCalled();
    play.mockResolvedValue(info('ended'));
    await expect.poll(() => vi.mocked(navigate).mock.calls, { timeout: 5000 }).toEqual([['/library']]);
    await expect.element(page.getByText('Half-Life closed')).toBeInTheDocument();
    expect(stop).not.toHaveBeenCalled();
  });

  it('a Big Picture stream never leaves by itself', async () => {
    const play = vi.spyOn(api, 'play').mockResolvedValue({ desktop: false, live: false, steamShown: false, game: null, error: null });
    await render(Stream);
    await expect.poll(() => play.mock.calls.length, { timeout: 5000 }).toBeGreaterThan(1);
    expect(navigate).not.toHaveBeenCalled();
    expect(page.getByRole('button', { name: 'Show Steam' }).query()).toBeNull();
  });

  it('an old hostd is asked once', async () => {
    const play = vi.spyOn(api, 'play').mockRejectedValue(new ApiError('404 Not Found', 404));
    await render(Stream);
    await expect.poll(() => play.mock.calls.length).toBe(1);
    await new Promise((r) => setTimeout(r, 1300));
    expect(play).toHaveBeenCalledTimes(1);
  });

  it('says why a stream could not start, live and after a reload', async () => {
    const error = 'Sunshine on this machine has no app called "Desktop"';
    vi.spyOn(api, 'play').mockResolvedValue({ desktop: true, live: false, steamShown: false, game: null, error });
    const r = await render(Stream);
    await expect.element(page.getByRole('heading', { name: 'The stream could not start' })).toBeInTheDocument();
    await expect.element(page.getByText(`${error}.`)).toBeInTheDocument();
    await r.unmount();
    vi.spyOn(api, 'stream').mockResolvedValue(idle);
    await render(Stream);
    await expect.element(page.getByText(`The last stream could not start: ${error}.`)).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Start' })).toBeInTheDocument();
  });
});

describe('the cards hold still under the pointer', () => {
  const root = document.documentElement;
  const box = (e: Element) => {
    const r = e.getBoundingClientRect();
    return [r.x, r.y, r.width, r.height].map(Math.round);
  };
  /** The card's box on every frame while the pointer comes onto `button`, and for a while after. */
  async function watched(card: Element, button: ReturnType<typeof page.getByRole>) {
    const seen = new Set<string>();
    let on = true;
    const look = () => (seen.add(String(box(card))), on && requestAnimationFrame(look));
    look();
    await userEvent.hover(button);
    expect(card.matches(':hover')).toBe(true);
    await new Promise((r) => setTimeout(r, 200));
    on = false;
    return [...seen];
  }
  afterEach(() => {
    delete root.dataset.ui;
    delete root.dataset.mode;
  });

  // Bento and Console lift a .card on hover with their own transform, which used to undo the centring.
  const looks = UI_IDS.flatMap((ui): [string, string][] =>
    ui === 'bento'
      ? [
          [ui, 'light'],
          [ui, 'dark'],
        ]
      : [[ui, 'dark']],
  );
  it.each(looks)('Nothing is streaming, %s %s', async (ui, mode) => {
    Object.assign(root.dataset, { ui, mode });
    vi.spyOn(api, 'stream').mockResolvedValue(idle);
    vi.spyOn(api, 'play').mockResolvedValue({ ...info('running'), game: null });
    await render(Stream);
    const heading = page.getByRole('heading', { name: 'Nothing is streaming' });
    await expect.element(heading).toBeInTheDocument();
    const card = heading.element().closest('.card')!;
    const [x, y, w, h] = box(card);
    expect(Math.abs(x + w / 2 - innerWidth / 2)).toBeLessThanOrEqual(1);
    expect(Math.abs(y + h / 2 - innerHeight / 2)).toBeLessThanOrEqual(1);
    expect(await watched(card, page.getByRole('button', { name: 'Start' }))).toEqual([String([x, y, w, h])]);
  });

  it('a notice over the video, bento', async () => {
    Object.assign(root.dataset, { ui: 'bento', mode: 'dark' });
    await render(LaunchNotice, { props: { info: info('timed-out'), onview: vi.fn(), onstop: vi.fn() } });
    const card = page.getByRole('heading', { name: 'Half-Life has not started yet' }).element().closest('.card')!;
    const at = String(box(card));
    expect(await watched(card, page.getByRole('button', { name: 'Show Steam' }))).toEqual([at]);
  });
});

describe('the menu on the stream', () => {
  const half = testGame({ id: 'steam:10', appid: 10, name: 'Half-Life', running: true });
  const portal = testGame({ id: 'steam:620', appid: 620, name: 'Portal 2' });
  const chord = () => userEvent.keyboard('{Control>}{Alt>}b{/Alt}{/Control}');
  const pickPortal = async () => {
    await expect.poll(() => vi.mocked(api.play).mock.calls.length).toBeGreaterThan(0); // the stream is up
    await chord();
    await page.getByRole('option', { name: 'Portal 2' }).click();
    await page.getByRole('button', { name: 'Quit and start' }).click();
  };
  beforeEach(() => {
    vi.spyOn(api, 'games').mockResolvedValue({ games: [half, portal], ownedAvailable: true, idScheme: 1 });
    vi.spyOn(api, 'play').mockResolvedValue(info('running'));
  });

  it('Ctrl+Alt+B opens and closes it', async () => {
    await render(Stream);
    await expect.poll(() => vi.mocked(api.play).mock.calls.length).toBeGreaterThan(0);
    await chord();
    await expect.element(page.getByRole('dialog', { name: 'Menu' })).toBeInTheDocument();
    await chord();
    await expect.element(page.getByRole('dialog', { name: 'Menu' })).not.toBeInTheDocument();
  });

  it('another game: quits the running one, starts it here, and does not leave for the Library', async () => {
    let closed!: () => void;
    const quit = vi.spyOn(api, 'quit').mockImplementation(() => new Promise((r) => (closed = () => r({ state: 'closed' }))));
    const next: StreamInfo = { ...live, appid: 620, gameId: 'steam:620' };
    const start = vi.spyOn(api, 'startStream').mockResolvedValue(next);
    await render(Stream);
    await pickPortal();
    await expect.element(page.getByText('Closing Half-Life…')).toBeInTheDocument();
    const asked = vi.mocked(api.play).mock.calls.length;
    vi.mocked(api.play).mockResolvedValue(info('ended')); // what hostd says about the old game
    await expect.poll(() => vi.mocked(api.play).mock.calls.length, { timeout: 5000 }).toBeGreaterThan(asked);
    expect(start).not.toHaveBeenCalled();
    vi.mocked(api.play).mockResolvedValue(info('running'));
    closed();
    await expect.poll(() => start.mock.calls.length).toBe(1);
    expect(start.mock.calls[0][0]).toMatchObject({ game: 'steam:620' });
    expect(quit.mock.calls).toEqual([['steam:10']]);
    await expect.element(page.getByText(/^(Closing|Starting) /)).not.toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();
  });

  it('a game that will not close is not replaced', async () => {
    vi.spyOn(api, 'quit').mockResolvedValue({ state: 'still-running' });
    const start = vi.spyOn(api, 'startStream').mockResolvedValue(live);
    await render(Toasts);
    await render(Stream);
    await pickPortal();
    await expect.element(page.getByText(/Half-Life is still running, so Portal 2 was not started/)).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Force quit' })).toBeInTheDocument();
    expect(start).not.toHaveBeenCalled();
  });

  it('a failed start says why and shows what the host has now', async () => {
    vi.spyOn(api, 'quit').mockResolvedValue({ state: 'closed' });
    vi.spyOn(api, 'startStream').mockImplementation(async () => {
      vi.mocked(api.stream).mockResolvedValue(idle);
      throw new Error('Sunshine is down');
    });
    await render(Toasts);
    await render(Stream);
    // A toast lasts 3.5 s, which a click can outlast on a busy machine: keep what each one said.
    const said: string[] = [];
    const watch = new MutationObserver(() => said.push(...[...document.querySelectorAll('.toast')].map((t) => t.textContent!.trim())));
    watch.observe(document.body, { childList: true, subtree: true });
    onTestFinished(() => watch.disconnect());
    await pickPortal();
    await expect.poll(() => said).toContain('Could not start Portal 2: Sunshine is down');
    await expect.element(page.getByRole('heading', { name: 'Nothing is streaming' })).toBeInTheDocument();
  });
});

describe('LaunchNotice', () => {
  const props = (i: PlayInfo, o = {}) => ({ info: i, onview: vi.fn(), onstop: vi.fn(), ...o });

  it('starting is a pill without buttons; running is nothing', async () => {
    const r = await render(LaunchNotice, { props: props(info('starting')) });
    await expect.element(page.getByRole('status')).toHaveTextContent('Starting Half-Life…');
    expect(page.getByRole('button').query()).toBeNull();
    await r.rerender(props(info('running')));
    await expect.element(page.getByRole('status')).toBeEmptyDOMElement();
  });

  it('timed out offers Steam, then the way back, and the way out', async () => {
    const p = props(info('timed-out'));
    const r = await render(LaunchNotice, { props: p });
    await expect.element(page.getByRole('heading', { name: 'Half-Life has not started yet' })).toBeInTheDocument();
    expect(page.getByText('Hold Esc').query()).toBeNull();
    await page.getByRole('button', { name: 'Show Steam' }).click();
    await r.rerender({ ...p, info: info('timed-out', { steamShown: true }), locked: true });
    await expect.element(page.getByText('Hold Esc to get your mouse back.')).toBeInTheDocument();
    await page.getByRole('button', { name: 'Back to game' }).click();
    await page.getByRole('button', { name: 'Stop stream' }).click();
    expect(p.onview.mock.calls).toEqual([['steam'], ['game']]);
    expect(p.onstop).toHaveBeenCalledTimes(1);
  });

  it('Steam needs you: Show Steam, or hide it until Steam asks again', async () => {
    const p = props(info('starting', { steamNeeds: 'cloud-conflict' }));
    const r = await render(LaunchNotice, { props: p });
    await expect.element(page.getByRole('heading', { name: 'Steam needs you' })).toBeInTheDocument();
    await page.getByRole('button', { name: 'Show Steam' }).click();
    expect(p.onview).toHaveBeenLastCalledWith('steam');
    await page.getByRole('button', { name: 'Hide' }).click();
    await expect.element(page.getByText('Starting Half-Life…')).toBeInTheDocument();
    await r.rerender({ ...p, info: info('starting') });
    await r.rerender({ ...p, info: info('starting', { steamNeeds: 'cloud-conflict' }) });
    await expect.element(page.getByRole('heading', { name: 'Steam needs you' })).toBeInTheDocument();
  });

  it('during a game the alert leaves by itself, and polls do not keep it', async () => {
    vi.useFakeTimers();
    try {
      const p = props(info('running', { steamNeeds: 'sign-in' }));
      const r = await render(LaunchNotice, { props: p });
      const heading = page.getByRole('heading', { name: 'Steam needs you' });
      expect(heading.query()).not.toBeNull();
      await vi.advanceTimersByTimeAsync(10_000);
      await r.rerender({ ...p, info: info('running', { steamNeeds: 'sign-in' }) });
      expect(heading.query()).not.toBeNull();
      await vi.advanceTimersByTimeAsync(5_100);
      expect(heading.query()).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('a DS screen in its own window', () => {
  const ds = testGame({ id: 'emu:melonds:kart', appid: 77, name: 'Kart DS', running: true, emulator: 'melonds' });
  const wii = testGame({ id: 'emu:dolphin:golf', appid: 78, name: 'Golf', running: true, emulator: 'dolphin' });
  const layout = { rotation: 0, gap: 0, layout: 0, sizing: 0, swap: false, integerScaling: false, aspectTop: 0, aspectBottom: 0 };
  const button = () => page.getByRole('button', { name: 'Pop out a DS screen' });
  const back = () => page.getByRole('button', { name: 'Put the DS screen back' });
  // By keyboard: the bar is off the screen until the pointer is at the top edge, or a button in it has the focus.
  const press = async (b: ReturnType<typeof button>) => {
    await expect.element(b).toBeInTheDocument();
    (b.element() as HTMLElement).focus();
    await userEvent.keyboard('{Enter}');
  };
  let screens: MockInstance<typeof api.dsScreens>;
  let opened: MockInstance<typeof window.open>;
  const win = () => opened.mock.results.at(-1)?.value as Window;
  const show = async (game = ds) => {
    vi.spyOn(api, 'games').mockResolvedValue({ games: [ds, wii], ownedAvailable: true, idScheme: 1 });
    vi.spyOn(api, 'play').mockResolvedValue(info('running'));
    vi.spyOn(api, 'stream').mockResolvedValue({ ...live, appid: game.appid, gameId: game.id });
    await refreshGames(); // the list of the tests above is still in memory
    return render(Stream);
  };
  beforeEach(() => {
    localStorage.removeItem('brisk.dsPopout');
    screens = vi.spyOn(api, 'dsScreens').mockResolvedValue(layout);
    opened = vi.spyOn(window, 'open');
    // A connection that neither works nor fails: a failed stream offers no pop-out.
    vi.stubGlobal(
      'WebTransport',
      class {
        ready = new Promise(() => {});
        closed = new Promise(() => {});
        close() {}
      },
    );
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    for (const r of opened.mock.results) (r.value as Window | null)?.close();
  });

  it('opens it, and puts it back from either window', async () => {
    const r = await show();
    await press(button());
    await expect.element(back()).toBeInTheDocument();
    expect(win().document.title).toBe('Bottom screen · Kart DS');
    expect(win().document.querySelector('canvas')).not.toBeNull();
    await press(back());
    await expect.poll(() => win().closed).toBe(true);

    await press(button());
    await expect.element(back()).toBeInTheDocument();
    const inIt = (label: string) => win().document.querySelector<HTMLElement>(`[aria-label="${label}"]`)!;
    inIt('Show the top screen here').click();
    expect(win().document.title).toBe('Top screen · Kart DS');
    inIt('Put it back').click();
    await expect.element(button()).toBeInTheDocument();
    await expect.poll(() => win().closed).toBe(true);

    await press(button()); // the same screen as last time
    await expect.element(back()).toBeInTheDocument();
    expect(win().document.title).toBe('Top screen · Kart DS');
    await r.unmount(); // the stream page goes away
    await expect.poll(() => win().closed).toBe(true);
  });

  it('is only offered for a DS game', async () => {
    await show(wii);
    await expect.poll(() => vi.mocked(api.play).mock.calls.length).toBeGreaterThan(0);
    await expect.element(page.getByRole('button', { name: 'Stop stream' })).toBeInTheDocument();
    expect(button().query()).toBeNull();
    expect(screens).not.toHaveBeenCalled();
  });

  it('says so when the browser blocks it or melonDS shows the screens in a way it cannot split', async () => {
    await render(Toasts);
    opened.mockReturnValue(null);
    const r = await show();
    await press(button());
    await expect.element(page.getByText(/The browser blocked the window/)).toBeInTheDocument();
    expect(back().query()).toBeNull();
    await r.unmount();
    screens.mockResolvedValue({ ...layout, layout: 3 });
    opened.mockClear();
    await show();
    await press(button());
    await expect.element(page.getByText(/in a way Brisk cannot split/)).toBeInTheDocument();
    expect(opened).not.toHaveBeenCalled();
  });
});
