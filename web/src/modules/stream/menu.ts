// Logic of the Stream page's menu (Ctrl+Alt+B): which games it lists, and what has to close before another one starts.
import { ApiError, type Game } from '../../state/api';
import { gameKey } from '../../state/gameId';
import { searchGames, sortGames } from '../library/library';

const SHOWN = 6;

/** Installed games: running first, then the ones played last; with a query, the best matches. */
export function menuGames(games: Game[], q: string): Game[] {
  const installed = games.filter((g) => g.installed);
  const list = q.trim() ? searchGames(installed, q) : sortGames(installed, 'last-played');
  const first = q.trim() ? list : [...list.filter((g) => g.running), ...list.filter((g) => !g.running)];
  return first.slice(0, SHOWN);
}

/**
 * The games to quit before `target` starts, the streamed one last: hostd ends a stream without Big Picture soon after
 * its game closes. None when `target` runs already (it is only shown again).
 */
export function toQuit(games: Game[], target: Game, streamed: string | null): Game[] {
  if (target.running) return [];
  const last = (g: Game) => Number(gameKey(g) === streamed);
  return games.filter((g) => g.running && gameKey(g) !== gameKey(target)).sort((a, b) => last(a) - last(b));
}

/** "A", "A and B", "A, B and C". */
export const names = (games: Game[]) =>
  games.length < 2
    ? (games[0]?.name ?? '')
    : `${games
        .slice(0, -1)
        .map((g) => g.name)
        .join(', ')} and ${games[games.length - 1].name}`;

/** Quits `games` one after the other. Answers with the first one that is still running, or null when all are gone. */
export async function quitAll(games: Game[], quit: (key: string) => Promise<{ state: string }>): Promise<Game | null> {
  for (const g of games) {
    try {
      if ((await quit(gameKey(g))).state !== 'closed') return g;
    } catch (e) {
      // It closed by itself since the list was read.
      if (!(e instanceof ApiError && e.status === 409 && e.message === 'not running')) throw e;
    }
  }
  return null;
}
