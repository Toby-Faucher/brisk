// Notices that the picture stopped and says what to do about it, one step at a time. It only
// decides: session.ts feeds it what the page sees twice a second and does what it answers.
//
// A still picture does not set it off. Sunshine encodes at least half the stream's frame rate when
// nothing on the screen changes, and those small frames arrive and are drawn like any other.
import type { VideoStats } from '../../lib/video';

/** Times are `performance.now()`, null = never on this connection. */
export type Seen = {
  drawnAt: number | null;
  frameAt: number | null;
  /** The last sound packet. */
  heardAt: number | null;
};
/** Ask for a key frame, restart the decoder, connect again, or stop trying. */
export type Step = 'key' | 'decoder' | 'connect' | 'stop';

/** No new picture for this long: ask for a key frame. */
export const KEY_MS = 1500;
/** Still none, and frames do arrive: the decoder is stuck. */
export const DECODER_MS = 2500;
/** Still none, and sound or frames keep flowing: only a new connection is left to try. */
export const CONNECT_MS = 4000;
/** Next to nothing arrives. A dead link closes the connection by itself after some 10 s, and a short outage passes. */
export const SILENT_MS = 12_000;
/** A new connection gets this much more for its first picture. */
export const START_MS = 3000;
/** This many new connections in LIMIT_MS, then it stops. */
export const LIMIT = 3;
export const LIMIT_MS = 5 * 60_000;
/** A tick this late means the page itself stood still (sleep, a hidden tab): what was seen before says nothing. */
const GAP_MS = 2000;
/** Flowing: something arrived this shortly before each of the last FLOW_TICKS ticks. One stray packet is not a working link. */
const RECENT_MS = 200;
const FLOW_TICKS = 4;

export class Watchdog {
  private seen = false; // there was a picture since reset(): before that the page's own waiting card is in charge
  private drawn: number | null = null;
  private since = 0; // no new picture since then
  private at = 0; // the last tick
  private did = 0; // steps taken since then
  private flow = 0; // ticks in a row with something arriving
  private connects: number[] = [];

  /** Another stream: its first picture may take as long as the game needs. */
  reset() {
    this.seen = false;
  }

  /** A new connection of the same stream. */
  start(now: number) {
    this.drawn = null;
    this.did = this.flow = 0;
    this.at = now;
    this.since = now + START_MS;
  }

  tick(now: number, s: Seen): Step | null {
    if (s.drawnAt !== null && s.drawnAt !== this.drawn) {
      this.drawn = this.since = s.drawnAt;
      this.did = 0;
      this.seen = true;
    }
    if (now - this.at > GAP_MS) {
      this.since = Math.max(this.since, now);
      this.did = this.flow = 0;
    }
    this.at = now;
    const recent = (t: number | null) => t !== null && now - t < RECENT_MS;
    this.flow = recent(s.heardAt) || recent(s.frameAt) ? this.flow + 1 : 0;
    if (!this.seen) return null;
    const still = now - this.since;
    if (this.did < 1 && still >= KEY_MS) {
      this.did = 1;
      return 'key';
    }
    if (this.did < 2 && still >= DECODER_MS && s.frameAt !== null && s.frameAt > this.since) {
      this.did = 2;
      return 'decoder';
    }
    if (this.did < 3 && still >= (this.flow >= FLOW_TICKS ? CONNECT_MS : SILENT_MS)) {
      this.did = 3;
      this.connects = this.connects.filter((t) => now - t < LIMIT_MS);
      if (this.connects.length >= LIMIT) return 'stop';
      this.connects.push(now);
      return 'connect';
    }
    return null;
  }
}

/** Message to the bridge, which logs it: `Stall` in crates/brisk-bridge/src/session.rs. */
export const MSG_STALL = 3;
const STEPS: Step[] = ['key', 'decoder', 'connect', 'stop'];
const DECODER = ['unconfigured', 'configured', 'closed'];
const NEVER = 0xffffffff;

/** What the page saw, for the bridge's log: the console is gone with the tab. */
export function stallMessage(step: Step, s: VideoStats, now: number): Uint8Array<ArrayBuffer> {
  const m = new DataView(new ArrayBuffer(28));
  m.setUint8(0, MSG_STALL);
  m.setUint8(1, STEPS.indexOf(step) + 1);
  m.setUint8(2, DECODER.indexOf(s.decoderState ?? '') + 1);
  m.setUint8(3, Math.min(s.decodeQueueSize, 255));
  const ago = (t: number | null) => (t === null ? NEVER : Math.min(Math.max(0, Math.round(now - t)), NEVER - 1));
  const words = [ago(s.lastFrameAt), ago(s.lastKeyAt), ago(s.lastDrawnAt), s.undrawnFrames, s.undrawnBytes, s.decodeErrors];
  for (const [i, w] of words.entries()) m.setUint32(4 + 4 * i, Math.min(w, NEVER), true);
  return new Uint8Array(m.buffer);
}

/** The same for the console, with what does not fit in the message. */
export function stallLine(step: Step, s: VideoStats, heardAt: number | null, now: number): string {
  const ago = (t: number | null) => (t === null ? 'never' : `${Math.round(now - t)} ms ago`);
  return [
    `step ${step}`,
    `drawn ${ago(s.lastDrawnAt)}`,
    `last frame ${ago(s.lastFrameAt)}`,
    `last key frame ${ago(s.lastKeyAt)}`,
    `last sound ${ago(heardAt)}`,
    `${s.undrawnFrames} frames (${s.undrawnBytes} bytes) not drawn`,
    `decoder ${s.decoderState ?? 'none'} with ${s.decodeQueueSize} waiting`,
    `${s.decodeErrors} decoder errors`,
    `${s.keyRequests} key frames asked for`,
    `${s.streamsReset} frames given up by the bridge`,
    `last error ${s.lastError ?? 'none'}`,
    `page ${typeof document === 'undefined' ? '?' : document.visibilityState}`,
  ].join(', ');
}
