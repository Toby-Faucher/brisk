import { describe, expect, it } from 'vitest';
import { applyUi, nextUi } from './apply';
import { DEFAULT_UI, UI_IDS, UI_THEMES } from './registry';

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
