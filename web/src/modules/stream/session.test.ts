import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { StreamInfo } from '../../state/api';
import { RETRY_MS, StreamSession, pollLive, type Deps } from './session';

const LIVE: StreamInfo = { state: 'live', preset: 'balanced', codec: 'h264', appid: 42, wt: 'https://h:4433/a', hash: 'aa' };

function fakeTransport(ok = true) {
  let close!: () => void;
  const closed = new Promise<void>((r) => (close = r));
  return {
    ready: ok ? Promise.resolve() : Promise.reject(new Error('refused')),
    closed,
    close: vi.fn(() => close()),
    drop: () => close(), // the far end went away
  };
}

function fakeDeps(over: Partial<Deps> = {}) {
  const transports: ReturnType<typeof fakeTransport>[] = [];
  const release = vi.fn();
  const firsts: (() => void)[] = []; // per connection: its first picture
  const ctxs: { state: string; resume: any; close: any }[] = [];
  const deps: Deps = {
    api: {
      stream: vi.fn(async () => ({ ...LIVE, wt: 'https://h:4433/b' })),
      startStream: vi.fn(async () => ({ ...LIVE, wt: 'https://h:4433/new' })),
    },
    open: vi.fn(() => {
      const t = fakeTransport(transports.length === 0 || !failAfterFirst.on);
      transports.push(t);
      return t;
    }),
    audioContext: () => {
      const c = { state: 'running', resume: vi.fn(async () => void (c.state = 'running')), close: vi.fn(async () => {}) };
      ctxs.push(c);
      return c;
    },
    startVideo: (_t, _c, _d, onFirst) => (
      firsts.push(() => onFirst?.()), { stats: { framesPresented: 0 } as any, done: new Promise(() => {}) }
    ),
    startAudio: async () => ({ stats: {} as any, done: new Promise(() => {}) }),
    startInput: async () => ({ stats: {} as any, release }),
    canvas: () => ({}) as HTMLCanvasElement,
    notify: vi.fn(),
    ...over,
  };
  const failAfterFirst = { on: true };
  return { deps, transports, release, ctxs, failAfterFirst, firsts };
}

const flush = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

