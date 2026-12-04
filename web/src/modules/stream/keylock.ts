// Fullscreen plus Keyboard Lock for the Stream page, so keys Chrome keeps for itself reach the game.
//
// With the lock on (Chromium, page fullscreen only), a tap on Esc is an ordinary key: input.ts sends
// it to the host. Holding Esc gives the mouse back (the page's hold-Esc, 0.8 s), and Chrome leaves
// fullscreen after a longer hold. Without the API (Firefox, Safari) nothing is locked: a tap on Esc
// frees the mouse, and the ghost bar's Esc button and on-screen keys send Esc instead.

/** Keys locked while fullscreen. Each one lets that key, and the browser shortcuts built on it, reach the game. */
export const LOCK_KEYS: readonly string[] = [
  'Escape', // Chrome otherwise leaves pointer lock and fullscreen on a tap
  'Tab', // Ctrl+Tab, Ctrl+Shift+Tab (switch tabs)
  'MetaLeft', // the Windows / Super key (start menu, launcher)
  'MetaRight',
  'AltLeft', // Alt alone (window menu on some systems)
  'AltRight',
  'ContextMenu',
  ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`), // F1 help, F3 find, F5 reload, F6, F7, F11 fullscreen, F12 devtools
  ...Array.from({ length: 26 }, (_, i) => `Key${String.fromCharCode(65 + i)}`), // Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Q, Ctrl+R, Ctrl+S, ...
  ...Array.from({ length: 10 }, (_, i) => `Digit${i}`), // Ctrl+1..9 (jump to a tab)
  'ArrowLeft', // Alt+Left / Alt+Right (back, forward)
  'ArrowRight',
  'Backspace',
  'BrowserBack',
  'BrowserForward',
];

type Keyboard = { lock(codes?: string[]): Promise<void>; unlock(): void };
export type LockEnv = {
  doc: { fullscreenElement: unknown; documentElement: { requestFullscreen(): Promise<void> } };
  nav: { keyboard?: Partial<Keyboard> };
};

/** The page's real document and navigator. */
export const pageEnv = (): LockEnv => ({ doc: document, nav: navigator as LockEnv['nav'] });

/** Keyboard Lock, or null when this browser has none (anything but Chromium). */
export function keyboardOf(nav: LockEnv['nav']): Keyboard | null {
  const k = nav.keyboard;
  return k && typeof k.lock === 'function' && typeof k.unlock === 'function' ? (k as Keyboard) : null;
}

/** `locked`: the keys are ours. Otherwise `why` says what stopped it, for the toast. */
export type LockResult = { fullscreen: boolean; locked: boolean; why: string };

/**
 * Goes fullscreen (when not already) and locks LOCK_KEYS. Call it inside a user gesture (a click),
 * since Chrome refuses fullscreen without one. Never throws.
 */
export async function enterPlay({ doc, nav }: LockEnv): Promise<LockResult> {
  if (!doc.fullscreenElement) await doc.documentElement.requestFullscreen().catch(() => {});
  const fullscreen = !!doc.fullscreenElement;
  const kb = keyboardOf(nav);
  if (!kb) return { fullscreen, locked: false, why: 'this browser has no Keyboard Lock' };
  if (!fullscreen) return { fullscreen, locked: false, why: 'fullscreen did not start' };
  try {
    await kb.lock([...LOCK_KEYS]);
    return { fullscreen, locked: true, why: '' };
  } catch (e) {
    return { fullscreen, locked: false, why: (e as Error | null)?.message || (e as Error | null)?.name || 'the browser refused' };
  }
}

/** Gives the locked keys back to the browser (also safe without the API). */
export function releaseKeys({ nav }: LockEnv) {
  try {
    keyboardOf(nav)?.unlock();
  } catch {}
}
