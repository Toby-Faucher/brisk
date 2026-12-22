import { describe, expect, it, vi } from 'vitest';
import { ApiError, type PlayInfo, type PlayPhase } from '../../state/api';
import { followPlay, notice, steamAsks, steamNeeds } from './launch';

const info = (phase: PlayPhase | null, o: Partial<PlayInfo> = {}, message: string | null = null): PlayInfo => ({
  desktop: true,
  live: true,
  steamShown: false,
  game: phase && { id: 'steam:10', name: 'Half-Life', phase, message },
  error: null,
  ...o,
});

describe('notice', () => {
  it('names the game in every step before it runs', () => {
    expect(notice(info('starting'))).toMatchObject({ tone: 'wait', title: 'Starting Half-Life…' });
    expect(notice(info('updating'))).toMatchObject({ tone: 'wait', title: 'Steam is updating Half-Life…' });
    expect(notice(info('timed-out'))).toMatchObject({ tone: 'ask', title: 'Half-Life has not started yet' });
    const failed = notice(info('failed', {}, 'It closed before its window opened'));
    expect(failed).toMatchObject({ tone: 'ask', title: 'Half-Life did not start' });
    expect(failed?.detail).toMatch(/^It closed before its window opened\. /);
  });
  it('says nothing while the game runs, without a game, or on a Big Picture stream', () => {
    for (const p of [null, info('running'), info('ended'), info(null), info('starting', { live: false })]) expect(notice(p)).toBeNull();
  });
});

describe('what Steam needs', () => {
  it('goes before the launch, also during a game and without one', () => {
    for (const phase of ['starting', 'timed-out', 'running', null] as const) {
      expect(notice(info(phase, { steamNeeds: 'sign-in' }))).toMatchObject({ tone: 'ask', title: 'Steam needs you', needs: 'sign-in' });
    }
  });
  it('hidden, the launch is back; another question shows again', () => {
    const p = info('timed-out', { steamNeeds: 'agreement' });
    expect(notice(p, 'agreement')).toMatchObject({ title: 'Half-Life has not started yet' });
    expect(notice(p, 'sign-in')).toMatchObject({ title: 'Steam needs you' });
  });
  it('is nothing on a stream that is over, from an old hostd, or on a Big Picture stream', () => {
    expect(steamNeeds(info('running'))).toBeNull();
    expect(steamNeeds(info('ended', { live: false, steamNeeds: 'sign-in' }))).toBeNull();
    expect(steamNeeds(null)).toBeNull();
  });
  it('has words for a kind this page does not know', () => {
    expect(steamAsks('something-new' as never)).toBe(steamAsks('other'));
  });
});

describe('followPlay', () => {
  it('asks again after a failure and stops when the page is left', async () => {
    const got: PlayInfo[] = [];
    const ask = vi.fn().mockRejectedValueOnce(new ApiError('Request timed out', 0)).mockResolvedValue(info('running'));
    await followPlay(
      ask,
      (p) => void got.push(p),
      () => got.length < 2,
      0,
    );
    expect(ask).toHaveBeenCalledTimes(3);
    expect(got).toHaveLength(2);
  });
  it('stops for good at a hostd without the route', async () => {
    const ask = vi.fn().mockRejectedValue(new ApiError('404 Not Found', 404));
    const on = vi.fn();
    await followPlay(ask, on, () => true, 0);
    expect(ask).toHaveBeenCalledTimes(1);
    expect(on).not.toHaveBeenCalled();
  });
  it('drops an answer that comes after the page was left', async () => {
    let alive = true;
    const on = vi.fn();
    const ask = async () => ((alive = false), info('ended'));
    await followPlay(ask, on, () => alive, 0);
    expect(on).not.toHaveBeenCalled();
  });
});
