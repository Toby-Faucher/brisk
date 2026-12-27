import type { Game, GameLocal, GameSaves, SaveItem } from '../../state/api';
import { pickResume } from '../home/home';
import { fmtAgo } from '../../ui/format';
import type { Notes, TagColor } from '../../state/notes';
import { gameCaps, pick } from '../../state/gameId';

export type Filter = 'all' | 'installed' | 'not-installed' | 'recent';

export type Sort = 'default' | 'az' | 'most-played' | 'last-played';

const RECENT_S = 30 * 86_400;

/** `now` is unix ms; Game.lastPlayed is unix seconds. */
export function filterGames(games: Game[], f: Filter, now = Date.now()): Game[] {
  if (f === 'installed') return games.filter((g) => g.installed);
  if (f === 'not-installed') return games.filter((g) => !g.installed);
  if (f === 'recent') return games.filter((g) => g.lastPlayed != null && now / 1000 - g.lastPlayed <= RECENT_S);
  return games;
}

/** Names that are not just the id in capitals (`ps3` is PS3 by itself, and so is a system added later). */
const SYSTEM_NAMES: Record<string, string> = { steam: 'Steam', app: 'Apps', wii: 'Wii', gamecube: 'GameCube', nds: 'DS' };
/** For an emulator game whose record names no system. */
const EMULATOR_SYSTEM: Record<string, string> = { dolphin: 'wii', melonds: 'nds', rpcs3: 'ps3', pcsx2: 'ps2' };

/** What a game runs on: `steam`, `app` (a Flatpak app), or the console. */
export function systemOf(g: Game): string {
  if (g.emulator) return g.system || EMULATOR_SYSTEM[g.emulator] || g.emulator;
  if (g.source === 'app' || g.via) return 'app';
  return g.system || (g.source === 'emu' || gameCaps(g).controls ? 'other' : 'steam');
}
export const systemName = (id: string): string =>
  SYSTEM_NAMES[id] ?? (id.length <= 4 ? id.toUpperCase() : id.charAt(0).toUpperCase() + id.slice(1));

/** The systems these games run on: Steam first, the rest by name. */
export function systemsIn(games: Game[]): { id: string; name: string }[] {
  const ids = [...new Set(games.map(systemOf))];
  return ids
    .map((id) => ({ id, name: systemName(id) }))
    .sort((a, b) => Number(b.id === 'steam') - Number(a.id === 'steam') || a.name.localeCompare(b.name));
}
/** null: all games. */
export const filterBySystem = (games: Game[], id: string | null): Game[] => (id === null ? games : games.filter((g) => systemOf(g) === id));

export type SmartTagId = 'auto-backlog' | 'auto-controller' | 'auto-coop' | 'auto-almost' | 'auto-updated';
export type SmartTag = { id: SmartTagId; name: string; color: TagColor; symbol: string; test: (g: Game) => boolean };

/** Read-only tags computed on the page from the game list; never stored in the notes. */
export const SMART_TAGS: SmartTag[] = [
  { id: 'auto-backlog', name: 'Backlog', color: 'gray', symbol: 'bookmark', test: (g) => g.playtimeMin < 30 },
  { id: 'auto-controller', name: 'Controller', color: 'blue', symbol: 'gamepad', test: (g) => g.controller === 'full' },
  { id: 'auto-coop', name: 'Co-op', color: 'green', symbol: 'users', test: (g) => g.coop },
  {
    id: 'auto-almost',
    name: 'Almost done',
    color: 'yellow',
    symbol: 'trophy',
    test: (g) => !!g.achTotal && (g.achUnlocked ?? 0) / g.achTotal >= 0.8 && (g.achUnlocked ?? 0) < g.achTotal,
  },
  { id: 'auto-updated', name: 'Updated', color: 'orange', symbol: 'bolt', test: (g) => g.updated },
];

const rule = (id: SmartTagId) => SMART_TAGS.find((t) => t.id === id)!.test;

export const smartTags = (g: Game): SmartTag[] => SMART_TAGS.filter((t) => t.test(g));

