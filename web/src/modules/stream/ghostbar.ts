// Pure logic of the Stream page's ghost bar: when the pill shows, the hold-Esc release, and the
// Advanced quality request.
import { PRESET_NAME, type Codec, type Preset, type StreamInfo, type StreamReq } from '../../state/api';
export const EDGE_PX = 4;
export const HIDE_MS = 600;
/** A touch this close to the top shows the bar. */
export const TOUCH_EDGE_PX = 32;
const HOLD_MS = 800;

/** Is the bar visible? `sinceLeaveMs`: time since the pointer left the bar (caller's clock). */
export function edgeReveal(y: number, prevVisible: boolean, hovering: boolean, menuOpen = false, sinceLeaveMs = 0): boolean {
  if (y <= EDGE_PX || menuOpen) return true;
  return prevVisible && (hovering || sinceLeaveMs < HIDE_MS);
}

export type Hold = { progress: number; fired: boolean };

/** Esc held for HOLD_MS fires once; a tap does nothing and keydown auto-repeat never restarts it. */
export function holdEsc() {
  let start: number | null = null;
  const at = (t: number): Hold => {
    if (start === null) return { progress: 0, fired: false };
    const progress = Math.min(1, (t - start) / HOLD_MS);
    return { progress, fired: progress >= 1 };
  };
  return {
    press: (t: number) => ((start ??= t), at(t)),
    release: (_t: number) => ((start = null), at(0)),
    tick: at,
  };
}

export type Advanced = { res: string; fps: number; bitrateKbps: number; codec: Codec };

/** The Advanced panel's custom-quality request (`res` is `WxH`). */
export function advancedReq(a: Advanced): StreamReq {
  const [width, height] = a.res.split('x').map(Number);
  return { preset: 'custom', width, height, fps: a.fps, bitrateKbps: a.bitrateKbps, codec: a.codec };
}

/** What the bridge really runs at, from hostd's StreamInfo (an old hostd sends none of it). */
export type Live = Pick<StreamInfo, 'width' | 'height' | 'fps' | 'bitrateKbps' | 'hostSize'>;
const MBPS: Record<Preset, number | null> = { auto: 20, fast: 10, balanced: 20, crisp: 40, custom: null };
const size = (l: Live | null | undefined) => (l?.width && l?.height ? `${l.width}×${l.height}` : null);

/** ' · scaled from 1920×1080' when the host's output could not take the stream's size. */
function scaled(l: Live): string {
  const h = l.hostSize;
  if (!h || (h[0] === l.width && h[1] === l.height)) return '';
  return ` · scaled from ${h[0]}×${h[1]}`;
}

/** The quality button's tip text: 'Balanced · 2560×1440', or just the name when hostd did not say the size. */
export function qualityName(preset: Preset | null, live: Live | null | undefined): string {
  const name = PRESET_NAME[preset ?? 'custom'];
  const s = size(live);
  return s ? `${name} · ${s}` : name;
}

/** The menu's summary line: '2560×1440 · 60 fps · H.264 · 36 Mbps'. Without numbers from hostd, a named preset is 1080p. */
export function qualityLine(preset: Preset | null, codec: Codec | null, live: Live | null | undefined): string {
  const c = codec === 'hevc' ? 'HEVC' : 'H.264';
  const s = size(live);
  if (s && live?.fps && live.bitrateKbps)
    return `${s} · ${live.fps} fps · ${c} · ${Math.round(live.bitrateKbps / 1000)} Mbps${scaled(live)}`;
  const mbps = MBPS[preset ?? 'custom'];
  return mbps ? `1080p · 60 fps · ${c} · ${mbps} Mbps` : `custom · ${c}`;
}

/** What the bridge says about the automatic bitrate, from the frame headers (crates/brisk-bridge/src/rate.rs). */
export type Rate = { mbps: number; full: number; why: 'full' | 'slow' | 'dropped' | 'fixed' };
const WHY = ['full', 'slow', 'dropped', 'fixed'] as const;

/** `bits`: the header's flags above the key frame bit (0: not automatic). Each step is 3/4 of the one above. */
export function parseRate(bits: number, fullKbps: number | null | undefined): Rate | null {
  const step = (bits & 15) - 1;
  if (step < 0 || !fullKbps) return null;
  const full = fullKbps / 1000;
  return { mbps: full * 0.75 ** step, full, why: WHY[(bits >> 4) & 3] };
}

/** The stats card's line: 'Automatic · 8.4 of 20 Mbps, slow connection'. */
export function rateLine(r: Rate): string {
  const n = (x: number) => String(+x.toFixed(1));
  if (r.why === 'fixed') return `Automatic · fixed at ${n(r.full)} Mbps, Sunshine needs an update`;
  if (r.why === 'full') return `Automatic · full ${n(r.full)} Mbps`;
  return `Automatic · ${n(r.mbps)} of ${n(r.full)} Mbps, ${r.why === 'slow' ? 'slow connection' : 'frames were dropped'}`;
}
