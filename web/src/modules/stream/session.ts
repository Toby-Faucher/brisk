// One stream session: connects the existing video/audio/input pipes (lib/*.ts) to the bridge's
// WebTransport, reconnects silently on a drop, restarts the bridge for a quality change, and
// samples stats for the ghost bar and the stats card. Everything browser-side is injected (Deps).
import { errMsg } from '../../state/errMsg';
import { writable } from 'svelte/store';
import type { StreamInfo, StreamReq } from '../../state/api';
import { MSG_REFRESH_KEY, type FrameHeader, type VideoStats } from '../../lib/video';
import type { AudioHeader } from '../../lib/audio';
import { parseRate, type Rate } from './ghostbar';
import { Replay, type Snapshot } from './replay';
import type { PadInfo } from '../../lib/gamepad';
import { stallLine, stallMessage, Watchdog } from './watchdog';

export type SessionState = 'connecting' | 'live' | 'reconnecting' | 'failed';
/** Waits before each reconnect try after a drop; then 'failed'. */
export const RETRY_MS = [500, 1000, 2000, 4000, 8000];
/** A connection that lived this long earns a fresh set of retries (a flapping one does not). */
const STABLE_MS = 5000;
const SAMPLE_MS = 500;
/** How long the closing connection may take to send its last message. */
const LAST_WORDS_MS = 300;
const POINTS = 60;

export type StatsView = {
  delay: number[]; // ms, estimate: see sample()
  fps: number[];
  bitrate: number[]; // Mbit/s, everything on the connection
  rttMs: number | null;
  width: number;
  height: number;
  codec: string | null;
  hw: string | null;
  /** The automatic bitrate now, or null with a fixed preset. */
  rate: Rate | null;
};

type Transport = {
  ready: Promise<unknown>;
  closed: Promise<unknown>;
  close(): void;
  createUnidirectionalStream?(): Promise<WritableStream<Uint8Array>>;
  getStats?(): Promise<{ bytesReceived?: number; smoothedRtt?: number }>;
};
type Gain = { gain: { value: number }; connect(n: unknown): unknown };
type Ctx = { state: string; resume(): Promise<unknown>; close(): Promise<unknown>; destination?: unknown; createGain?(): Gain };
type Canvas = HTMLCanvasElement;

export interface Deps {
  api: { stream(): Promise<StreamInfo>; startStream(r: StreamReq): Promise<StreamInfo> };
  open(url: string, hash: string): Transport;
  audioContext(): Ctx;
  startVideo(
    t: Transport,
    c: Canvas,
    onDecode?: (au: Uint8Array, h: FrameHeader, at: number) => void,
    /** The first picture of this connection is on the canvas. */
    onFirst?: () => void,
  ): VideoLike;
  startAudio(t: Transport, ctx: Ctx, out?: Gain, onPacket?: (h: AudioHeader) => void): Promise<unknown>;
  /** Opens the microphone and sends it to the host; rejects (after cleaning up) when denied. */
  startMic?(t: Transport): Promise<{ stop(): void }>;
  /** Replay buffer length, read at each connect; 0 or absent = off. */
  replaySeconds?(): number;
  startInput(t: Transport, c: Canvas, onpads: (p: PadInfo[]) => void): Promise<InputLike>;
  /** A fresh canvas per connection, so the old connection's input listeners see a dead element. */
  canvas(): Canvas;
  notify(text: string, error?: boolean): void;
  /**
   * Every stats sample with frames of a session hostd named (`info.started`), for its history.
   * `elapsedS` is hostd's seconds since that session started, as of now (null from an older hostd).
   */
  sample?(started: number, elapsedS: number | null, delayMs: number, fps: number, mbps: number): void;
}

/** The parts of lib/input.ts's Input the session uses. */
type InputLike = { release(): void; key?(code: string, down: boolean, mods?: number): boolean };

/** The parts of lib/video.ts's Video the session uses. */
type VideoLike = { stats: VideoStats; done: Promise<void>; askKey?(): void; restartDecoder?(): void };

type Conn = {
  t: Transport;
  ctx: Ctx;
  gain?: Gain;
  video?: VideoLike;
  heardAt: number | null; // the last sound packet, performance.now()
  input?: InputLike;
  replay?: Replay;
  mic?: { stop(): void };
  ours: boolean;
  liveAt: number;
};

