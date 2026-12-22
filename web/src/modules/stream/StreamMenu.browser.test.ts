import { describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { testGame } from '../../test/game';
import StreamMenu from './StreamMenu.svelte';

const half = testGame({ id: 'steam:10', appid: 10, name: 'Half-Life', running: true });
const portal = testGame({ id: 'steam:620', appid: 620, name: 'Portal 2' });
const props = (o = {}) => ({
  open: true,
  games: [half, portal],
  streamed: 'steam:10',
  micOn: false,
  onplay: vi.fn(),
  onquit: vi.fn(),
  onview: vi.fn(),
  onmic: vi.fn(),
  onshot: vi.fn(),
  onstop: vi.fn(),
  onback: vi.fn(),
  onclosed: vi.fn(),
  ...o,
});
const button = (name: string | RegExp) => page.getByRole('button', { name, exact: true });
const search = () => page.getByRole('combobox', { name: 'Search games' });
const closed = () => expect.element(page.getByRole('dialog')).not.toBeInTheDocument();

describe('StreamMenu', () => {
  it('starts with the search focused; another game asks before it quits the running one', async () => {
    const p = props();
    await render(StreamMenu, { props: p });
    await expect.element(search()).toHaveFocus();
    await userEvent.keyboard('port{Enter}');
    await expect.element(page.getByText('Quit Half-Life and start Portal 2?')).toBeInTheDocument();
    await expect.element(button('Cancel')).toHaveFocus(); // a second Enter does no harm
    await userEvent.keyboard('{Enter}');
    expect(p.onplay).not.toHaveBeenCalled();
    await expect.element(search()).toHaveFocus(); // back to the search, with what was typed
    await userEvent.keyboard('{Enter}');
    await button('Quit and start').click();
    expect(p.onplay.mock.calls).toEqual([[portal, [half]]]);
    await closed();
    expect(p.onback).not.toHaveBeenCalled(); // the mouse stays free: a new stream comes
  });

  it('starts at once when nothing runs, and goes back for the game on screen', async () => {
    const idle = props({ games: [portal], streamed: null });
    const r = await render(StreamMenu, { props: idle });
    await page.getByRole('option', { name: 'Portal 2' }).click();
    expect(idle.onplay.mock.calls).toEqual([[portal, []]]);
    await r.unmount();
    const p = props();
    await render(StreamMenu, { props: p });
    await page.getByRole('option', { name: /Half-Life/ }).click();
    expect(p.onplay).not.toHaveBeenCalled();
    expect(p.onback).toHaveBeenCalledWith(false);
  });

  it('Esc leaves the question first, then the menu', async () => {
    const p = props();
    await render(StreamMenu, { props: p });
    await page.getByRole('option', { name: 'Portal 2' }).click();
    await userEvent.keyboard('{Escape}');
    await expect.element(search()).toBeInTheDocument();
    expect(p.onback).not.toHaveBeenCalled();
    await userEvent.keyboard('{Escape}');
    await closed();
    expect(p.onback.mock.calls).toEqual([[true]]);
    await expect.poll(() => p.onclosed.mock.calls.length).toBe(1);
  });

  it('has quit, sound, mic, screenshot and stop', async () => {
    const p = props({ stuck: new Set(['steam:10']) });
    const r = await render(StreamMenu, { props: p });
    await button('Mute').click();
    await expect.element(button('Unmute')).toBeInTheDocument();
    await expect.element(page.getByRole('slider', { name: 'Volume' })).toHaveValue('70');
    await button('Mic off').click();
    await button('Screenshot').click();
    expect([p.onmic, p.onshot].map((f) => f.mock.calls.length)).toEqual([1, 1]);
    await expect.element(page.getByRole('dialog')).toBeInTheDocument(); // these keep it open
    await button('Quit Half-Life').click();
    expect(p.onquit).toHaveBeenLastCalledWith(half, false);
    await closed();
    await r.rerender({ ...p, open: true });
    await button('Force quit Half-Life').click();
    expect(p.onquit).toHaveBeenLastCalledWith(half, true);
    await closed();
    await r.rerender({ ...p, open: true });
    await button('Stop and go to Library').click();
    expect(p.onstop).toHaveBeenCalledTimes(1);
  });

  it('Show Steam is there only without Big Picture', async () => {
    const p = props();
    const r = await render(StreamMenu, { props: p });
    await expect.element(search()).toBeInTheDocument();
    expect(button('Show Steam').query()).toBeNull();
    await r.rerender({ ...p, steamShown: false });
    await button('Show Steam').click();
    expect(p.onview).toHaveBeenLastCalledWith('steam');
    expect(p.onback).toHaveBeenCalledTimes(1);
    await closed();
    await r.rerender({ ...p, open: true, steamShown: true });
    await button('Show the game').click();
    expect(p.onview).toHaveBeenLastCalledWith('game');
  });

  it('says what Steam needs, with one Show Steam button', async () => {
    const p = props({ steamShown: false, needs: 'steam-guard' });
    const r = await render(StreamMenu, { props: p });
    await expect.element(page.getByText('Steam needs you')).toBeInTheDocument();
    await button('Show Steam').click();
    expect(p.onview.mock.calls).toEqual([['steam']]);
    await closed();
    await r.rerender({ ...p, open: true, steamShown: true });
    await expect.element(button('Show the game')).toBeInTheDocument();
    expect(page.getByText('Steam needs you').query()).toBeNull();
  });

  it('says why the list is empty', async () => {
    const r = await render(StreamMenu, { props: props({ games: null }) });
    await expect.element(page.getByText('Loading games…')).toBeInTheDocument();
    await r.rerender({ games: null, failed: true });
    await expect.element(page.getByText('Could not get the games from this machine')).toBeInTheDocument();
    await r.rerender({ games: [], failed: false });
    await expect.element(page.getByText('No installed games')).toBeInTheDocument();
  });
});
