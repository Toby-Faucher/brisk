// Is the server now serving another build of the page than the one this tab loaded? Not hostd's or the hub's version:
// those are deployed apart from the page. The page has its build id compiled in (astro.config.mjs) and whatever serves
// it, hostd from disk or the hub from its own binary, serves that build's id as /build.json.
import { get, writable } from 'svelte/store';

/** What the tab keeps: the build it loaded ('' = a dev build, never compared) and the newer ones that were dismissed. */
export type Tab = { build: string; dismissed: string[] };

export function updateCheck(tab: Tab) {
  /** The build to tell about, or null. */
  const newer = writable<string | null>(null);
  let asking: Promise<void> | null = null;
  /** Ask the server, or wait for the question already out. */
  const check = () => (asking ??= ask().finally(() => (asking = null)));
  async function ask() {
    if (!tab.build) return;
    try {
      const r = await fetch('/build.json', { cache: 'no-store', signal: AbortSignal.timeout(10_000) });
      if (r.status === 404) return newer.set(null); // a server from before this file
      if (!r.ok) return;
      const b: unknown = (await r.json())?.build;
      if (typeof b !== 'string' || !b) return;
      newer.set(b === tab.build || tab.dismissed.includes(b) ? null : b);
    } catch {
      // unreachable, restarting or not JSON: a failed check says nothing either way
    }
  }
  function dismiss() {
    const b = get(newer);
    if (b) tab.dismissed.push(b);
    newer.set(null);
  }
  return { newer, check, dismiss };
}

// Kept on the window, not in this module: after an update a client navigation imports the NEW build's modules into the
// same tab, and the tab is still not the new page.
const w = globalThis as { briskTab?: Tab };
export const update = updateCheck(
  (w.briskTab ??= { build: import.meta.env.DEV || typeof __BRISK_BUILD__ !== 'string' ? '' : __BRISK_BUILD__, dismissed: [] }),
);

/** The Stream page says when no stream is running on it: until then the notice waits. */
export const streamOver = writable(false);