/** A random item, or null for an empty list. `rnd` returns [0, 1). */
export const pickRandom = <T>(items: T[], rnd: () => number = Math.random): T | null =>
  items[Math.min(items.length - 1, Math.floor(rnd() * items.length))] ?? null;

/** null: all games; else the games carrying tag `tagId` (your tag while it exists, or a smart tag's rule). Keeps the order. */
export function filterByTag(games: Game[], notes: Notes, tagId: string | null): Game[] {
  if (tagId === null) return games;
  const smart = SMART_TAGS.find((t) => t.id === tagId);
  if (smart) return games.filter(smart.test);
  if (!notes.tags[tagId]) return [];
  return games.filter((g) => pick(notes.games, g)?.tags.includes(tagId));
}

/** 'default' keeps the incoming order (search relevance, then most played); the others are stable sorts of a copy. */
export function sortGames(games: Game[], s: Sort): Game[] {
  if (s === 'az') return [...games].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
  if (s === 'most-played') return [...games].sort((a, b) => b.playtimeMin - a.playtimeMin);
  if (s === 'last-played') return [...games].sort((a, b) => (b.lastPlayed ?? -1) - (a.lastPlayed ?? -1)); // never played last
  return games;
}

/** Lowercase, accents dropped, punctuation as single spaces: "Pokémon: Legends" -> "pokemon legends". */
export const fold = (s: string) =>
  s
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();

/** Matches on a word start rank before plain substrings; ties (and an empty query) go most played first. */
export function searchGames(games: Game[], q: string): Game[] {
  const fq = fold(q);
  const ranked: [number, Game][] = [];
  for (const g of games) {
    const n = ' ' + fold(g.name);
    if (n.includes(' ' + fq)) ranked.push([0, g]);
    else if (n.includes(fq)) ranked.push([1, g]);
  }
  return ranked.sort((a, b) => a[0] - b[0] || b[1].playtimeMin - a[1].playtimeMin).map((r) => r[1]);
}

/** Splits keeping input order, a running game first; the hero is the same game Home's Resume card offers. `recent`: the
 *  Installed shelf goes by last played instead, games that were never played after those. */
export function shelves(games: Game[], recent = false): { installed: Game[]; notInstalled: Game[]; fortnight: Game[]; hero: Game | null } {
  const runningFirst = (a: Game, b: Game) => Number(b.running) - Number(a.running);
  const fortnight = games.filter((g) => g.playtime2wkMin > 0).sort((a, b) => runningFirst(a, b) || b.playtime2wkMin - a.playtime2wkMin);
  return {
    installed: games
      .filter((g) => g.installed)
      .sort((a, b) => runningFirst(a, b) || (recent ? (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0) : 0)),
    notInstalled: games.filter((g) => !g.installed),
    fortnight,
    hero: pickResume(games),
  };
}

/** Backlog shelf: up to 40, least played first, then by name. */
export const backlog = (games: Game[]): Game[] =>
  games
    .filter(rule('auto-backlog'))
    .sort((a, b) => a.playtimeMin - b.playtimeMin || a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }))
    .slice(0, 40);

/** Almost-done shelf: closest to 100% first. */
export const almostDone = (games: Game[]): Game[] =>
  games.filter(rule('auto-almost')).sort((a, b) => b.achUnlocked! / b.achTotal! - a.achUnlocked! / a.achTotal!);

const OVERSCAN = 2;
const MAX_MOUNTED = 32; // enough for a 4K-wide shelf

/** Card indexes [start, end) to mount for a horizontal shelf; `stride` is card width plus gap. */
export function visibleRange(scrollLeft: number, width: number, stride: number, total: number): { start: number; end: number } {
  const start = Math.max(0, Math.min(total, Math.floor(scrollLeft / stride) - OVERSCAN));
  const end = Math.min(total, Math.ceil((scrollLeft + width) / stride) + OVERSCAN, start + MAX_MOUNTED);
  return { start, end };
}

export const fmtFortnight = (min: number) => `${min < 60 ? `${min} min` : `${(min / 60).toFixed(1)} h`} this fortnight`;
const fmtBytes = (b: number) =>
  b < 1e6 ? `${Math.max(1, Math.round(b / 1e3))} KB` : b < 1e9 ? `${(b / 1e6).toFixed(1)} MB` : `${(b / 1e9).toFixed(1)} GB`;
