import { get } from 'svelte/store';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { updateCheck } from './update';

const serves = (answer: () => Response | Promise<Response>) => {
  const f = vi.fn(async (_url: string, _init?: RequestInit) => answer());
  vi.stubGlobal('fetch', f);
  return f;
};
const build = (id: unknown) => () => Response.json({ build: id });
afterEach(() => vi.unstubAllGlobals());

describe('the update check', () => {
  it('says nothing while the server has the build the tab loaded, and asks past the HTTP cache', async () => {
    const f = serves(build('a'));
    const u = updateCheck({ build: 'a', dismissed: [] });
    await u.check();
    expect(get(u.newer)).toBeNull();
    expect(f).toHaveBeenCalledWith('/build.json', expect.objectContaining({ cache: 'no-store' }));
  });

  it('names another build, and takes it back when the server is on the tab’s build again', async () => {
    serves(build('b'));
    const u = updateCheck({ build: 'a', dismissed: [] });
    await u.check();
    expect(get(u.newer)).toBe('b');
    serves(build('a'));
    await u.check();
    expect(get(u.newer)).toBeNull();
  });

  it('a dismissed build stays quiet, the next one does not', async () => {
    serves(build('b'));
    const tab = { build: 'a', dismissed: [] as string[] };
    const u = updateCheck(tab);
    await u.check();
    u.dismiss();
    expect(get(u.newer)).toBeNull();
    await u.check();
    expect(get(u.newer)).toBeNull();
    // the same tab after a client navigation to the new build's modules: a new check, the same memory
    const again = updateCheck(tab);
    await again.check();
    expect(get(again.newer)).toBeNull();
    serves(build('c'));
    await u.check();
    expect(get(u.newer)).toBe('c');
  });

  it.each([
    ['a server from before the file', () => new Response('Not found', { status: 404 })],
    ['an error', () => new Response('', { status: 502 })],
    ['a page instead of JSON', () => new Response('<!doctype html>')],
    ['no build in it', () => Response.json({})],
    ['a dev server’s empty build', build('')],
    ['no answer', () => Promise.reject(new TypeError('failed to fetch'))],
  ])('%s: no notice', async (_, answer) => {
    serves(answer);
    const u = updateCheck({ build: 'a', dismissed: [] });
    await u.check();
    expect(get(u.newer)).toBeNull();
  });

  it('a failed check does not take a known update away, a server without the file does', async () => {
    serves(build('b'));
    const u = updateCheck({ build: 'a', dismissed: [] });
    await u.check();
    serves(() => Promise.reject(new TypeError('restarting')));
    await u.check();
    expect(get(u.newer)).toBe('b');
    serves(() => new Response('', { status: 404 }));
    await u.check();
    expect(get(u.newer)).toBeNull();
  });

  it('a dev build never asks', async () => {
    const f = serves(build('b'));
    const u = updateCheck({ build: '', dismissed: [] });
    await u.check();
    expect(get(u.newer)).toBeNull();
    expect(f).not.toHaveBeenCalled();
  });
});
