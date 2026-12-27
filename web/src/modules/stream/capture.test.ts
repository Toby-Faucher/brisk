import { describe, expect, it, vi } from 'vitest';
import { fileName, hotkey, reserveHotkeys } from './capture';

const k = (code: string, m: Partial<Record<'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey', boolean>> = {}) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...m,
});

describe('hotkey', () => {
  it('ctrl_alt_b_is_the_menu_and_never_reaches_the_game', () => {
    const win = new EventTarget();
    const on = vi.fn();
    const game = vi.fn();
    let active = true;
    const off = reserveHotkeys(win, () => active, on);
    win.addEventListener('keydown', game);
    win.addEventListener('keyup', game);
    const send = (type: string, m = {}) =>
      win.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), k('KeyB', m), { repeat: false }, m));
    const both = { ctrlKey: true, altKey: true };
    send('keydown', both);
    send('keydown', { ...both, repeat: true });
    send('keyup'); // Ctrl and Alt went up first
    expect(on.mock.calls).toEqual([['menu']]);
    expect(game).not.toHaveBeenCalled();
    send('keydown', { altKey: true });
    active = false;
    send('keydown', both);
    expect(game).toHaveBeenCalledTimes(2);
    expect(on).toHaveBeenCalledTimes(1);
    off();
  });
  describe('keys the game already holds', () => {
    const setup = () => {
      const win = new EventTarget();
      const on = vi.fn();
      const seen: string[] = [];
      reserveHotkeys(win, () => true, on);
      for (const t of ['keydown', 'keyup']) win.addEventListener(t, (e) => seen.push(`${t} ${(e as KeyboardEvent).code}`));
      const send = (type: string, m = {}) =>
        win.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), k('KeyS'), { repeat: false }, m));
      return { on, seen, send };
    };
    const both = { ctrlKey: true, altKey: true };

    it('a key held before Ctrl+Alt still gets its keyup, and is no hotkey', () => {
      const { on, seen, send } = setup();
      send('keydown'); // walking back
      send('keydown', { ...both, repeat: true }); // Ctrl (crouch) and Alt go down meanwhile
      send('keyup', both);
      expect(seen.at(-1)).toBe('keyup KeyS');
      expect(on).not.toHaveBeenCalled();
    });

    it('a hotkey whose keyup was lost does not swallow the keyup of the next plain press', () => {
      const { on, seen, send } = setup();
      send('keydown', both); // the shot; another window took its keyup
      send('keydown');
      send('keyup');
      expect(seen).toEqual(['keydown KeyS', 'keyup KeyS']);
      expect(on).toHaveBeenCalledTimes(1);
    });
  });
  it('ctrl_alt_s_and_r_only', () => {
    expect(hotkey(k('KeyS', { ctrlKey: true, altKey: true }))).toBe('shot');
    expect(hotkey(k('KeyR', { ctrlKey: true, altKey: true }))).toBe('clip');
    expect(hotkey(k('KeyS', { ctrlKey: true }))).toBeNull(); // Ctrl+S goes to the game
    expect(hotkey(k('KeyR', { ctrlKey: true, altKey: true, shiftKey: true }))).toBeNull();
    expect(hotkey(k('KeyT', { ctrlKey: true, altKey: true }))).toBeNull();
    // AltGr (Windows reports Ctrl+Alt with it): a typed character, not our shortcut.
    expect(hotkey({ ...k('KeyS', { ctrlKey: true, altKey: true }), getModifierState: (m: string) => m === 'AltGraph' })).toBeNull();
    expect(hotkey({ ...k('KeyS', { ctrlKey: true, altKey: true }), getModifierState: () => false })).toBe('shot');
  });
});

describe('fileName', () => {
  const d = new Date(2026, 9, 5, 7, 8, 9);
  it('game_or_desktop_and_local_time', () => {
    expect(fileName('Pepper Grinder', 'png', d)).toBe('brisk-pepper-grinder-20261005-070809.png');
    expect(fileName(null, 'mp4', d)).toBe('brisk-desktop-20261005-070809.mp4');
    expect(fileName('Café: Ünïcode / ../x', 'mp4', d)).toBe('brisk-cafe-unicode-x-20261005-070809.mp4');
    expect(fileName('★★★', 'png', d)).toBe('brisk-desktop-20261005-070809.png');
  });
});
