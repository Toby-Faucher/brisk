// The Stream page around a game started without Big Picture. The WebTransport goes to a closed port, so no video.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { navigate } from 'astro:transitions/client';
import { ApiError, api, type PlayInfo, type StreamInfo } from '../../state/api';
import Toasts from '../../shell/Toasts.svelte';
import LaunchNotice from './LaunchNotice.svelte';
import Stream from './Stream.svelte';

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
    await page.getByRole('button', { name: 'Stop and go to Library' }).click();
    expect(p.onview.mock.calls).toEqual([['steam'], ['game']]);
    expect(p.onstop).toHaveBeenCalledTimes(1);
  });
});
