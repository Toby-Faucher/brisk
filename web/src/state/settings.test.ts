import { afterEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

function memStorage() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), m };
}

async function fresh() {
  vi.resetModules();
  return (await import('./settings')).settings;
}

afterEach(() => vi.unstubAllGlobals());

describe('settings', () => {
  it('defaults_are_mint_automatic', async () => {
    vi.stubGlobal('localStorage', memStorage());
    expect(get(await fresh())).toEqual({
      accent: 'mint',
      ui: 'brisk',
      mode: 'light',
      sounds: true,
      shaders: true,
      defaultPreset: 'auto',
      clipboardSync: true,
      replaySeconds: 0,
      keepAwake: true,
      matchDisplay: true,
      padExtras: false,
      padActions: { L4: 'menu', R4: 'stats', PL: 'none', PR: 'none' },
    });
  });

  it('match_display_is_on_unless_saved_off', async () => {
    const st = memStorage();
    vi.stubGlobal('localStorage', st);
    st.setItem('brisk.settings', JSON.stringify({ defaultPreset: 'crisp' })); // saved before the setting existed
    expect(get(await fresh()).matchDisplay).toBe(true);
    st.setItem('brisk.settings', JSON.stringify({ matchDisplay: false }));
    expect(get(await fresh()).matchDisplay).toBe(false);
    st.setItem('brisk.settings', JSON.stringify({ matchDisplay: 'yes' }));
    expect(get(await fresh()).matchDisplay).toBe(true);
  });

  it('controller_extras_are_off_until_asked_for_and_bad_actions_fall_back', async () => {
    const st = memStorage();
    vi.stubGlobal('localStorage', st);
    st.setItem('brisk.settings', JSON.stringify({ padExtras: 1, padActions: { L4: 'shot', R4: 'nope' } }));
    const v = get(await fresh());
    expect(v.padExtras).toBe(false);
    expect(v.padActions).toEqual({ L4: 'shot', R4: 'stats', PL: 'none', PR: 'none' });
  });

  it('unknown_ui_style_falls_back_and_known_one_persists', async () => {
    const ls = memStorage();
    ls.m.set('brisk.settings', JSON.stringify({ ui: 'nope' }));
    vi.stubGlobal('localStorage', ls);
    expect(get(await fresh()).ui).toBe('brisk');
    ls.m.set('brisk.settings', JSON.stringify({ ui: 'bento' }));
    expect(get(await fresh()).ui).toBe('bento');
  });

  it('mode_saved_before_the_setting_existed_is_light_and_a_chosen_one_persists', async () => {
    const ls = memStorage();
    ls.m.set('brisk.settings', JSON.stringify({ ui: 'bento' }));
    vi.stubGlobal('localStorage', ls);
    expect(get(await fresh()).mode).toBe('light');
    ls.m.set('brisk.settings', JSON.stringify({ mode: 'sepia' }));
    expect(get(await fresh()).mode).toBe('light');
    (await fresh()).update((v) => ({ ...v, mode: 'system' }));
    expect(get(await fresh()).mode).toBe('system');
  });

  it('survives_throwing_localstorage', async () => {
    const boom = () => {
      throw new Error('denied');
    };
    vi.stubGlobal('localStorage', { getItem: boom, setItem: boom });
    const s = await fresh();
    expect(get(s).accent).toBe('mint');
    expect(() => s.update((v) => ({ ...v, sounds: false }))).not.toThrow();
    expect(get(s).sounds).toBe(false);
  });

  it('persists_changes', async () => {
    const ls = memStorage();
    vi.stubGlobal('localStorage', ls);
    (await fresh()).update((v) => ({ ...v, accent: 'pink', defaultPreset: 'crisp' }));
    const again = get(await fresh());
    expect(again.accent).toBe('pink');
    expect(again.defaultPreset).toBe('crisp');
    expect(again.shaders).toBe(true);
  });
});
