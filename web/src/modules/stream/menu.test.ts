import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../state/api';
import { testGame } from '../../test/game';
import { menuGames, names, quitAll, toQuit } from './menu';

const g = (appid: number, name: string, o = {}) => testGame({ id: `steam:${appid}`, appid, name, ...o });
const ids = (l: { appid: number }[]) => l.map((x) => x.appid);
const list = [
  g(1, 'Alpha', { lastPlayed: 10 }),
  g(2, 'Bravo', { lastPlayed: 30 }),
  g(3, 'Charlie', { running: true, lastPlayed: 1 }),
  g(4, 'Delta', { installed: false, lastPlayed: 99 }),
  ...[5, 6, 7, 8].map((n) => g(n, `Echo ${n}`)),
];

describe('menuGames', () => {
  it('lists six installed games: running first, then the last played', () => {
    expect(ids(menuGames(list, ''))).toEqual([3, 2, 1, 5, 6, 7]);
  });
  it('searches installed games by name', () => {
    expect(ids(menuGames(list, 'brav'))).toEqual([2]);
    expect(menuGames(list, 'delta')).toEqual([]);
  });
});

describe('toQuit', () => {
  it('is every other running game, the streamed one last', () => {
    const many = [g(3, 'C', { running: true }), g(9, 'I', { running: true }), g(1, 'A')];
    expect(ids(toQuit(many, many[2], 'steam:3'))).toEqual([9, 3]);
    expect(toQuit(list, list[2], 'steam:1')).toEqual([]); // it runs: only show it
    expect(toQuit([list[0], list[1]], list[0], null)).toEqual([]);
  });
});

it('names reads as a sentence', () => {
  expect([names([]), names(list.slice(0, 1)), names(list.slice(0, 2)), names(list.slice(0, 3))]).toEqual([
    '',
    'Alpha',
    'Alpha and Bravo',
    'Alpha, Bravo and Charlie',
  ]);
});

describe('quitAll', () => {
  it('goes one by one and stops at a game that stays', async () => {
    const quit = vi.fn(async (k: string) => ({ state: k === 'steam:2' ? 'still-running' : 'closed' }));
    expect(await quitAll(list.slice(0, 3), quit)).toBe(list[1]);
    expect(quit.mock.calls).toEqual([['steam:1'], ['steam:2']]);
  });
  it('takes a game that closed by itself as closed; any other error goes up', async () => {
    expect(await quitAll(list.slice(0, 1), () => Promise.reject(new ApiError('not running', 409)))).toBeNull();
    await expect(quitAll(list.slice(0, 1), () => Promise.reject(new ApiError('already quitting', 409)))).rejects.toThrow(
      'already quitting',
    );
  });
});
