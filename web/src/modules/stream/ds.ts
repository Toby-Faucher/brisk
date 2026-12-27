// Where the two DS screens are in the streamed picture, and where a pointer lands on them. Pure functions;
// the window itself is DsPopout.svelte. The layout maths follows melonDS 1.1 (ScreenLayout.cpp, `Setup`), so the
// cuts are exact for every "Even" sizing. Other sizings and the hybrid layout are not offered.
import { ABS_MAX } from '../../lib/input';
import type { Point } from '../../lib/second';
import type { DsLayout } from '../../state/api';
import { safeGet, safeSet } from '../../state/storage';

export type Rect = { x: number; y: number; w: number; h: number };
export type Screen = 'top' | 'bottom';
/** melonDS's defaults, which brisk's starting config keeps; used until hostd answers, and for an old hostd. */
export const DEFAULT_LAYOUT: DsLayout = {
  rotation: 0,
  gap: 0,
  layout: 0,
  sizing: 0,
  swap: false,
  integerScaling: false,
  aspectTop: 0,
  aspectBottom: 0,
};

const DS_W = 256;
const DS_H = 192;
/** `aspectRatios` in Screen.h by id, as a stretch of 4:3. Id 3 ("window") follows the window's shape. */
const STRETCH: Record<number, number> = { 0: 1, 1: 4 / 3, 2: 7 / 4, 4: 5 / 4 };

/** False when melonDS shows the screens in a way the page cannot cut apart. */
export const canCut = (l: DsLayout) => l.sizing === 0 && l.layout <= 2;

/** The host's screen inside the frame: centred, with bars when the two have different shapes (as Sunshine scales it). */
export function picture(w: number, h: number, host?: readonly [number, number] | null): Rect {
  if (!host?.[0] || !host[1]) return { x: 0, y: 0, w, h };
  const k = Math.min(w / host[0], h / host[1]);
  const [pw, ph] = [host[0] * k, host[1] * k];
  return { x: (w - pw) / 2, y: (h - ph) / 2, w: pw, h: ph };
}

/**
 * Both screens inside `panel` (melonDS's window without its menu bar, in frame pixels), rounded inwards so no
 * neighbouring pixel shows. `hostPerPx`: host pixels per frame pixel, for integer scaling. Null: nothing to cut.
 */
export function cut(l: DsLayout, panel: Rect, hostPerPx = 1): Record<Screen, Rect> | null {
  if (!canCut(l)) return null;
  const turned = l.rotation % 2 === 1;
  const stacked = l.layout === 0 ? !turned : l.layout === 1;
  const size = (aspect: number) => {
    const long = DS_W * (STRETCH[aspect] ?? panel.w / panel.h / (DS_W / DS_H));
    return turned ? { w: DS_H, h: long } : { w: long, h: DS_H };
  };
  const top = size(l.aspectTop);
  const bottom = size(l.aspectBottom);
  const w = stacked ? Math.max(top.w, bottom.w) : top.w + l.gap + bottom.w;
  const h = stacked ? top.h + l.gap + bottom.h : Math.max(top.h, bottom.h);
  let scale = Math.min(panel.w / w, panel.h / h);
  if (l.integerScaling) scale = Math.floor(scale * hostPerPx + 1e-6) / hostPerPx;
  if (!(scale > 0)) return null;
  const bottomFirst = (l.rotation === 1 || l.rotation === 2) !== l.swap;
  const [cx, cy] = [panel.x + panel.w / 2, panel.y + panel.h / 2];
  const place = (s: { w: number; h: number }, first: boolean): Rect => {
    const x = stacked ? -s.w / 2 : first ? -w / 2 : w / 2 - s.w;
    const y = !stacked ? -s.h / 2 : first ? -h / 2 : h / 2 - s.h;
    const [x0, y0] = [Math.ceil(cx + x * scale - 0.01), Math.ceil(cy + y * scale - 0.01)];
    const [x1, y1] = [Math.floor(cx + (x + s.w) * scale + 0.01), Math.floor(cy + (y + s.h) * scale + 0.01)];
    return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
  };
  return { top: place(top, !bottomFirst), bottom: place(bottom, bottomFirst) };
}