export const fmtSize = (b: number | null) => (b ? `${(b / 1e9).toFixed(b < 1e10 ? 1 : 0)} GB` : null);
/** "Cloud saves: 14 files, 2.1 MB, synced 3 d ago"; null when there are no save files. `now` is unix ms. */
export function savesLine(s: GameLocal['saves'], now = Date.now()): string | null {
  if (!s?.files) return null;
  return `Cloud saves: ${s.files} ${s.files === 1 ? 'file' : 'files'}, ${fmtBytes(s.bytes)}${s.modified ? `, synced ${fmtAgo(s.modified * 1000, now)}` : ''}`;
}
export const installLabel = (g: Game) => (g.sizeBytes ? `Install ${fmtSize(g.sizeBytes)}` : 'Install');
/** A game still running on the host is resumed (streamed as is), not launched again. */

export const playLabel = (g: Game) => (g.running ? 'Resume' : 'Play');
export const badgeLabel = (g: Game) => (g.running ? 'Running' : g.installed ? 'Installed' : (fmtSize(g.sizeBytes) ?? 'Not installed'));

export const updateLabel = (g: Game): string | null =>
  g.update === 'needed' ? 'Update needed' : g.update === 'running' ? 'Updating…' : null;

/** Pixels to scroll a shelf sideways for a vertical wheel, or null to leave the event to the page (shelf at that edge, or nothing to scroll). */
export function wheelToX(dx: number, dy: number, scrollLeft: number, clientWidth: number, scrollWidth: number): number | null {
  if (Math.abs(dy) <= Math.abs(dx)) return null;
  if (dy < 0 ? scrollLeft <= 0 : scrollLeft + clientWidth >= scrollWidth - 1) return null;
  return dy;
}

/** What the Saves section says in place of an empty list. */
export function noSavesLine({ backups: b, codeMissing }: GameSaves): string {
  if (codeMissing)
    return `Brisk could not find this game's saves, because it can't read the game's code from its file.${b?.last ? '' : ' Nothing is backed up.'}`;
  if (b?.last) return 'This game has no saves right now.';
  return `${b ? 'There is nothing to back up yet. ' : ''}Save states and saves show up here after you play.`;
}

/**
 * What the Saves section says about backups, one line each: when the last one was made, that it covers more than this
 * game, and why the latest try failed. Empty when there is nothing to back up, or on an older hostd. `now` is unix ms.
 */
export function backupLines({ items, backups: b, codeMissing }: GameSaves, now = Date.now()): string[] {
  if (!b) return [];
  const lines: string[] = [];
  if (b.last !== null) lines.push(`Last backup ${fmtAgo(b.last * 1000, now)}. ${b.count} kept, ${fmtBytes(b.bytes)}.`);
  else if (items.length && !b.problem) lines.push('No backup yet. Brisk makes one after you close the game.');
  if (codeMissing && items.length) lines.push("Save states are missing here, because Brisk can't read the game's code from its file.");
  if (b.shared) lines.push("Backups include the whole memory card, so they hold other games' saves too.");
  if (b.problem) lines.push(b.problem);
  return lines;
}

const SAVE_ICON = { state: 'replay', 'memory-card': 'clip', 'nand-save': 'host', 'game-save': 'pad' } as const;
const SAVE_WHAT = { state: 'Save state', 'memory-card': 'Memory card', 'nand-save': 'Wii save', 'game-save': 'Game save' } as const;
/** One row of the Saves list: icon, title, and a detail line ("Save state, 4.1 MB, 3 d ago"). `now` is unix ms. */
export function saveRow(i: SaveItem, now = Date.now()) {
  const what = SAVE_WHAT[i.kind];
  const parts = [
    what,
    ...(i.files !== undefined ? [`${i.files} ${i.files === 1 ? 'file' : 'files'}`] : []),
    fmtBytes(i.size),
    ...(i.modified ? [fmtAgo(i.modified * 1000, now)] : []),
  ];
  return { icon: SAVE_ICON[i.kind], title: i.name, detail: parts.join(', '), note: i.note ?? null };
}
