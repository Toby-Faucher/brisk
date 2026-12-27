import { describe, expect, it } from 'vitest';
import { applyUi, bindMode, nextUi } from './apply';
import { DEFAULT_UI, UI_IDS, UI_THEMES, type Mode } from './registry';

describe('ui styles', () => {
  it('registry_ids_are_unique_and_start_with_the_default', () => {
    expect(new Set(UI_IDS).size).toBe(UI_THEMES.length);
    expect(UI_IDS[0]).toBe(DEFAULT_UI);
  });
  it('applyUi_sets_known_ids_and_falls_back_for_unknown', () => {
    const root = { dataset: {} as DOMStringMap };
    applyUi(root, 'bento');
    expect(root.dataset.ui).toBe('bento');
    applyUi(root, 'nope');
    expect(root.dataset.ui).toBe(DEFAULT_UI);
  });
  it('nextUi_wraps_both_ways', () => {
    expect(nextUi(UI_IDS[UI_IDS.length - 1])).toBe(UI_IDS[0]);
    expect(nextUi(UI_IDS[0], -1)).toBe(UI_IDS[UI_IDS.length - 1]);
    expect(nextUi(UI_IDS[0])).toBe(UI_IDS[1]);
  });
});

function fake(mode: Mode, dark: boolean) {
  const subs = new Set<(s: { mode: Mode }) => void>();
  const listeners = new Set<() => void>();
  const media = {
    matches: dark,
    addEventListener: (_: 'change', f: () => void) => void listeners.add(f),
    removeEventListener: (_: 'change', f: () => void) => void listeners.delete(f),
  };
  return {
    media,
    listeners,
    store: {
      subscribe: (f: (s: { mode: Mode }) => void) => {
        subs.add(f);
        f({ mode });
        return () => void subs.delete(f);
      },
    },
    set: (m: Mode) => subs.forEach((f) => f({ mode: m })),
    computer: (d: boolean) => {
      media.matches = d;
      listeners.forEach((f) => f());
    },
  };
}

describe('mode', () => {
  it('match_follows_the_computer_live_and_light_and_dark_do_not', () => {
    const root = { dataset: {} as DOMStringMap };
    const f = fake('system', false);
    const stop = bindMode(f.store, root, f.media);
    expect(root.dataset.mode).toBe('light');
    f.computer(true);
    expect(root.dataset.mode).toBe('dark');
    f.computer(false);
    expect(root.dataset.mode).toBe('light');
    f.set('dark');
    expect(root.dataset.mode).toBe('dark');
    f.computer(true);
    f.set('light');
    expect(root.dataset.mode).toBe('light');
    f.computer(false);
    f.computer(true);
    expect(root.dataset.mode).toBe('light');
    f.set('system');
    expect(root.dataset.mode).toBe('dark');
    stop();
    expect(f.listeners.size).toBe(0);
  });
});
