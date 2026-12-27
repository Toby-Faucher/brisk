import { describe, expect, it } from 'vitest';
import { placeFor, savePlace, type Place } from './place';

const p: Place = { q: 'ha', f: 'installed', sort: 'az', tag: 'auto-coop', system: null, y: 900, shelves: {}, card: null };

describe('library place', () => {
  it('comes back after another page, with no tag or the same tag in the link', () => {
    savePlace(p, '/stream', '/library');
    expect(placeFor('')).toBe(p);
    expect(placeFor('?tag=auto-coop')).toBe(p);
  });
  it('gives way to a link that asks for another tag', () => {
    savePlace(p, '/', '/library');
    expect(placeFor('?tag=auto-backlog')).toBeNull();
  });
  it('is dropped by going to the Library from the Library', () => {
    savePlace(p, '/library/', '/library');
    expect(placeFor('')).toBeNull();
  });
});
