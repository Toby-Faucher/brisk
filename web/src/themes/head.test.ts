import { afterEach, describe, expect, it, vi } from 'vitest';
import { DARK_QUERY, shadeOf } from './apply';
import { applySaved } from './head';
import { MODES, UI_IDS } from './registry';

// What Layout.astro puts in the page: the function's source, called with its options. Nothing else is in scope.
const run = (saved: string | null, systemDark: boolean) => {
  const dataset: Record<string, string> = {};
  const swaps: (() => void)[] = [];
  vi.stubGlobal('document', { documentElement: { dataset }, addEventListener: (_: string, f: () => void) => swaps.push(f) });
  vi.stubGlobal('localStorage', { getItem: () => saved });
  vi.stubGlobal('matchMedia', (q: string) => ({ matches: q === DARK_QUERY && systemDark }));
  const opts = { key: 'k', accents: ['mint', 'pink'], uis: UI_IDS, darkQuery: DARK_QUERY };
  new Function(`(${applySaved})(${JSON.stringify(opts)})`)();
  return Object.assign(dataset, { swap: () => swaps.forEach((f) => f()) }) as Record<string, string> & { swap: () => void };
};
const look = ({ swap: _, ...d }: ReturnType<typeof run>) => d;
afterEach(() => vi.unstubAllGlobals());

describe('head script', () => {
  it('nothing_saved_is_the_original_look_in_light_mode', () => {
    expect(look(run(null, true))).toEqual({ accent: 'mint', ui: 'brisk', mode: 'light' });
  });
  it('bento_saved_before_modes_existed_stays_light_on_a_dark_computer', () => {
    expect(run(JSON.stringify({ ui: 'bento' }), true).mode).toBe('light');
  });
  it('agrees_with_the_app_for_every_mode_and_computer', () => {
    for (const { id } of MODES)
      for (const dark of [false, true]) expect(run(JSON.stringify({ mode: id }), dark).mode, `${id} ${dark}`).toBe(shadeOf(id, dark));
  });
  it('a_page_swap_that_drops_the_attributes_gets_them_back', () => {
    const d = run(JSON.stringify({ ui: 'bento', mode: 'dark' }), false);
    delete d.ui;
    delete d.mode;
    d.swap();
    expect(look(d)).toEqual({ accent: 'mint', ui: 'bento', mode: 'dark' });
  });
  it('bad_json_leaves_the_page_to_the_css_defaults', () => {
    expect(look(run('{nope', true))).toEqual({});
  });
});
