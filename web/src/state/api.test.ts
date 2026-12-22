import { afterEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { api, captureSecret, denied, setRoute } from './api';

function stubPage(href: string) {
  const m = new Map<string, string>();
  const replaceState = vi.fn();
  vi.stubGlobal('location', { href });
  vi.stubGlobal('history', { state: null, replaceState });
  vi.stubGlobal('sessionStorage', { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) });
  return { m, replaceState };
}

function stubFetch(status = 200, body: unknown = {}) {
  const f = vi.fn(async () => new Response(status === 204 ? null : JSON.stringify(body), { status }));
  vi.stubGlobal('fetch', f);
  return f;
}

afterEach(() => vi.unstubAllGlobals());

describe('api', () => {
  it('captures_secret_from_url_and_strips_it', () => {
    const { m, replaceState } = stubPage('http://localhost:8443/library?s=abc123&x=1#top');
    captureSecret();
    expect(m.get('brisk.secret')).toBe('abc123');
    expect(String(replaceState.mock.calls[0][2])).toBe('http://localhost:8443/library?x=1#top');
  });

  it('sends_secret_on_every_call', async () => {
    const { m } = stubPage('http://localhost:8443/');
    m.set('brisk.secret', 'sek');
    const f = stubFetch(204);
    await api.launch('570');
    await api.games().catch(() => {});
    const [postUrl, post] = f.mock.calls[0] as unknown as [string, RequestInit];
    const [getUrl, getInit] = f.mock.calls[1] as unknown as [string, RequestInit];
    expect(postUrl).toBe('/api/launch');
    expect(post.method).toBe('POST');
    expect((post.headers as Record<string, string>)['x-brisk-secret']).toBe('sek');
    expect(post.body).toBe('{"appid":570}');
    expect(getUrl).toBe('/api/games');
    expect((getInit.headers as Record<string, string>)['x-brisk-secret']).toBe('sek');
  });

  it('sends the Big Picture toggle and the view to the selected machine through a hub', async () => {
    stubPage('http://localhost:8443/');
    const f = stubFetch(200, {});
    setRoute('games-vm');
    try {
      await api.play();
      await api.putDesktop(true);
      await api.showView('steam');
    } finally {
      setRoute(null);
    }
    const calls = f.mock.calls as unknown as [string, RequestInit][];
    expect(calls.map(([url, i]) => [i.method, url, i.body])).toEqual([
      ['GET', '/api/m/games-vm/stream/play', undefined],
      ['PUT', '/api/m/games-vm/stream/desktop', '{"on":true}'],
      ['POST', '/api/m/games-vm/stream/view', '{"show":"steam"}'],
    ]);
  });

  it('keeps_a_captured_secret_in_localstorage_for_bookmarks', async () => {
    const { m } = stubPage('http://localhost:8443/?s=abc123');
    const local = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => local.get(k) ?? null,
      setItem: (k: string, v: string) => void local.set(k, v),
    });
    captureSecret();
    expect(local.get('brisk.secret')).toBe('abc123');
    m.clear(); // a new tab opened from a bookmark of the bare URL
    const f = stubFetch(204);
    await api.launch('1');
    expect(((f.mock.calls[0] as unknown as [string, RequestInit])[1].headers as Record<string, string>)['x-brisk-secret']).toBe('abc123');
  });

  it('putLayout_carries_machine_colours_and_keeps_the_array_form', async () => {
    stubPage('https://bawn.tail0.ts.net:8443/');
    const f = stubFetch(200, { homeOrder: ['1'], machineColors: { a: '#112233' } });
    const r: { machineColors?: Record<string, string> } = await api.putLayout({ machineColors: { a: '#112233', b: null } });
    expect(r.machineColors).toEqual({ a: '#112233' });
    expect(JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string)).toEqual({
      machineColors: { a: '#112233', b: null },
    });
    await api.putLayout(['1']);
    expect(JSON.parse((f.mock.calls[1] as unknown as [string, RequestInit])[1].body as string)).toEqual({ homeOrder: ['1'] });
  });

  it('works_without_a_secret_and_survives_broken_storage', async () => {
    stubPage('https://bawn.tail0.ts.net:8443/');
    vi.stubGlobal('localStorage', {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('denied');
      },
    });
    const f = stubFetch(200, { name: 'bawn' });
    await expect(api.host()).resolves.toMatchObject({ name: 'bawn' });
    const h = (f.mock.calls[0] as unknown as [string, RequestInit])[1].headers as Record<string, string>;
    expect(h['x-brisk-secret']).toBeUndefined();
    expect(h['x-brisk-csrf']).toBe('1');
  });

  it('flags_403_as_denied_until_a_call_succeeds', async () => {
    stubPage('https://bawn.tail0.ts.net:8443/');
    stubFetch(403);
    await expect(api.games()).rejects.toMatchObject({ status: 403 });
    expect(get(denied)).toBe(true);
    stubFetch(200, { games: [], ownedAvailable: true });
    await api.games();
    expect(get(denied)).toBe(false);
  });

  it('maps_error_json_to_thrown_message', async () => {
    stubPage('http://localhost:8443/');
    stubFetch(429, { error: 'restarted a moment ago' });
    await expect(api.restartSunshine()).rejects.toMatchObject({ message: 'restarted a moment ago', status: 429 });
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('<html>', { status: 502, statusText: 'Bad Gateway' })),
    );
    await expect(api.host()).rejects.toThrow('502');
  });
});

