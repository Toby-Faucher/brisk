// Fullscreen and Keyboard Lock in real Chromium. The headless shell has no navigator.keyboard.lock
// that works without a window, so the lock itself is a stub; fullscreen is the real one.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { LOCK_KEYS, enterPlay, pageEnv, releaseKeys } from './keylock';

const real = Object.getOwnPropertyDescriptor(Navigator.prototype, 'keyboard');
function stubKeyboard(kb: unknown) {
  Object.defineProperty(navigator, 'keyboard', { value: kb, configurable: true });
}
afterEach(async () => {
  delete (navigator as { keyboard?: unknown }).keyboard; // back to the prototype's
  if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
});

/** Runs `f` inside a real click, the gesture Chrome wants for fullscreen. */
async function inClick<T>(f: () => Promise<T>): Promise<T> {
  const b = document.body.appendChild(document.createElement('button'));
  b.textContent = 'play';
  const out = new Promise<T>((resolve, reject) => b.addEventListener('click', () => f().then(resolve, reject), { once: true }));
  await userEvent.click(b);
  b.remove();
  return out;
}

describe('keylock in Chromium', () => {
  it('Chromium has the Keyboard Lock API', () => {
    expect(real).toBeDefined();
  });

  it('a click goes fullscreen and asks for the lock; releaseKeys unlocks', async () => {
    const kb = { lock: vi.fn(async () => {}), unlock: vi.fn() };
    stubKeyboard(kb);
    const r = await inClick(() => enterPlay(pageEnv()));
    expect(r).toEqual({ fullscreen: true, locked: true, why: '' });
    expect(document.fullscreenElement).toBe(document.documentElement);
    expect(kb.lock).toHaveBeenCalledWith([...LOCK_KEYS]);
    releaseKeys(pageEnv());
    expect(kb.unlock).toHaveBeenCalledTimes(1);
  });

  it('without navigator.keyboard (Firefox, Safari) it still goes fullscreen and says why', async () => {
    stubKeyboard(undefined);
    const r = await inClick(() => enterPlay(pageEnv()));
    expect(r).toEqual({ fullscreen: true, locked: false, why: 'this browser has no Keyboard Lock' });
    expect(() => releaseKeys(pageEnv())).not.toThrow();
  });
});