/** Brighter than video black (and its compression noise). */
const DARK = 24;
/**
 * The height of melonDS's menu bar, from one column of RGBA pixels down the picture's right edge: the bar reaches that
 * edge and what is below it there is black. 0 when the column starts black (no bar) or never turns black.
 */
export function menuBar(column: Uint8ClampedArray): number {
  const dark = (y: number) => Math.max(column[y * 4], column[y * 4 + 1], column[y * 4 + 2]) <= DARK;
  const rows = column.length / 4;
  if (dark(1)) return 0;
  for (let y = 2; y + 2 < rows; y++) if (dark(y) && dark(y + 1) && dark(y + 2)) return y;
  return 0;
}

/** Quarter turns clockwise. */
export type Turn = 0 | 1 | 2 | 3;
export const turnMore = (t: Turn) => ((t + 1) % 4) as Turn;

/** A place on a picture shown turned `t` (both 0..1 from its top left) back to the place on the picture itself. */
export function unturn(u: number, v: number, t: Turn): [number, number] {
  return t === 0 ? [u, v] : t === 1 ? [v, 1 - u] : t === 2 ? [1 - u, 1 - v] : [1 - v, u];
}

type Box = { left: number; top: number; width: number; height: number };
/**
 * Where a pointer at `x, y` is on the host's screen. `box` is where `shown` (a part of the `frame`-sized picture) is on
 * the page, turned `t`. Null outside `touch` (the bottom screen), unless `clamp`: a drag that leaves it stays on its edge.
 */
export function toHost(
  [x, y]: readonly [number, number],
  box: Box,
  shown: Rect,
  t: Turn,
  touch: Rect,
  frame: readonly [number, number],
  clamp: boolean,
): Point | null {
  if (!box.width || !box.height) return null;
  const [u, v] = unturn((x - box.left) / box.width, (y - box.top) / box.height, t);
  let [fx, fy] = [shown.x + u * shown.w, shown.y + v * shown.h];
  const inside = fx >= touch.x && fy >= touch.y && fx < touch.x + touch.w && fy < touch.y + touch.h;
  if (!inside && !clamp) return null;
  fx = Math.min(Math.max(fx, touch.x), touch.x + touch.w - 1);
  fy = Math.min(Math.max(fy, touch.y), touch.y + touch.h - 1);
  return { x: Math.round((fx / frame[0]) * ABS_MAX), y: Math.round((fy / frame[1]) * ABS_MAX) };
}

/** What the pop-out remembers in this browser: which screen, how it is turned, and the window's place and inner size. */
export type PopPrefs = { screen: Screen; turn: Turn; width: number; height: number; left?: number; top?: number };
export const POP_KEY = 'brisk.dsPopout';
const POP_DEFAULT: PopPrefs = { screen: 'bottom', turn: 0, width: 640, height: 480 };
const MIN_PX = 120;

export function loadPop(): PopPrefs {
  try {
    const v = JSON.parse(safeGet(() => localStorage, POP_KEY) ?? '{}') as Partial<PopPrefs>;
    const px = (n: unknown, d: number) => (Number.isFinite(n) ? Math.max(MIN_PX, Math.round(n as number)) : d);
    const at = (n: unknown) => (Number.isFinite(n) ? Math.round(n as number) : undefined);
    return {
      screen: v.screen === 'top' ? 'top' : 'bottom',
      turn: [0, 1, 2, 3].includes(v.turn as number) ? (v.turn as Turn) : 0,
      width: px(v.width, POP_DEFAULT.width),
      height: px(v.height, POP_DEFAULT.height),
      left: at(v.left),
      top: at(v.top),
    };
  } catch {
    return { ...POP_DEFAULT };
  }
}
export const savePop = (p: PopPrefs) => safeSet(() => localStorage, POP_KEY, JSON.stringify(p));
