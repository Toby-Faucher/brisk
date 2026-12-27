// Where you were in the Library when you left it: filters, system, search, sort, the scroll place, each shelf's own place and the
// card you had. Kept in memory (the router keeps this module across pages); a reload starts fresh.
import type { Filter, Sort } from './library';

/** One shelf: how far it is scrolled, whether "Show all" is on, and how many cards that shows. */
export type ShelfPlace = { left: number; grid: boolean; shown: number };
export type Place = {
  q: string;
  f: Filter;
  sort: Sort;
  tag: string | null;
  system: string | null;
  y: number;
  shelves: Record<string, ShelfPlace>;
  /** The focused card (its data-gid) and the shelf it was in. */
  card: { shelf: string; gid: string } | null;
};

let saved: Place | null = null;

/** Clicking Library while in the Library starts at the top again: leaving for the same page saves nothing. */
export const savePlace = (p: Place, to: string, here: string) => {
  saved = to.replace(/\/$/, '') === here.replace(/\/$/, '') ? null : p;
};

/** The saved place, unless the link asks for another tag (`?tag=`): then the page opens as that link says. */
export const placeFor = (search: string): Place | null => {
  const tag = new URLSearchParams(search).get('tag');
  return saved && (tag === null || tag === saved.tag) ? saved : null;
};