/** hostd's stream, waiting up to 10 s while it is 'starting'; null as soon as `alive()` turns false. */
export async function pollLive(api: Deps['api'], alive: () => boolean): Promise<StreamInfo | null> {
  let info = await api.stream();
  for (let i = 0; alive() && info.state === 'starting' && i < 20; i++) {
    await new Promise((r) => setTimeout(r, 500));
    if (!alive()) return null;
    info = await api.stream();
  }
  return alive() ? info : null;
}

const live = (i: StreamInfo | null): i is StreamInfo & { wt: string; hash: string } => !!i && i.state === 'live' && !!i.wt && !!i.hash;

export class StreamSession {
  readonly state = writable<SessionState>('connecting');
  readonly stats = writable<StatsView>(empty());
  readonly needsSound = writable(false);
  readonly canvasEl = writable<Canvas | null>(null);
  /** The connection there is now has drawn a picture. Until then the canvas is black, live or not. */
  readonly picture = writable(false);
  /** Controllers attached to the live connection (for the ghost bar chip). */
  readonly pads = writable<PadInfo[]>([]);
  /** The mic is sending. Off after every connect, reconnect, quality change and disconnect. */
  readonly micOn = writable(false);
  private micPending = false; // a start is awaiting permission: a second click must not open another mic
  info: StreamInfo | null = null;
  private infoAt = 0; // performance.now() when `info` came from hostd (its elapsedS is as of then)
  private conn: Conn | null = null;
  private closed = false; // after disconnect() nothing connects again (the page is gone)
  private gen = 0; // bumped by every connect/changeQuality/disconnect: stale async work checks it
  private tries = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private volume = 1;
  private watchdog = new Watchdog();

  constructor(private d: Deps) {}

  /** One key (`KeyboardEvent.code`) to the host from the on-screen keys; false when no input stream is open. */
  key(code: string, down: boolean, mods = 0): boolean {
    return this.conn?.input?.key?.(code, down, mods) ?? false;
  }

  /** Connect to a live stream. Resolves once connected or once it gave up. */
  async connect(info: StreamInfo) {
    if (this.closed) return;
    const gen = ++this.gen;
    this.end();
    this.tries = 0;
    this.watchdog.reset();
    this.state.set('connecting');
    if (!live(info)) return this.state.set('failed');
    this.info = info;
    this.infoAt = performance.now();
    if (!(await this.open(info, gen)) && gen === this.gen) await this.retry(gen);
  }

  /** New launch parameters: hostd restarts the bridge (same game, so no game) and we reconnect. */
  async changeQuality(req: StreamReq) {
    const gen = ++this.gen;
    this.end();
    this.state.set('connecting');
    const { game: _, ...rest } = req;
    // A preset change keeps the live codec; only the Advanced panel names one.
    const codec = rest.codec ?? this.info?.codec ?? undefined;
    let info: StreamInfo;
    try {
      info = await this.d.api.startStream(codec ? { ...rest, codec } : rest);
    } catch (e) {
      if (gen === this.gen) {
        this.d.notify(`Could not change quality: ${errMsg(e)}`, true);
        this.state.set('failed');
      }
      return;
    }
    if (gen === this.gen) await this.connect(info);
  }

  /**
   * Another stream on this page. The connection is closed before `start` asks hostd, so hostd replacing the bridge is
   * not a lost connection. The caller connects to the answer; null = the page went another way meanwhile. A failed start throws.
   */
  async switchTo(start: () => Promise<StreamInfo>): Promise<StreamInfo | null> {
    if (this.closed) return null;
    const gen = ++this.gen;
    this.end();
    this.state.set('connecting');
    const info = await start();
    return gen === this.gen ? info : null;
  }

  /** User disconnect or leaving the page: release keys, close everything, no retry, no later connect. */
  disconnect() {
    this.closed = true;
    this.gen++;
    this.end();
  }

  /** 0..1, kept across reconnects; 0 = muted. */
  setVolume(v: number) {
    this.volume = v;
    if (this.conn?.gain) this.conn.gain.gain.value = v;
  }

