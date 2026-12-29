import { describe, expect, it } from 'vitest';
import type { VideoStats } from '../../lib/video';
import {
  CONNECT_MS,
  DECODER_MS,
  KEY_MS,
  LIMIT,
  LIMIT_MS,
  MSG_STALL,
  SILENT_MS,
  START_MS,
  stallLine,
  stallMessage,
  Watchdog,
  type Step,
} from './watchdog';

const TICK = 500;

/** A page on a clock: `run` ticks for `ms` and gives every step with the time since the run began. */
function page() {
  const w = new Watchdog();
  let now = 1000;
  const s = { drawnAt: null as number | null, frameAt: null as number | null, heardAt: null as number | null };
  const run = (ms: number, on: { draw?: boolean; frames?: boolean; sound?: boolean }) => {
    const from = now;
    const steps: [Step, number][] = [];
    while (now < from + ms) {
      now += TICK;
      if (on.frames) s.frameAt = now - 5;
      if (on.draw) s.drawnAt = now - 3;
      if (on.sound) s.heardAt = now - 2;
      const step = w.tick(now, s);
      if (step) steps.push([step, now - from]);
    }
    return steps;
  };
  const connect = () => {
    s.drawnAt = s.frameAt = s.heardAt = null;
    w.start(now);
  };
  connect();
  return { w, run, connect, sleep: (ms: number) => (now += ms) };
}
const FINE = { draw: true, frames: true, sound: true };
const SOUND = { sound: true };
const names = (s: [Step, number][]) => s.map(([n]) => n);
const soon = (at: number, ms: number) => {
  expect(at).toBeGreaterThanOrEqual(ms);
  expect(at).toBeLessThanOrEqual(ms + 2 * TICK);
};