describe('StreamSession', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('retries_with_backoff_then_fails_after_5', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    expect(get(s.state)).toBe('live');
    f.transports[0].drop();
    await flush();
    expect(get(s.state)).toBe('reconnecting');
    for (const [i, ms] of RETRY_MS.entries()) {
      await vi.advanceTimersByTimeAsync(ms - 1);
      expect(f.deps.open).toHaveBeenCalledTimes(1 + i);
      await vi.advanceTimersByTimeAsync(1);
      await flush();
      expect(f.deps.open).toHaveBeenCalledTimes(2 + i);
    }
    // First retry reuses the same URL; later ones ask hostd for the current one.
    expect((f.deps.open as any).mock.calls[1][0]).toBe(LIVE.wt);
    expect((f.deps.open as any).mock.calls[2][0]).toBe('https://h:4433/b');
    expect(f.deps.api.stream).toHaveBeenCalledTimes(4);
    expect(get(s.state)).toBe('failed');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(f.deps.open).toHaveBeenCalledTimes(6);
  });

  it('reconnects_and_goes_live_again', async () => {
    const f = fakeDeps();
    f.failAfterFirst.on = false;
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    f.transports[0].drop();
    await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
    await flush();
    expect(get(s.state)).toBe('live');
    f.firsts[1]();
    expect(f.deps.notify).toHaveBeenLastCalledWith('Reconnected');
  });

  it('every_sample_goes_to_the_history_hook_with_the_session_id', async () => {
    const sample = vi.fn();
    const video = { framesPresented: 0 };
    const f = fakeDeps({ sample, startVideo: () => ({ stats: video as any, done: new Promise(() => {}) }) });
    const s = new StreamSession(f.deps);
    await s.connect({ ...LIVE, started: 1234, elapsedS: 12 });
    await vi.advanceTimersByTimeAsync(500);
    expect(sample, 'no frames yet: not recorded').not.toHaveBeenCalled();
    video.framesPresented = 30;
    await vi.advanceTimersByTimeAsync(500);
    expect(sample).toHaveBeenCalledTimes(1);
    const [id, elapsed, , fps] = sample.mock.calls[0];
    expect(id).toBe(1234);
    expect(elapsed).toBeGreaterThanOrEqual(12); // hostd's elapsed plus the time since that answer
    expect(elapsed).toBeLessThan(14);
    expect(fps).toBeGreaterThan(0);
    s.disconnect();
    // an older hostd without `started`: nothing to record
    let n = 0;
    const moving = {
      get framesPresented() {
        return (n += 30);
      },
    };
    const g = fakeDeps({ sample, startVideo: () => ({ stats: moving as any, done: new Promise(() => {}) }) });
    const t = new StreamSession(g.deps);
    await t.connect(LIVE);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sample).toHaveBeenCalledTimes(1);
    t.disconnect();
  });

  it('user_disconnect_does_not_retry', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    s.disconnect();
    await flush();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(f.deps.open).toHaveBeenCalledTimes(1);
    expect(f.transports[0].close).toHaveBeenCalledTimes(1);
  });

  it('change_quality_keeps_the_live_codec_unless_asked', async () => {
    const f = fakeDeps();
    f.failAfterFirst.on = false;
    const s = new StreamSession(f.deps);
    await s.connect({ ...LIVE, codec: 'hevc' });
    await s.changeQuality({ preset: 'fast' });
    expect(f.deps.api.startStream).toHaveBeenLastCalledWith({ preset: 'fast', codec: 'hevc' });
    await s.changeQuality({ preset: 'custom', width: 1280, height: 720, codec: 'h264' });
    expect(f.deps.api.startStream).toHaveBeenLastCalledWith({ preset: 'custom', width: 1280, height: 720, codec: 'h264' });
  });

  it('change_quality_without_a_live_session_sends_no_codec', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    await s.changeQuality({ preset: 'fast' });
    expect(f.deps.api.startStream).toHaveBeenCalledWith({ preset: 'fast' });
  });

  it('change_quality_restarts_with_no_game', async () => {
    const f = fakeDeps();
    f.failAfterFirst.on = false;
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    await s.changeQuality({ preset: 'crisp', game: '42' });
    expect(f.deps.api.startStream).toHaveBeenCalledWith({ preset: 'crisp', codec: 'h264' });
    expect(f.transports[0].close).toHaveBeenCalledTimes(1);
    expect((f.deps.open as any).mock.calls[1][0]).toBe('https://h:4433/new');
    expect(get(s.state)).toBe('live');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(f.deps.open).toHaveBeenCalledTimes(2); // the old transport closing is ours: no retry
  });

  it('another_game_closes_the_old_connection_before_hostd_is_asked', async () => {
    const f = fakeDeps();
    f.failAfterFirst.on = false;
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    await flush();
    const start = vi.fn(async () => {
      expect(f.transports[0].close).toHaveBeenCalledTimes(1);
      expect(f.release).toHaveBeenCalledTimes(1); // no key stays down in the old game
      return { ...LIVE, appid: 7, wt: 'https://h:4433/seven' };
    });
    const info = await s.switchTo(start);
    expect(info?.appid).toBe(7);
    expect(get(s.state)).toBe('connecting');
    await s.connect(info!);
    expect(get(s.state)).toBe('live');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(f.deps.notify).not.toHaveBeenCalled(); // no "Reconnecting…"
    expect(f.deps.open).toHaveBeenCalledTimes(2);
  });

  it('a_page_left_while_another_game_starts_gets_nothing', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    const p = s.switchTo(async () => (s.disconnect(), LIVE));
    expect(await p).toBeNull();
    const start = vi.fn();
    expect(await s.switchTo(start)).toBeNull();
    expect(start).not.toHaveBeenCalled();
  });

  it('a_failed_start_of_another_game_reaches_the_caller', async () => {
    const s = new StreamSession(fakeDeps().deps);
    await s.connect(LIVE);
    await expect(s.switchTo(() => Promise.reject(new Error('Sunshine is down')))).rejects.toThrow('Sunshine is down');
  });

  it('on_screen_keys_go_to_the_live_input_only', async () => {
    const key = vi.fn(() => true);
    const f = fakeDeps({ startInput: async () => ({ release: vi.fn(), key }) });
    const s = new StreamSession(f.deps);
    expect(s.key('Escape', true), 'nothing connected').toBe(false);
    await s.connect(LIVE);
    await flush();
    expect(s.key('Escape', true)).toBe(true);
    expect(s.key('Escape', false, 2)).toBe(true);
    expect(key.mock.calls).toEqual([
      ['Escape', true, 0],
      ['Escape', false, 2],
    ]);
    s.disconnect();
    expect(s.key('Escape', true)).toBe(false);
  });

  it('leaving_page_disconnects_and_releases_keys', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    await flush();
    s.disconnect();
    s.disconnect(); // a second teardown (destroy after the Disconnect button) is a no-op
    expect(f.release).toHaveBeenCalledTimes(1);
    expect(f.transports[0].close).toHaveBeenCalledTimes(1);
    expect(f.ctxs[0].close).toHaveBeenCalledTimes(1);
  });

  describe('mic', () => {
    const mk = (startMic: Deps['startMic']) => fakeDeps({ startMic });
    it('toggleMic starts and stops', async () => {
      const stop = vi.fn();
      const startMic = vi.fn(async () => ({ stop }));
      const f = mk(startMic);
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      await s.toggleMic();
      expect(get(s.micOn)).toBe(true);
      expect(startMic).toHaveBeenCalledWith(f.transports[0]);
      await s.toggleMic();
      expect(stop).toHaveBeenCalledTimes(1);
      expect(get(s.micOn)).toBe(false);
    });
    it('reconnect turns the mic off', async () => {
      const stop = vi.fn();
      const f = mk(async () => ({ stop }));
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      await s.toggleMic();
      f.transports[0].drop();
      await flush();
      expect(stop).toHaveBeenCalledTimes(1);
      expect(get(s.micOn)).toBe(false);
      f.failAfterFirst.on = false;
      await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
      expect(f.deps.notify).not.toHaveBeenCalled(); // connected, no picture yet
      f.firsts[1]();
      expect(f.deps.notify).toHaveBeenCalledWith('Reconnected. Your mic is off now');
    });
    it('picture is true from the first picture of a connection to its end', async () => {
      const f = mk(async () => ({ stop: vi.fn() }));
      f.failAfterFirst.on = false;
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      expect([get(s.state), get(s.picture)]).toEqual(['live', false]);
      f.firsts[0]();
      expect(get(s.picture)).toBe(true);
      expect(f.deps.notify).not.toHaveBeenCalled();
      f.transports[0].drop();
      await flush();
      expect(get(s.picture)).toBe(false);
      await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
      f.firsts[0](); // a late one of the old connection
      expect([get(s.state), get(s.picture)]).toEqual(['live', false]);
      f.firsts[1]();
      expect(get(s.picture)).toBe(true);
      expect(f.deps.notify).toHaveBeenLastCalledWith('Reconnected');
    });
    it('late_mic_after_reconnect_is_stopped', async () => {
      const stop = vi.fn();
      let done!: (m: { stop(): void }) => void;
      const f = mk(() => new Promise((r) => (done = r)));
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      const p = s.toggleMic();
      f.failAfterFirst.on = false;
      await s.changeQuality({ preset: 'balanced' } as any);
      done({ stop });
      await p;
      expect(stop).toHaveBeenCalledTimes(1);
      expect(get(s.micOn)).toBe(false);
    });
    it('a second click while the first start is pending opens one mic', async () => {
      let done!: (m: { stop(): void }) => void;
      const startMic = vi.fn(() => new Promise<{ stop(): void }>((r) => (done = r)));
      const f = mk(startMic);
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      const p = s.toggleMic();
      await s.toggleMic();
      done({ stop: vi.fn() });
      await p;
      expect(startMic).toHaveBeenCalledTimes(1);
    });
    it('denied_mic_notifies_and_stays_off', async () => {
      const f = mk(async () => Promise.reject(new Error('Permission denied')));
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      await s.toggleMic();
      expect(f.deps.notify).toHaveBeenCalledWith('Could not use the mic: Permission denied', true);
      expect(get(s.micOn)).toBe(false);
    });
  });

  it('pads_show_for_the_live_connection_only', async () => {
    let onpads!: (p: { slot: number; name: string }[]) => void;
    const f = fakeDeps({ startInput: async (_t, _c, cb) => ((onpads = cb), { release: vi.fn() }) });
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    await flush();
    onpads([{ slot: 0, name: '8BitDo' }]);
    expect(get(s.pads)).toEqual([{ slot: 0, name: '8BitDo' }]);
    const old = onpads;
    f.transports[0].drop();
    await flush();
    expect(get(s.pads)).toEqual([]);
    old([{ slot: 1, name: 'late' }]); // the dead connection's sender: ignored
    expect(get(s.pads)).toEqual([]);
    s.disconnect();
  });

  it('suspended_audiocontext_sets_needs_sound_prompt', async () => {
    const f = fakeDeps();
    const base = f.deps.audioContext;
    f.deps.audioContext = () => Object.assign(base(), { state: 'suspended' });
    const s = new StreamSession(f.deps);
    await s.connect(LIVE);
    expect(get(s.needsSound)).toBe(true);
    await s.resumeSound();
    expect(f.ctxs[0].resume).toHaveBeenCalled();
    expect(get(s.needsSound)).toBe(false);
  });

  it('disconnect_before_late_connect_creates_nothing', async () => {
    const f = fakeDeps();
    const s = new StreamSession(f.deps);
    s.disconnect(); // the page unmounted while boot()/start() was still awaiting hostd
    await s.connect(LIVE);
    await s.changeQuality({ preset: 'crisp' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(f.deps.open).not.toHaveBeenCalled();
    expect(f.ctxs).toHaveLength(0);
  });

  it('disconnect_while_opening_closes_the_new_transport_and_audio', async () => {
    let ready!: () => void;
    const t = { ready: new Promise<void>((r) => (ready = r)), closed: new Promise(() => {}), close: vi.fn() };
    const startVideo = vi.fn();
    const f = fakeDeps({ open: vi.fn(() => t), startVideo });
    const s = new StreamSession(f.deps);
    const p = s.connect(LIVE);
    s.disconnect();
    ready();
    await p;
    expect(t.close).toHaveBeenCalledTimes(1);
    expect(f.ctxs[0].close).toHaveBeenCalledTimes(1);
    expect(startVideo).not.toHaveBeenCalled();
  });

  it('unmount_during_starting_poll_never_connects', async () => {
    let alive = true;
    const api = { stream: vi.fn(async () => ({ ...LIVE, state: 'starting' as const })), startStream: vi.fn() };
    const p = pollLive(api, () => alive);
    await vi.advanceTimersByTimeAsync(1200);
    alive = false;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(await p).toBeNull();
    expect(api.stream.mock.calls.length).toBeLessThanOrEqual(4);
  });

  it('poll_returns_live_once_started', async () => {
    let n = 0;
    const api = {
      stream: vi.fn(async () => ({ ...LIVE, state: n++ < 2 ? ('starting' as const) : ('live' as const) })),
      startStream: vi.fn(),
    };
    const p = pollLive(api, () => true);
    await vi.advanceTimersByTimeAsync(2000);
    expect((await p)?.state).toBe('live');
  });

  describe('replay buffer', () => {
    const KEY = Uint8Array.of(0, 0, 0, 1, 0x67, 0x64, 0, 0x28, 0, 0, 0, 1, 0x68, 0xee, 0, 0, 0, 1, 0x65, 0x88);
    function replayDeps(seconds: number) {
      const taps: ((au: Uint8Array, h: any, at: number) => void)[] = [];
      const audioTaps: unknown[] = [];
      const unis: number[][] = [];
      const f = fakeDeps({
        replaySeconds: () => seconds,
        startVideo: (_t, _c, onDecode) => (
          onDecode && taps.push(onDecode), { stats: { framesPresented: 0 } as any, done: new Promise(() => {}) }
        ),
        startAudio: async (_t, _c, _o, onPacket) => (audioTaps.push(onPacket), {}),
      });
      const open = f.deps.open;
      f.deps.open = (u, h) => {
        const t = open(u, h) as any;
        t.createUnidirectionalStream = async () => {
          const got: number[] = [];
          unis.push(got);
          return { getWriter: () => ({ write: async (b: Uint8Array) => void got.push(...b), close: async () => {} }) };
        };
        return t;
      };
      return { f, taps, audioTaps, unis };
    }

    it('off_keeps_nothing_has_no_clip_and_never_sends_refresh', async () => {
      const { f, taps, audioTaps, unis } = replayDeps(0);
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(taps).toHaveLength(0);
      expect(() => (audioTaps[0] as (h: unknown) => void)({}), 'sound is noticed, not kept').not.toThrow();
      expect(s.replay()).toBeNull();
      expect(unis).toEqual([]);
    });

    it('on_sends_refresh_key_every_10_s_never_want_key', async () => {
      const { f, unis } = replayDeps(30);
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(25_000);
      expect(unis).toEqual([[2], [2], [2]]); // at ~0.5 s, 10.5 s, 20.5 s: MSG_REFRESH_KEY, not 1 (MSG_WANT_KEY)
    });

    it('records_while_live_and_drops_on_quality_change_and_disconnect', async () => {
      const { f, taps } = replayDeps(30);
      f.failAfterFirst.on = false;
      const s = new StreamSession(f.deps);
      await s.connect(LIVE);
      const now = performance.now();
      taps[0](KEY, { idr: true, captureNs: 0n, bridgeNs: 1n }, now);
      expect(s.replay()?.v).toHaveLength(1);
      expect(s.replay()?.v[0].ns).toBe(1); // capture_ns 0: the bridge write time
      taps[0](KEY, { idr: true, captureNs: 5n, bridgeNs: 9n }, now);
      expect(s.replay()?.v[1].ns).toBe(5); // capture time preferred
      await s.changeQuality({ preset: 'crisp' });
      expect(s.replay()).toBeNull(); // a new connection, a new (empty) ring
      taps[0](KEY, { idr: true, captureNs: 0n, bridgeNs: 2n }, now); // the old connection's late frame goes nowhere
      expect(s.replay()).toBeNull();
      taps[1](KEY, { idr: true, captureNs: 0n, bridgeNs: 3n }, performance.now());
      expect(s.replay()?.v).toHaveLength(1);
      s.disconnect();
      expect(s.replay()).toBeNull();
    });
  });

  describe('a stopped picture', () => {
    /** A bridge and a page on the fake clock: `on` says what works. A new connection or decoder clears `stuck`. */
    function player(on: { frames: boolean; draw: boolean; sound: boolean; stuck: boolean; curable: boolean }) {
      const said: number[][] = [];
      const asked = { key: 0, decoder: 0 };
      const f = fakeDeps({
        startVideo: (_t, _c, _d, onFirst) => {
          const stats: any = { framesPresented: 0, lastDrawnAt: null, lastFrameAt: null, lastKeyAt: null, decodeQueueSize: 0 };
          if (on.curable && f.transports.length > 1) Object.assign(on, { frames: true, draw: true });
          const id = setInterval(() => {
            if (on.frames) stats.lastFrameAt = performance.now();
            if (!on.frames || !on.draw || on.stuck) return;
            if (stats.lastDrawnAt === null) onFirst?.();
            stats.lastDrawnAt = performance.now();
          }, 33);
          f.transports.at(-1)!.closed.then(() => clearInterval(id));
          return {
            stats,
            done: new Promise(() => {}),
            askKey: () => asked.key++,
            restartDecoder: () => (asked.decoder++, (on.stuck = false)),
          };
        },
        startAudio: async (_t, _c, _o, onPacket) => {
          const id = setInterval(() => on.sound && onPacket?.({} as any), 5);
          f.transports.at(-1)!.closed.then(() => clearInterval(id));
        },
      });
      f.failAfterFirst.on = false;
      const open = f.deps.open;
      f.deps.open = vi.fn((u, h) => {
        const t = open(u, h) as any;
        t.createUnidirectionalStream = async () => ({
          getWriter: () => ({ write: async (b: Uint8Array) => void said.push([...b.slice(0, 2)]), close: async () => {} }),
        });
        return t;
      });
      return { f, said, asked, notes: () => (f.deps.notify as any).mock.calls.map((c: unknown[]) => c[0] as string) };
    }
    const FINE = { frames: true, draw: true, sound: true, stuck: false, curable: true };
    let warn: ReturnType<typeof vi.spyOn>;
    beforeEach(() => void (warn = vi.spyOn(console, 'warn').mockImplementation(() => {})));
    afterEach(() => warn.mockRestore());

    it('sound_goes_on_without_video: connects again by itself', async () => {
      const on = { ...FINE };
      const p = player(on);
      const s = new StreamSession(p.f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(warn).not.toHaveBeenCalled();
      on.frames = false; // the bridge may send no more stream data, not even a key frame
      await vi.advanceTimersByTimeAsync(3000);
      expect(p.asked).toEqual({ key: 1, decoder: 0 });
      expect(p.f.deps.open).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(4000);
      expect(p.f.deps.open).toHaveBeenCalledTimes(2);
      expect(p.f.deps.api.startStream, 'the game and Sunshine are left alone').not.toHaveBeenCalled();
      expect(get(s.state)).toBe('live');
      expect(get(s.picture)).toBe(true);
      expect(p.notes()).toEqual(['The picture stopped. Connecting again', 'Reconnected']);
      expect(p.said, 'and the bridge logs both').toEqual([
        [3, 1],
        [3, 3],
      ]);
      expect(warn).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(600_000);
      expect(p.f.deps.open, 'then it is quiet').toHaveBeenCalledTimes(2);
      s.disconnect();
    });

    it('a_stuck_decoder_is_restarted_on_the_same_connection', async () => {
      const on = { ...FINE };
      const p = player(on);
      const s = new StreamSession(p.f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(5000);
      on.stuck = true;
      await vi.advanceTimersByTimeAsync(60_000);
      expect(p.asked).toEqual({ key: 1, decoder: 1 });
      expect(p.f.deps.open).toHaveBeenCalledTimes(1);
      expect(p.notes()).toEqual([]);
      s.disconnect();
    });

    it('gives_up_after_3_new_connections_and_keeps_the_sound', async () => {
      const on = { ...FINE, curable: false };
      const p = player(on);
      const s = new StreamSession(p.f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(5000);
      on.frames = false;
      await vi.advanceTimersByTimeAsync(3_600_000);
      expect(p.f.deps.open).toHaveBeenCalledTimes(4);
      expect(p.f.deps.notify).toHaveBeenLastCalledWith(expect.stringContaining('Try reloading the page'), true);
      expect(p.notes().filter((n: string) => n.includes('reloading'))).toHaveLength(1);
      expect(get(s.state)).toBe('live');
      expect(p.f.transports[3].close).not.toHaveBeenCalled();
      s.disconnect();
    });

    it('a_page_that_left_repairs_nothing', async () => {
      const on = { ...FINE };
      const p = player(on);
      const s = new StreamSession(p.f.deps);
      await s.connect(LIVE);
      await vi.advanceTimersByTimeAsync(5000);
      on.frames = false;
      await vi.advanceTimersByTimeAsync(1000);
      s.disconnect();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(warn).not.toHaveBeenCalled();
      expect(p.f.deps.open).toHaveBeenCalledTimes(1);
    });
  });
});
