import { describe, expect, it } from 'vitest';
import { EMULATORS, emulatorOf, sectionOf, shownSections } from './registry';

describe('emulator registry', () => {
  it('has unique ids and at least one shown section per emulator', () => {
    expect(new Set(EMULATORS.map((e) => e.id)).size).toBe(EMULATORS.length);
    for (const e of EMULATORS) expect(shownSections(e).length).toBeGreaterThan(0);
  });
  it('Dolphin shows Controllers, Launch options, Games folders and Art and details', () => {
    const d = emulatorOf('dolphin');
    expect(shownSections(d).map((s) => s.id)).toEqual(['controllers', 'launch', 'folders', 'art']);
  });
  it('melonDS shows Controllers first, like Dolphin', () => {
    const m = emulatorOf('melonds');
    expect(shownSections(m).map((s) => s.id)).toEqual(['controllers', 'launch', 'folders', 'art']);
    expect(sectionOf(m, null).id).toBe('controllers');
  });
  it('PCSX2 has the same sections', () => {
    const p = emulatorOf('pcsx2');
    expect(p.name).toBe('PCSX2');
    expect(shownSections(p).map((s) => s.id)).toEqual(['controllers', 'launch', 'folders', 'art']);
  });
  it('RPCS3 has the same sections', () => {
    const r = emulatorOf('rpcs3');
    expect(r.name).toBe('RPCS3');
    expect(shownSections(r).map((s) => s.id)).toEqual(['controllers', 'launch', 'folders', 'art']);
  });
  it('unknown ids fall back to the first entry', () => {
    expect(emulatorOf('nope').id).toBe('dolphin');
    expect(emulatorOf(null).id).toBe('dolphin');
    expect(sectionOf(emulatorOf('dolphin'), 'nope').id).toBe('controllers');
    expect(sectionOf(emulatorOf('dolphin'), 'art').id).toBe('art');
    expect(sectionOf(emulatorOf('dolphin'), 'folders').id).toBe('folders');
    expect(sectionOf(emulatorOf('dolphin'), undefined).id).toBe('controllers');
  });
});