  /** Mic on or off for the live connection. A denied or failed mic toasts and stays off. */
  async toggleMic() {
    const conn = this.conn;
    if (conn?.mic) {
      conn.mic.stop();
      conn.mic = undefined;
      this.micOn.set(false);
      return;
    }
    if (!conn || !this.d.startMic || this.micPending) return;
    this.micPending = true;
    try {
      const mic = await this.d.startMic(conn.t);
      if (conn !== this.conn) return mic.stop(); // the connection ended while the prompt was open
      conn.mic = mic;
      this.micOn.set(true);
    } catch (e) {
      this.d.notify(`Could not use the mic: ${errMsg(e)}`, true);
    } finally {
      this.micPending = false;
    }
  }

  /** This connection's replay ring (references) for the clip worker, or null: off, or no key frame yet. */
  replay(): Snapshot | null {
    return this.conn?.replay?.snapshot() ?? null;
  }

  async resumeSound() {
    await this.conn?.ctx.resume();
    this.needsSound.set(this.conn?.ctx.state === 'suspended');
  }

  /** `back`: what to say once there is a picture again. */
  private async open(info: StreamInfo & { wt: string; hash: string }, gen: number, back?: string): Promise<boolean> {
    // The AudioContext first, synchronously: inside a click it gets that click's activation.
    const ctx = this.d.audioContext();
    let t: Transport;
    try {
      t = this.d.open(info.wt, info.hash);
      await t.ready;
    } catch {
      void ctx.close().catch(() => {});
      return false;
    }
    if (gen !== this.gen) {
      t.close();
      void ctx.close().catch(() => {});
      return true;
    }
    const conn: Conn = { t, ctx, ours: false, liveAt: Date.now(), heardAt: null };
    this.conn = conn;
    const canvas = this.d.canvas();
    this.canvasEl.set(canvas);
    // One ring per connection: a reconnect, quality change or disconnect drops it (end()).
    const replay = (conn.replay = new Replay(this.d.replaySeconds?.() ?? 0));
    const on = replay.seconds > 0;
    // conn === this.conn: a late frame of a replaced connection is not kept (clear() also kills the ring).
    const live = () => conn === this.conn;
    conn.video = this.d.startVideo(
      t,
      canvas,
      on ? (au, h, at) => live() && replay.video(au, h.idr, h.captureNs || h.bridgeNs, at) : undefined,
      () => {
        if (!live()) return;
        this.picture.set(true);
        if (back) this.d.notify(back);
      },
    );
    const onpads = (p: PadInfo[]) => conn === this.conn && this.pads.set(p);
    this.d.startInput(t, canvas, onpads).then(
      (i) => (conn.input = i),
      () => {},
    );
    conn.gain = ctx.createGain?.();
    if (conn.gain) {
      conn.gain.gain.value = this.volume;
      conn.gain.connect(ctx.destination);
    }
    const heard = (h: AudioHeader) => {
      conn.heardAt = performance.now();
      if (on && live()) replay.audio(h);
    };
    this.d.startAudio(t, ctx, conn.gain, heard).catch(() => {});
    this.needsSound.set(ctx.state === 'suspended');
    this.stats.set(empty());
    this.startSampling(conn);
    this.state.set('live');
    t.closed.then(
      () => this.dropped(conn),
      () => this.dropped(conn),
    );
    return true;
  }

  private dropped(conn: Conn) {
    if (conn.ours || conn !== this.conn) return;
    const hadMic = !!conn.mic;
    this.end();
    if (Date.now() - conn.liveAt >= STABLE_MS) this.tries = 0;
    this.state.set('reconnecting');
    void this.retry(this.gen, hadMic);
  }

  private async retry(gen: number, hadMic = false) {
    while (this.tries < RETRY_MS.length) {
      const i = this.tries++;
      this.state.set('reconnecting');
      await new Promise((r) => setTimeout(r, RETRY_MS[i]));
      if (gen !== this.gen) return;
      let info: StreamInfo | null = this.info;
      if (i > 0) {
        info = await this.d.api.stream().catch(() => null);
        if (gen !== this.gen) return;
      }
      if (!live(info)) continue;
      this.info = info;
      if (i > 0) this.infoAt = performance.now();
      if (await this.open(info, gen, hadMic ? 'Reconnected. Your mic is off now' : 'Reconnected')) return;
      if (gen !== this.gen) return;
    }
    this.state.set('failed');
  }

  /** Tears down the current connection, ours: release keys while the stream is still open. */
  private end() {
    const c = this.conn;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    if (!c) return;
    this.conn = null;
    this.picture.set(false);
    c.ours = true;
    c.input?.release();
    c.mic?.stop();
    c.mic = undefined;
    this.micOn.set(false);
    c.replay?.clear();
    c.replay = undefined;
    this.pads.set([]);
    try {
      c.t.close();
    } catch {}
    void c.ctx.close().catch(() => {});
    this.needsSound.set(false);
  }

