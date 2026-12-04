import { describe, expect, it } from 'vitest';
import { currentDisplay, displaySize, matchNote, scaledKbps, sizeLabel } from './display';

describe('displaySize', () => {
  it('is the CSS screen size times devicePixelRatio', () => {
    expect(displaySize({ width: 2560, height: 1440 }, 1)).toEqual({ width: 2560, height: 1440 });
    expect(displaySize({ width: 2048, height: 1152 }, 1.25)).toEqual({ width: 2560, height: 1440 }); // 125 % scaling
    expect(displaySize({ width: 1440, height: 900 }, 2)).toEqual({ width: 2880, height: 1800 }); // a Retina laptop
  });
  it('rounds each side to an even number', () => {
    expect(displaySize({ width: 1366, height: 768 }, 1.1)).toEqual({ width: 1502, height: 844 }); // 1502.6, 844.8
    expect(displaySize({ width: 1281, height: 721 }, 1)).toEqual({ width: 1282, height: 722 });
  });
  it('shrinks a big screen to 3840 on the long side and keeps its shape', () => {
    expect(displaySize({ width: 5120, height: 2880 }, 1)).toEqual({ width: 3840, height: 2160 });
    expect(displaySize({ width: 2880, height: 5120 }, 1)).toEqual({ width: 2160, height: 3840 }); // portrait
    expect(displaySize({ width: 3440, height: 1440 }, 2)).toEqual({ width: 3840, height: 1608 }); // ultrawide 2x
  });
  it('never goes under 320 on a side', () => {
    expect(displaySize({ width: 300, height: 200 }, 1)).toEqual({ width: 320, height: 320 });
  });
  it('a bad ratio counts as 1, a missing size is null', () => {
    expect(displaySize({ width: 1920, height: 1080 }, 0)).toEqual({ width: 1920, height: 1080 });
    expect(displaySize({ width: 1920, height: 1080 }, Number.NaN)).toEqual({ width: 1920, height: 1080 });
    expect(displaySize({ width: 0, height: 1080 }, 1)).toBeNull();
    expect(displaySize({ width: Number.NaN, height: 1080 }, 1)).toBeNull();
  });
  it('currentDisplay reads the window, and is null without one', () => {
    expect(currentDisplay({ screen: { width: 2560, height: 1440 }, devicePixelRatio: 1 })).toEqual({ width: 2560, height: 1440 });
    expect(currentDisplay({ screen: { width: 2560, height: 1440 } })).toEqual({ width: 2560, height: 1440 });
    expect(currentDisplay({})).toBeNull();
    expect(currentDisplay(undefined)).toBeNull();
  });
});

describe('scaledKbps (same rule as hostd scaled_kbps)', () => {
  it('scales linearly with the pixel count and rounds to whole Mbps', () => {
    expect(scaledKbps(20000, 1920, 1080)).toBe(20000);
    expect(scaledKbps(20000, 2560, 1440)).toBe(36000); // 35.56 Mbps
    expect(scaledKbps(10000, 2560, 1440)).toBe(18000);
    expect(scaledKbps(40000, 2560, 1600)).toBe(79000);
    expect(scaledKbps(20000, 1280, 720)).toBe(9000);
  });
  it('stays in the bridge range, 1 to 150 Mbps', () => {
    expect(scaledKbps(40000, 3840, 2160)).toBe(150000);
    expect(scaledKbps(10000, 320, 320)).toBe(1000);
  });
});

describe('matchNote', () => {
  const qhd = { width: 2560, height: 1440 };
  it('names the size and the scaled bitrate', () => {
    expect(matchNote('balanced', qhd, true)).toBe(
      'New streams run at 2560×1440 (this display), Balanced at about 36 Mbps. A game with its own Advanced quality keeps it.',
    );
    expect(matchNote('crisp', qhd, true)).toContain('Crisp at about 71 Mbps');
  });
  it('off, or no screen size: 1080p', () => {
    expect(matchNote('fast', qhd, false)).toBe(
      'New streams run at 1920×1080, Fast at 10 Mbps. A game with its own Advanced quality keeps it.',
    );
    expect(matchNote('balanced', null, true)).toContain('did not report a screen size, so new streams run at 1920×1080');
  });
  it('sizeLabel', () => expect(sizeLabel(qhd)).toBe('2560×1440'));
});
