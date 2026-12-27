import { get } from 'svelte/store';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import '../styles/tokens.css';
import '../styles/base.css';
import '../themes/index.css';
import { PAD } from '../lib/padnav';
import Stream from '../modules/stream/Stream.svelte';
import { api, type StreamInfo } from '../state/api';
import { DEFAULTS, settings } from '../state/settings';
import { UI_IDS } from '../themes/registry';
import { streamOver, update, updateCheck } from '../state/update';
import ShellHarness from '../test/ShellHarness.svelte';
import UpdateNotice from './UpdateNotice.svelte';
import UpdatePage from './UpdatePage.fixture.svelte';

// A test run is a dev build, which never asks: give this tab a build of its own before update.ts is loaded.
const tab = vi.hoisted(() => {
  const t = { build: 'old', dismissed: [] as string[] };
  (globalThis as { briskTab?: typeof t }).briskTab = t;
  return t;
});

/** The build the server has; null = a server from before /build.json. */
let served: string | null = 'old';
let pressed: number[] = [];
let reads = 0;
/** The pad has been looked at twice more: whatever it says now has been seen. No clock in it. */
const seen = async () => {
  const from = reads;
  await expect.poll(() => reads, { interval: 10 }).toBeGreaterThan(from + 1);
};
async function tap(...buttons: number[]) {
  for (const b of buttons) {
    pressed = [b];
    await seen();
    pressed = [];
    await seen();
  }
}
const focused = () => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim();
const notice = () => page.getByRole('group', { name: 'Update' });

