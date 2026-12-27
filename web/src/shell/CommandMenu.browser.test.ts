import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { navigate } from 'astro:transitions/client';
import { flushSync } from 'svelte';
import type { Game } from '../state/api';
import { games } from '../state/games';
import { notes, notesLoaded } from '../state/notes';
import CommandMenu from './CommandMenu.svelte';
import { testGame } from '../test/game';

let before: HTMLButtonElement;
afterEach(() => before?.remove());

async function setup() {
  before = Object.assign(document.createElement('button'), { textContent: 'was focused' });
  document.body.append(before);
  before.focus();
  await render(CommandMenu);
}

describe('CommandMenu', () => {
  it('Ctrl+K opens it with focus in the search box; typing filters', async () => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}');
    const input = page.getByRole('combobox', { name: 'Search actions' });
    await expect.element(input).toHaveFocus();
    await expect.element(page.getByRole('option', { name: /Settings/ })).toBeInTheDocument();
    await userEvent.keyboard('libr');
    await expect.element(page.getByRole('option', { name: /Library/ })).toBeInTheDocument();
    await expect.element(page.getByRole('option', { name: /Settings/ })).not.toBeInTheDocument();
  });

  it('keys typed before the next frame still reach the search box', async () => {
    await setup();
    const frame = window.requestAnimationFrame.bind(window);
    // a busy page: the next frame only comes after everything has been typed
    const late = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => window.setTimeout(() => frame(cb), 1000));
    onTestFinished(() => late.mockRestore());
    await userEvent.keyboard('{Control>}k{/Control}libr{Enter}');
    expect(navigate).toHaveBeenCalledWith('/library');
  });

  it('games and notes that arrive late leave what was typed', async () => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}libr');
    const input = page.getByRole('combobox', { name: 'Search actions' });
    await expect.element(input).toHaveValue('libr');
    games.set({ games: [testGame({ name: 'Alpha Quest' })], ownedAvailable: true });
    notes.set({ tags: {}, games: {} });
    notesLoaded.set(true);
    onTestFinished(() => {
      games.set(null);
      notesLoaded.set(false);
    });
    flushSync();
    await expect.element(input).toHaveValue('libr');
  });

  it('Enter runs the highlighted item (navigates) and closes', async () => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}');
    await userEvent.keyboard('libr');
    await userEvent.keyboard('{Enter}');
    expect(navigate).toHaveBeenCalledWith('/library');
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
  });

  it('Esc closes it and focus returns to what had it', async () => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}');
    await expect.element(page.getByRole('dialog')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
    await expect.element(before).toHaveFocus();
  });
});

describe('CommandMenu tags and games', () => {
  const game = (appid: number, name: string, o: Partial<Game> = {}): Game => testGame({ appid, name, playtimeMin: 100, ...o });
  beforeEach(() => {
    vi.mocked(navigate).mockClear();
    games.set({ games: [game(1, 'Alpha Quest'), game(2, 'Bravo Run', { playtimeMin: 0, coop: true })], ownedAvailable: true });
    notes.set({ tags: { abc: { name: 'Couch night', color: 'red', symbol: 'star', note: '' } }, games: {} });
  });

  it.each([
    ['a tag entry navigates to the filtered Library', 'couch', '/library?tag=abc'],
    ['Surprise me opens the only Backlog game', 'surprise', '/library?open=2'],
    ['a game opens its panel', 'alpha', '/library?open=1'],
  ])('choosing %s', async (_, query, url) => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}');
    await userEvent.keyboard(query);
    await userEvent.keyboard('{Enter}');
    expect(navigate).toHaveBeenCalledWith(url);
  });

  it('smart tags show their count', async () => {
    await setup();
    await userEvent.keyboard('{Control>}k{/Control}');
    await userEvent.keyboard('smart tag');
    await expect.element(page.getByRole('option', { name: /Smart tag: Co-op \(1\)/ })).toBeInTheDocument();
  });
});
