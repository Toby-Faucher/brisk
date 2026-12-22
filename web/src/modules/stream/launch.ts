// What the Stream page says about a game started without Big Picture (GET /api/stream/play).
import { ApiError, type PlayInfo, type SteamNeeds } from '../../state/api';

export type Notice = {
  /** `wait`: a small pill, nothing to do. `ask`: a card with buttons. */
  tone: 'wait' | 'ask';
  title: string;
  detail: string | null;
  /** Set when it is about a Steam window: this one can be hidden. */
  needs?: SteamNeeds;
};

const ASKS: Record<SteamNeeds, string> = {
  'sign-in': 'It wants you to sign in.',
  'steam-guard': 'It wants a Steam Guard code or your approval.',
  'cloud-conflict': 'The saves on the machine and in the Steam Cloud differ. Choose which ones to keep.',
  agreement: 'There is an agreement to accept before the game starts.',
  'launch-options': 'It asks how to start the game.',
  other: 'One of its windows waits for an answer.',
};
/** What Steam asks, in a sentence. A newer hostd may know more kinds than this page. */
export const steamAsks = (n: SteamNeeds) => ASKS[n] ?? ASKS.other;

/** What Steam needs on the stream that runs now. */
export const steamNeeds = (p: PlayInfo | null): SteamNeeds | null => (p?.live && p.steamNeeds) || null;

/**
 * The notice over the stream, or null when there is nothing to say (the game runs, or no game was started).
 * A question from Steam goes first, unless it is the one the user hid.
 */
export function notice(p: PlayInfo | null, hidden: SteamNeeds | null = null): Notice | null {
  const needs = steamNeeds(p);
  if (needs && needs !== hidden) return { tone: 'ask', title: 'Steam needs you', detail: steamAsks(needs), needs };
  const g = p?.live ? p.game : null;
  if (!g) return null;
  switch (g.phase) {
    case 'starting':
      return { tone: 'wait', title: `Starting ${g.name}…`, detail: null };
    case 'updating':
      return { tone: 'wait', title: `Steam is updating ${g.name}…`, detail: 'It starts when the update is done' };
    case 'timed-out':
      return {
        tone: 'ask',
        title: `${g.name} has not started yet`,
        detail: 'Steam may be waiting for an answer from you. Show Steam to check.',
      };
    case 'failed':
      return {
        tone: 'ask',
        title: `${g.name} did not start`,
        detail: `${g.message ?? 'It gave no reason'}. Show Steam to check, or go back to the Library.`,
      };
    default:
      return null;
  }
}

/**
 * Asks for the play state now and every `every` ms while `alive()`. Stops for good at a 404 (a hostd from
 * before the toggle); any other failure is skipped, the next ask may work.
 */
export async function followPlay(ask: () => Promise<PlayInfo>, on: (p: PlayInfo) => void, alive: () => boolean, every = 1000) {
  while (alive()) {
    try {
      const p = await ask();
      if (!alive()) return;
      on(p);
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) return;
    }
    await new Promise((r) => setTimeout(r, every));
  }
}
