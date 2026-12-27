import { afterEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { settings } from '../../state/settings';
import Home from './Home.svelte';

afterEach(() => vi.unstubAllGlobals());

describe('Home', () => {
  it('loads a layout that lists removed cards: no empty slot, nothing lost, same order, and the next drop stores it clean', async () => {
    const homeOrder = ['news', 'library', 'agents', 'host', 'resume', 'workouts', 'friends', 'quick', 'machines', 'recent'];
    const stored: string[][] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init?: RequestInit) => {
        if (url === '/api/prefs') return new Response(JSON.stringify({ prefs: {}, homeOrder }));
        if (url === '/api/prefs/layout') {
          stored.push(JSON.parse(String(init?.body)).homeOrder);
          return new Response(JSON.stringify({ homeOrder: stored.at(-1) }));
        }
        return new Response('{}', { status: 404 });
      }),
    );
    // Without a GPU the background shader holds the main thread for seconds on a busy machine; this test is not about it.
    settings.update((s) => ({ ...s, shaders: false }));
    await render(Home);

    const kept = ['library', 'host', 'resume', 'friends', 'quick', 'machines', 'recent'];
    const cards = () => [...document.querySelectorAll<HTMLElement>('.bento > *')].map((e) => e.dataset.card ?? e.textContent?.trim());
    await expect.poll(() => document.querySelector('.bento:not([data-hold])')).not.toBeNull();
    await expect.poll(cards).toEqual([...kept, 'Add a module']);

    const grip = page.getByRole('button', { name: 'Move Library card' });
    (grip.element() as HTMLElement).focus();
    await userEvent.keyboard(' {ArrowRight} ');
    await expect.poll(() => stored).toEqual([['host', 'library', 'resume', 'friends', 'quick', 'machines', 'recent']]);
  });
});
