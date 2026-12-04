// Match my display: the stream size from this screen, and the bitrate a named preset gets at that size.
// The bitrate rule is the same as hostd's `scaled_kbps` (crates/brisk-hostd/src/stream.rs), which is
// what the host really uses; the copy here only labels it.
import type { Preset } from './api';

export type Size = { width: number; height: number };
/** The bridge's accepted side lengths. */
export const MIN_PX = 320;
export const MAX_PX = 3840;
/** Named presets at 1920x1080 (hostd's numbers). */
export const PRESET_KBPS: Record<Exclude<Preset, 'custom'>, number> = { fast: 10000, balanced: 20000, crisp: 40000 };
const BASE_PX = 1920 * 1080;

const even = (n: number) => Math.round(n / 2) * 2;

/** The screen in device pixels (CSS size x devicePixelRatio), shrunk to fit 3840 on its long side
 *  (aspect kept), each side rounded to an even number and at least 320. Null when the browser gives no size. */
export function displaySize(screen: { width: number; height: number }, dpr: number): Size | null {
  const r = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  let w = screen.width * r;
  let h = screen.height * r;
  if (!(w > 0 && h > 0) || !Number.isFinite(w) || !Number.isFinite(h)) return null;
  const k = Math.min(1, MAX_PX / Math.max(w, h));
  w *= k;
  h *= k;
  const side = (n: number) => Math.min(MAX_PX, Math.max(MIN_PX, even(n)));
  return { width: side(w), height: side(h) };
}

/** This browser's display, or null outside a browser. */
export function currentDisplay(
  win: { screen?: { width: number; height: number }; devicePixelRatio?: number } | undefined = globalThis.window,
): Size | null {
  return win?.screen ? displaySize(win.screen, win.devicePixelRatio ?? 1) : null;
}

/** A named preset's bitrate scaled linearly by pixel count, rounded to whole Mbps, 1-150 Mbps. */
export function scaledKbps(baseKbps: number, width: number, height: number): number {
  const kbps = (baseKbps * width * height) / BASE_PX;
  return Math.min(150000, Math.max(1000, Math.round(kbps / 1000) * 1000));
}

/** '2560×1440'. */
export const sizeLabel = (s: Size) => `${s.width}×${s.height}`;

const NAME: Record<Exclude<Preset, 'custom'>, string> = { fast: 'Fast', balanced: 'Balanced', crisp: 'Crisp' };

/** Settings' line under Match my display: the size and bitrate new streams will use. */
export function matchNote(preset: Preset, size: Size | null, on: boolean): string {
  const p = preset === 'custom' ? 'balanced' : preset;
  const keep = 'A game with its own Advanced quality keeps it.';
  if (!on) return `New streams run at 1920×1080, ${NAME[p]} at ${PRESET_KBPS[p] / 1000} Mbps. ${keep}`;
  if (!size) return `This browser did not report a screen size, so new streams run at 1920×1080. ${keep}`;
  const mbps = scaledKbps(PRESET_KBPS[p], size.width, size.height) / 1000;
  return `New streams run at ${sizeLabel(size)} (this display), ${NAME[p]} at about ${mbps} Mbps. ${keep}`;
}