  /** Brings a stopped picture back: see watchdog.ts. Sound, keys and pads go on until it connects again. */
  private watch(conn: Conn, now: number) {
    const v = conn.video!;
    const { lastDrawnAt: drawnAt = null, lastFrameAt: frameAt = null } = v.stats;
    const step = this.watchdog.tick(now, { drawnAt, frameAt, heardAt: conn.heardAt });
    if (!step) return;
    console.warn(`brisk: the picture stopped: ${stallLine(step, v.stats, conn.heardAt, now)}`);
    const told = tell(conn.t, stallMessage(step, v.stats, now));
    if (step === 'key') v.askKey?.();
    if (step === 'decoder') v.restartDecoder?.();
    if (step === 'stop') this.d.notify('The picture stopped and connecting again did not help. Try reloading the page', true);
    if (step === 'connect') {
      this.d.notify('The picture stopped. Connecting again');
      void Promise.race([told, new Promise((r) => setTimeout(r, LAST_WORDS_MS))]).then(() => {
        if (conn === this.conn) this.tries = 0; // the watchdog has its own limit
        this.dropped(conn);
      });
    }
  }

  private startSampling(conn: Conn) {
    let prev = { at: performance.now(), frames: 0, bytes: null as number | null };
    this.watchdog.start(prev.at);
    this.timer = setInterval(async () => {
      const s = conn.video!.stats;
      const at = performance.now();
      // Sunshine sends no periodic IDR; a clip has to start at one. Only while replay is on.
      if (conn.replay?.refreshDue(at)) void tell(conn.t, Uint8Array.of(MSG_REFRESH_KEY));
      this.watch(conn, at);
      const ts = await conn.t.getStats?.().catch(() => undefined);
      if (conn !== this.conn) return;
      const dt = (at - prev.at) / 1000;
      const rtt = ts?.smoothedRtt ?? null;
      const bytes = s.bytesReceived ?? null; // Chrome's getStats().bytesReceived is 0
      const fps = dt > 0 ? (s.framesPresented - prev.frames) / dt : 0;
      const mbps = bytes !== null && prev.bytes !== null && dt > 0 ? ((bytes - prev.bytes) * 8) / dt / 1e6 : 0;
      prev = { at, frames: s.framesPresented, bytes };
      // Delay estimate: capture->bridge write (bawn clock) + half the RTT + queueing above the
      // best frame + decode + draw. Software timestamps only (docs/m0-baseline.md).
      const p = (w: { pct(n: number): number | null } | undefined) => w?.pct(50) ?? 0;
      const over = (s.queueMs?.pct(50) ?? 0) - (s.queueMs?.min() ?? 0);
      const delay = p(s.bridgeCaptureMs) + (rtt ?? 0) / 2 + over + p(s.decodeMs) + p(s.presentMs);
      const { started, elapsedS } = this.info ?? {};
      // No frames (connecting, a stall before the first key frame): not a reading of the stream.
      if (started != null && fps > 0)
        this.d.sample?.(started, elapsedS == null ? null : elapsedS + (at - this.infoAt) / 1000, delay, fps, mbps);
      this.stats.update((v) => ({
        delay: push(v.delay, delay),
        fps: push(v.fps, fps),
        bitrate: push(v.bitrate, mbps),
        rttMs: rtt,
        width: s.width,
        height: s.height,
        codec: s.codec,
        hw: s.hardwareAcceleration,
        rate: parseRate(s.rate ?? 0, this.info?.bitrateKbps),
      }));
    }, SAMPLE_MS);
  }
}

/** One message to the bridge, on its own stream. A failure is dropped: it only happens on a closing connection. */
async function tell(t: Transport, m: Uint8Array): Promise<void> {
  try {
    const w = (await t.createUnidirectionalStream?.())?.getWriter();
    await w?.write(m);
    await w?.close();
  } catch {}
}

function empty(): StatsView {
  return { delay: [], fps: [], bitrate: [], rttMs: null, width: 0, height: 0, codec: null, hw: null, rate: null };
}

const push = (a: number[], x: number) => (a.length >= POINTS ? [...a.slice(1), x] : [...a, x]);