beforeEach(async () => {
  await page.viewport(1280, 800);
  served = 'old';
  pressed = [];
  tab.dismissed.length = 0;
  update.newer.set(null);
  streamOver.set(false);
  settings.set({ ...DEFAULTS, ui: 'bento', mode: 'dark', shaders: false });
  vi.spyOn(window, 'fetch').mockImplementation(async (input) =>
    String(input) === '/build.json' && served !== null ? Response.json({ build: served }) : new Response('', { status: 404 }),
  );
});
afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe('the update notice', () => {
  it('the same build, or a server without the information: nothing', async () => {
    const check = updateCheck({ build: 'old', dismissed: [] });
    await render(UpdateNotice, { props: { check } });
    await check.check();
    expect(notice().query()).toBeNull();
    served = null;
    await check.check();
    expect(notice().query()).toBeNull();
  });

  it.each(UI_IDS.flatMap((ui) => [1280, 390].map((width) => [ui, width] as const)))(
    '%s at %i wide: on screen, and on no part of the navigation',
    async (ui, width) => {
      await page.viewport(width, 800);
      served = 'new';
      settings.set({ ...DEFAULTS, ui, shaders: false });
      await render(ShellHarness, { props: { path: '/' } });
      await expect.element(notice()).toBeVisible();
      const box = notice().element().getBoundingClientRect();
      expect(box.left).toBeGreaterThanOrEqual(0);
      expect(box.right).toBeLessThanOrEqual(width);
      const covered = [...document.querySelectorAll<HTMLElement>('.side a, .side button')].filter((e) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.left < box.right && r.right > box.left && r.top < box.bottom && r.bottom > box.top;
      });
      expect(covered.map((e) => e.textContent?.trim())).toEqual([]);
    },
  );

  it('another build: says so and reloads only when asked', async () => {
    served = 'new';
    const reload = vi.fn();
    const check = updateCheck({ build: 'old', dismissed: [] });
    await render(UpdateNotice, { props: { check, reload } });
    await expect.element(page.getByText('Brisk was updated')).toBeVisible();
    await check.check();
    expect(reload).not.toHaveBeenCalled();
    await page.getByRole('button', { name: 'Reload' }).click();
    expect(reload).toHaveBeenCalledOnce();
  });

  it('dismissed, it comes back only for a newer build', async () => {
    served = 'new';
    const check = updateCheck({ build: 'old', dismissed: [] });
    await render(UpdateNotice, { props: { check } });
    await page.getByRole('button', { name: 'Dismiss' }).click();
    await expect.element(notice()).not.toBeInTheDocument();
    await check.check();
    expect(notice().query()).toBeNull();
    served = 'newer';
    await check.check();
    await expect.element(notice()).toBeVisible();
  });

  it('by keyboard: Tab to it, Escape dismisses it and goes back', async () => {
    served = 'new';
    const before = document.body.appendChild(document.createElement('button'));
    before.textContent = 'Before';
    const reload = vi.fn();
    await render(UpdateNotice, { props: { check: updateCheck({ build: 'old', dismissed: [] }), reload } });
    await expect.element(notice()).toBeVisible();
    before.focus();
    await userEvent.tab();
    expect(focused()).toBe('Reload');
    await userEvent.keyboard('{Enter}');
    expect(reload).toHaveBeenCalledOnce();
    await userEvent.tab();
    expect(focused()).toBe('Dismiss');
    await userEvent.keyboard('{Escape}');
    await expect.element(notice()).not.toBeInTheDocument();
    expect(document.activeElement).toBe(before);
    before.remove();
  });

  it('waits for a running stream to end, and only the stream page waits', async () => {
    served = 'new';
    const stream = await render(ShellHarness, { props: { path: '/stream' } });
    await update.check();
    expect(get(update.newer)).toBe('new');
    expect(notice().query()).toBeNull();
    streamOver.set(true);
    await expect.element(notice()).toBeVisible();
    streamOver.set(false);
    await expect.element(notice()).not.toBeInTheDocument();
    await stream.unmount();
    await render(ShellHarness, { props: { path: '/library' } });
    await expect.element(notice()).toBeVisible();
  });

  it('the Stream page holds it from the first moment of a stream, and lets it show with nothing streaming', async () => {
    served = 'new';
    const idle: StreamInfo = { state: 'idle', preset: null, codec: null, appid: null, wt: null, hash: null };
    const live: StreamInfo = {
      ...idle,
      state: 'live',
      codec: 'h264',
      preset: 'auto',
      wt: 'https://127.0.0.1:4469/x',
      hash: '00'.repeat(32),
    };
    const stream = vi.spyOn(api, 'stream').mockResolvedValue(live);
    vi.spyOn(api, 'play').mockResolvedValue({ desktop: false, live: false, steamShown: false, game: null, error: null });
    vi.spyOn(api, 'games').mockResolvedValue({ games: [], ownedAvailable: true });
    vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
    const running = await render(ShellHarness, { props: { path: '/stream', page: Stream } });
    await expect.poll(() => document.querySelector('.stream')?.getAttribute('data-state')).toMatch(/connecting|reconnecting|live/);
    await update.check();
    expect(notice().query()).toBeNull();
    await running.unmount();

    stream.mockResolvedValue(idle);
    await render(ShellHarness, { props: { path: '/stream', page: Stream } });
    await expect.element(notice()).toBeVisible();
    // and a controller gets there from the card
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    stubPad();
    window.dispatchEvent(new Event('gamepadconnected'));
    page.getByRole('button', { name: 'Start' }).element().focus();
    await seen();
    await tap(PAD.DOWN);
    expect(focused()).toBe('Reload');
  });

  function stubPad() {
    vi.spyOn(navigator, 'getGamepads').mockImplementation(() => {
      reads++;
      const buttons = Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) }));
      return [{ id: 'pad', index: 0, connected: true, mapping: 'standard', buttons, axes: [0, 0, 0, 0] } as unknown as Gamepad];
    });
  }

  it('by controller: after the page’s own rows, or straight from the dock; A presses, B dismisses', async () => {
    served = 'new';
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    stubPad();
    await render(ShellHarness, { props: { path: '/', page: UpdatePage } });
    await expect.element(notice()).toBeVisible();
    await seen();
    // every row in turn, although the notice floats between them on screen
    for (let n = 1; n <= 12; n++) {
      await tap(PAD.DOWN);
      expect(focused()).toBe(`Row ${n}`);
    }
    await tap(PAD.DOWN);
    expect(focused()).toBe('Reload');
    await tap(PAD.RIGHT);
    expect(focused()).toBe('Dismiss');
    await tap(PAD.UP);
    expect(focused()).toBe('Row 12');
    // B with nothing to close goes to the dock; from there the notice is one step up
    await tap(PAD.B, PAD.UP);
    expect(focused()).toBe('Reload');
    await tap(PAD.B);
    await expect.element(notice()).not.toBeInTheDocument();
  });
});
