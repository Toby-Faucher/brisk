import { describe, expect, it } from 'vitest';
import { advancedReq, edgeReveal, holdEsc, parseRate, qualityLine, qualityName, rateLine } from './ghostbar';

describe('edgeReveal', () => {
  it('reveals_at_top_edge', () => {
    expect(edgeReveal(4, false, false)).toBe(true);
    expect(edgeReveal(0, false, false)).toBe(true);
    expect(edgeReveal(5, false, false)).toBe(false);
    expect(edgeReveal(300, true, true)).toBe(true); // on the bar
  });
  it('stays_while_menu_open', () => {
    expect(edgeReveal(500, true, false, true, 5000)).toBe(true);
  });
  it('hides_600ms_after_leave', () => {
    expect(edgeReveal(500, true, false, false, 599)).toBe(true);
    expect(edgeReveal(500, true, false, false, 600)).toBe(false);
    expect(edgeReveal(500, false, false, false, 100)).toBe(false); // hidden stays hidden off the edge
  });
});

describe('holdEsc', () => {
  it('hold_esc_fires_after_800ms', () => {
    const h = holdEsc();
    expect(h.press(1000)).toEqual({ progress: 0, fired: false });
    expect(h.tick(1400).progress).toBeCloseTo(0.5);
    expect(h.tick(1799).fired).toBe(false);
    expect(h.tick(1800)).toEqual({ progress: 1, fired: true });
    expect(h.release(1900)).toEqual({ progress: 0, fired: false });
  });
  it('esc_tap_does_not_fire', () => {
    const h = holdEsc();
    h.press(0);
    expect(h.release(120)).toEqual({ progress: 0, fired: false });
    expect(h.tick(2000)).toEqual({ progress: 0, fired: false });
  });
  it('auto_repeat_ignored', () => {
    const h = holdEsc();
    h.press(0);
    h.press(500); // keydown auto-repeat must not restart the hold
    h.press(700);
    expect(h.tick(800).fired).toBe(true);
    h.release(900);
    h.press(1000); // a new hold starts over
    expect(h.tick(1500).fired).toBe(false);
  });
});

describe('advancedReq', () => {
  it('turns the Advanced panel into a custom StreamReq with its codec', () => {
    expect(advancedReq({ res: '2560x1440', fps: 120, bitrateKbps: 30000, codec: 'hevc' })).toEqual({
      preset: 'custom',
      width: 2560,
      height: 1440,
      fps: 120,
      bitrateKbps: 30000,
      codec: 'hevc',
    });
    expect(advancedReq({ res: '1920x1080', fps: 60, bitrateKbps: 20000, codec: 'h264' }).codec).toBe('h264');
  });
});

describe('quality label', () => {
  const qhd = { width: 2560, height: 1440, fps: 60, bitrateKbps: 36000 };
  it('shows the size the stream really runs at', () => {
    expect(qualityName('balanced', qhd)).toBe('Balanced · 2560×1440');
    expect(qualityName('custom', { width: 1280, height: 720 })).toBe('Custom · 1280×720');
    expect(qualityLine('balanced', 'h264', qhd)).toBe('2560×1440 · 60 fps · H.264 · 36 Mbps');
    expect(qualityLine('custom', 'hevc', { width: 1280, height: 720, fps: 120, bitrateKbps: 8000 })).toBe(
      '1280×720 · 120 fps · HEVC · 8 Mbps',
    );
  });
  it("says when the host's output could not take the stream's size", () => {
    expect(qualityLine('balanced', 'h264', { ...qhd, hostSize: [2560, 1440] })).toBe('2560×1440 · 60 fps · H.264 · 36 Mbps');
    expect(qualityLine('balanced', 'h264', { ...qhd, hostSize: [1920, 1080] })).toBe(
      '2560×1440 · 60 fps · H.264 · 36 Mbps · scaled from 1920×1080',
    );
  });
  it('an old hostd without the numbers: the name, and 1080p for a named preset', () => {
    expect(qualityName('crisp', null)).toBe('Crisp');
    expect(qualityName(null, {})).toBe('Custom');
    expect(qualityLine('crisp', 'h264', { width: null, height: null })).toBe('1080p · 60 fps · H.264 · 40 Mbps');
    expect(qualityLine('custom', 'h264', undefined)).toBe('custom · H.264');
  });
});

describe('automatic bitrate', () => {
  const line = (step: number, why: number) => rateLine(parseRate((step + 1) | (why << 4), 20000)!);
  it('says the bitrate now and why it dropped', () => {
    expect(line(0, 0)).toBe('Automatic · full 20 Mbps');
    expect(line(3, 1)).toBe('Automatic · 8.4 of 20 Mbps, slow connection');
    expect(line(8, 2)).toBe('Automatic · 2 of 20 Mbps, frames were dropped');
    expect(line(0, 3)).toBe('Automatic · fixed at 20 Mbps, Sunshine needs an update');
  });
  it('is nothing for a fixed preset or an old bridge', () => {
    expect(parseRate(0, 20000)).toBeNull();
    expect(parseRate(1, null)).toBeNull();
  });
});