describe('Watchdog', () => {
  it('sound_only: a key frame, then a new connection', () => {
    const p = page();
    expect(p.run(60_000, FINE)).toEqual([]);
    const steps = p.run(10_000, SOUND);
    expect(names(steps)).toEqual(['key', 'connect']);
    soon(steps[0][1], KEY_MS);
    soon(steps[1][1], CONNECT_MS);
  });

  it('frames_arrive_but_none_is_drawn: the decoder is restarted before the connection', () => {
    const p = page();
    p.run(5000, FINE);
    const steps = p.run(10_000, { frames: true, sound: true });
    expect(names(steps)).toEqual(['key', 'decoder', 'connect']);
    soon(steps[1][1], DECODER_MS);
  });

  it('a_step_that_helped_ends_it', () => {
    const p = page();
    p.run(5000, FINE);
    expect(names(p.run(2000, SOUND))).toEqual(['key']);
    expect(p.run(60_000, FINE)).toEqual([]);
    expect(names(p.run(2000, SOUND)), 'the next stop starts over').toEqual(['key']);
  });

  it('a_still_picture_keeps_arriving_and_is_left_alone', () => {
    // Also at one picture a second, far below the 30 a second Sunshine sends of a still screen.
    const p = page();
    p.run(5000, FINE);
    const steps: unknown[] = [];
    for (let i = 0; i < 600; i++) steps.push(...p.run(TICK, FINE), ...p.run(TICK, SOUND));
    expect(steps).toEqual([]);
  });

  it('nothing_arrives_at_all: a short outage passes, a long one gets a new connection', () => {
    const p = page();
    p.run(5000, FINE);
    expect(names(p.run(9000, {}))).toEqual(['key']);
    expect(p.run(5000, FINE)).toEqual([]);
    const steps = p.run(15_000, {});
    expect(names(steps)).toEqual(['key', 'connect']);
    soon(steps[1][1], SILENT_MS);
  });

  it('one_stray_packet_in_an_outage_is_not_a_working_link', () => {
    const p = page();
    p.run(5000, FINE);
    expect(names([...p.run(3500, {}), ...p.run(TICK, SOUND), ...p.run(3000, {})])).toEqual(['key']);
    expect(p.run(5000, FINE)).toEqual([]);
    // The link is back but the picture is not.
    const steps = [...p.run(5000, {}), ...p.run(4000, SOUND)];
    expect(names(steps)).toEqual(['key', 'connect']);
  });

  it('stops_after_LIMIT_new_connections_and_says_so_once', () => {
    const p = page();
    p.run(5000, FINE);
    const steps: Step[] = [];
    for (let i = 0; i < 10; i++) {
      const now = names(p.run(10_000, SOUND));
      steps.push(...now);
      if (now.includes('connect')) p.connect();
    }
    expect(steps.filter((s) => s === 'connect')).toHaveLength(LIMIT);
    expect(steps.filter((s) => s === 'stop')).toHaveLength(1);
    expect(steps.at(-1)).toBe('stop');
    // Long after, one more stop is worth a try again.
    p.run(LIMIT_MS, FINE);
    expect(names(p.run(10_000, SOUND))).toEqual(['key', 'connect']);
  });

  it('a_picture_that_comes_back_for_a_moment_does_not_reset_the_limit', () => {
    const p = page();
    p.run(5000, FINE);
    const steps: Step[] = [];
    for (let i = 0; i < 6; i++) {
      const now = names(p.run(10_000, SOUND));
      steps.push(...now);
      if (now.includes('connect')) p.connect();
      p.run(1000, FINE);
    }
    expect(steps.filter((s) => s === 'connect')).toHaveLength(LIMIT);
  });

  it('a_new_connection_gets_longer_for_its_first_picture', () => {
    const p = page();
    p.run(5000, FINE);
    p.connect();
    expect(p.run(START_MS, SOUND)).toEqual([]);
    expect(names(p.run(10_000, SOUND))).toEqual(['key', 'connect']);
  });

  it('waits_for_the_first_picture_of_a_stream', () => {
    const p = page();
    expect(p.run(120_000, SOUND), 'the game is still starting').toEqual([]);
    p.run(1000, FINE);
    p.w.reset();
    p.connect();
    expect(p.run(120_000, SOUND), 'another game').toEqual([]);
  });

  it('a_page_that_slept_starts_counting_again', () => {
    const p = page();
    p.run(5000, FINE);
    p.sleep(3_600_000);
    expect(p.run(1000, {})).toEqual([]);
    expect(p.run(5000, FINE)).toEqual([]);
  });
});

describe('what goes into the logs', () => {
  const s = {
    lastFrameAt: 9000,
    lastKeyAt: null,
    lastDrawnAt: 6000,
    undrawnFrames: 7,
    undrawnBytes: 70_000,
    decoderState: 'configured',
    decodeQueueSize: 2,
    decodeErrors: 1,
    keyRequests: 4,
    streamsReset: 5,
    lastError: 'EncodingError',
  } as VideoStats;

  it('message_for_the_bridge', () => {
    // The same bytes are read in `stall_message_from_the_page` in the bridge's session.rs.
    const hex = [...stallMessage('decoder', s, 10_000)].map((b) => b.toString(16).padStart(2, '0')).join('');
    expect(hex).toBe('03020202e8030000ffffffffa00f0000070000007011010001000000');
    expect(stallMessage('stop', { ...s, decoderState: null, decodeQueueSize: 999 }, 0).slice(0, 4)).toEqual(
      Uint8Array.of(MSG_STALL, 4, 0, 255),
    );
  });

  it('line_for_the_console', () => {
    const line = stallLine('connect', s, 9990, 10_000);
    for (const part of [
      'step connect',
      'drawn 4000 ms ago',
      'last frame 1000 ms ago',
      'last key frame never',
      'last sound 10 ms ago',
      '7 frames (70000 bytes)',
      'decoder configured with 2 waiting',
      'EncodingError',
    ])
      expect(line).toContain(part);
  });
});