describe('route', () => {
  it('scopes the emulator controls path to the selected machine', async () => {
    const { route, setRoute } = await import('./api');
    setRoute('m1');
    for (const p of ['/api/launch/defaults', '/api/games/steam%3A620/launch']) expect(route(p)).toBe(`/api/m/m1/${p.slice(5)}`);
    expect(route('/api/emulators/dolphin/controls/classic')).toBe('/api/m/m1/emulators/dolphin/controls/classic');
    expect(route('/api/prefs')).toBe('/api/prefs');
    setRoute(null);
    expect(route('/api/emulators/dolphin/controls/classic')).toBe('/api/emulators/dolphin/controls/classic');
  });
});

describe('uploads and scan calls', () => {
  it('go to the selected machine, or to the machine named, and send x-offset', async () => {
    stubPage('http://localhost:8443/');
    const { route, setRoute } = await import('./api');
    setRoute('m1');
    expect(route('/api/uploads/abc')).toBe('/api/m/m1/uploads/abc');
    expect(route('/api/library/scan')).toBe('/api/m/m1/library/scan');
    const f = stubFetch(200, { offset: 5 });
    await api.uploadsFor(null).put('abc', 3, new Blob(['xy']));
    await api.uploadsFor('m2').put('abc', 3, new Blob(['xy']));
    await api.scanLibrary('m2', true);
    await api.removeGame('emu:dolphin:RMCE01');
    const urls = f.mock.calls.map((c) => (c as unknown as [string])[0]);
    expect(urls).toEqual([
      '/api/m/m1/uploads/abc',
      '/api/m/m2/uploads/abc',
      '/api/m/m2/library/scan?include_removed=1',
      '/api/m/m1/games/emu%3Adolphin%3ARMCE01',
    ]);
    const init = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(init[1].method).toBe('PUT');
    expect((init[1].headers as Record<string, string>)['x-offset']).toBe('3');
    setRoute(null);
  });
});

describe('removeGame', () => {
  it('sends the id form to a new hostd and the number form to an old one', async () => {
    stubPage('http://localhost:8443/');
    const { setRoute } = await import('./api');
    setRoute('new');
    stubFetch(200, { games: [{ appid: 620, id: 'steam:620' }], idScheme: 1 });
    await api.games();
    setRoute('old');
    stubFetch(200, { games: [{ appid: 620 }] });
    await api.games();
    const f = stubFetch(200, {});
    setRoute('new');
    await api.removeGame('steam:620');
    setRoute('old');
    await api.removeGame('steam:620');
    const urls = f.mock.calls.map((c) => (c as unknown as [string])[0]);
    expect(urls).toEqual(['/api/m/new/games/steam%3A620', '/api/m/old/games/620']);
    setRoute(null);
  });
});

describe('tags', () => {
  it('encodes the tag id in the path', async () => {
    stubPage('http://localhost:8443/');
    const f = stubFetch(204);
    await api.putTag('a/b c', { name: 'x', color: 'mint', pinned: false } as never);
    await api.deleteTag('a/b c');
    expect(f.mock.calls.map((c) => (c as unknown as [string])[0])).toEqual(['/api/notes/tags/a%2Fb%20c', '/api/notes/tags/a%2Fb%20c']);
  });
});

describe('call timeout', () => {
  // A fetch that only ends when its signal aborts, like a host that never answers.
  const hang = () =>
    vi.stubGlobal(
      'fetch',
      vi.fn(
        (_: string, init: RequestInit) =>
          new Promise((_, no) => init.signal?.addEventListener('abort', () => no(new DOMException('aborted', 'AbortError')))),
      ),
    );
  afterEach(() => vi.useRealTimers());

  it('fails a call that takes longer than the default with a plain message', async () => {
    vi.useFakeTimers();
    stubPage('http://localhost:8443/');
    hang();
    const p = api.host();
    const seen = expect(p).rejects.toMatchObject({ message: 'Request timed out', status: 0 });
    await vi.advanceTimersByTimeAsync(14_999);
    await vi.advanceTimersByTimeAsync(1);
    await seen;
  });

  it('gives quit 30 s', async () => {
    vi.useFakeTimers();
    stubPage('http://localhost:8443/');
    hang();
    let done = false;
    const p = api.quit('570').finally(() => (done = true));
    p.catch(() => {});
    await vi.advanceTimersByTimeAsync(20_000);
    expect(done).toBe(false);
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(p).rejects.toThrow('Request timed out');
  });

  it('puts no limit on uploads and clears the timer after an answer', async () => {
    vi.useFakeTimers();
    stubPage('http://localhost:8443/');
    stubFetch(200, { name: 'n' });
    await api.host();
    expect(vi.getTimerCount()).toBe(0);
    hang();
    let done = false;
    void api
      .uploadsFor(null)
      .finish('id')
      .catch(() => {})
      .finally(() => (done = true));
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(done).toBe(false);
  });

  it('keeps a real error as it was', async () => {
    stubPage('http://localhost:8443/');
    stubFetch(500, { error: 'boom' });
    await expect(api.host()).rejects.toMatchObject({ message: 'boom', status: 500 });
  });
});
