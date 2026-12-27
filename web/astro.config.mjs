// @ts-check
import { defineConfig } from 'astro/config';
import svelte from '@astrojs/svelte';
import { execSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const commit = (() => {
  try {
    return execSync('git rev-parse --short HEAD', { stdio: ['ignore', 'pipe', 'ignore'] })
      .toString()
      .trim();
  } catch {
    return 'unknown';
  }
})();

// The page's build id, for the "Brisk was updated" notice (src/state/update.ts). A hash of what goes into the page, so the
// same sources give the same id: a rebuild, or a change only to hostd, is not an update. Tests and notes do not count.
const build = (() => {
  const root = fileURLToPath(new URL('.', import.meta.url));
  const tree = (/** @type {string} */ dir) => readdirSync(join(root, dir), { recursive: true }).map((f) => `${dir}/${f}`);
  const hash = createHash('sha256');
  for (const f of [...tree('src'), ...tree('public'), 'astro.config.mjs', 'package-lock.json'].sort()) {
    if (/\.test\.ts$|\.fixture\.svelte$|\.md$|^src\/test\//.test(f) || !statSync(join(root, f)).isFile()) continue;
    hash
      .update(`${f}\0`)
      .update(readFileSync(join(root, f)))
      .update('\0');
  }
  return hash.digest('hex').slice(0, 16);
})();

// Static build (web/dist), served on localhost: WebTransport and WebCodecs need a secure
// context, and http://localhost is one (see docs/m2-notes.md).
export default defineConfig({
  integrations: [svelte()],
  vite: { define: { __BRISK_COMMIT__: JSON.stringify(commit), __BRISK_BUILD__: JSON.stringify(build) } },
});
