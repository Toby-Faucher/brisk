/** The next `n` frames: after two, code on a frame loop or an observer has had its turn. */
export const frames = (n = 2): Promise<void> =>
  new Promise((done) => requestAnimationFrame(() => (n > 1 ? void frames(n - 1).then(done) : done())));

/**
 * Waits for `done`, counted in frames, not milliseconds: a loaded machine draws only a few a second, so
 * what waits for a frame can take seconds there. The `expect` after it says what was missing.
 */
export async function until(done: () => boolean, max = 300): Promise<void> {
  for (let n = 0; n < max && !done(); n++) await frames(1);
}
