import { describe, expect, it, vi } from 'vitest';
import { LOCK_KEYS, enterPlay, keyboardOf, releaseKeys, type LockEnv } from './keylock';

/** A page whose fullscreen request works (or not) and whose Keyboard Lock is `kb`. */
function env(kb?: Partial<{ lock: (c?: string[]) => Promise<void>; unlock: () => void }>, fullscreenWorks = true) {
  const doc = {
    fullscreenElement: null as unknown,
    documentElement: {
      requestFullscreen: vi.fn(async () => {
        if (!fullscreenWorks) throw new TypeError('Permissions check failed');
        doc.fullscreenElement = doc.documentElement;
      }),
    },
  };
  return { doc, nav: kb ? { keyboard: kb } : {} } satisfies LockEnv;
}

describe('LOCK_KEYS', () => {
  it('holds Esc and the keys browser shortcuts eat', () => {
    for (const k of ['Escape', 'Tab', 'MetaLeft', 'MetaRight', 'F1', 'F5', 'F11', 'F12', 'KeyW', 'KeyT', 'KeyN', 'Digit1'])
      expect(LOCK_KEYS).toContain(k);
    expect(new Set(LOCK_KEYS).size).toBe(LOCK_KEYS.length);
  });
});

describe('enterPlay', () => {
  it('goes fullscreen, then locks LOCK_KEYS', async () => {
    const lock = vi.fn(async () => {});
    const e = env({ lock, unlock: vi.fn() });
    expect(await enterPlay(e)).toEqual({ fullscreen: true, locked: true, why: '' });
    expect(e.doc.documentElement.requestFullscreen).toHaveBeenCalledTimes(1);
    expect(lock).toHaveBeenCalledWith([...LOCK_KEYS]);
  });

  it('already fullscreen: no second request', async () => {
    const e = env({ lock: vi.fn(async () => {}), unlock: vi.fn() });
    e.doc.fullscreenElement = {};
    expect((await enterPlay(e)).locked).toBe(true);
    expect(e.doc.documentElement.requestFullscreen).not.toHaveBeenCalled();
  });

  it('no Keyboard Lock (Firefox, Safari): fullscreen only, and says why', async () => {
    const e = env();
    expect(await enterPlay(e)).toEqual({ fullscreen: true, locked: false, why: 'this browser has no Keyboard Lock' });
    const half = env({ lock: vi.fn(async () => {}) }); // no unlock: not the real API
    expect((await enterPlay(half)).locked).toBe(false);
  });

  it('fullscreen refused: nothing is locked (the lock only works in fullscreen)', async () => {
    const lock = vi.fn(async () => {});
    expect(await enterPlay(env({ lock, unlock: vi.fn() }, false))).toEqual({
      fullscreen: false,
      locked: false,
      why: 'fullscreen did not start',
    });
    expect(lock).not.toHaveBeenCalled();
  });

  it('a refused lock is reported, never thrown', async () => {
    const e = env({ lock: vi.fn(async () => Promise.reject(new DOMException('not allowed', 'InvalidStateError'))), unlock: vi.fn() });
    expect(await enterPlay(e)).toEqual({ fullscreen: true, locked: false, why: 'not allowed' });
  });
});

describe('releaseKeys', () => {
  it('unlocks, and is safe without the API or when unlock throws', () => {
    const unlock = vi.fn();
    releaseKeys(env({ lock: vi.fn(), unlock }));
    expect(unlock).toHaveBeenCalledTimes(1);
    expect(() => releaseKeys(env())).not.toThrow();
    expect(() =>
      releaseKeys(
        env({
          lock: vi.fn(),
          unlock: () => {
            throw new Error('x');
          },
        }),
      ),
    ).not.toThrow();
    expect(keyboardOf({})).toBeNull();
  });
});
