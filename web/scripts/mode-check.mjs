// @ts-check
// Light and dark (Bento) on the built page, against `astro preview` with a mocked /api: the saved mode is on the page
// before any app script runs, no frame shows the other mode on load or across page changes, Match my computer follows
// the computer live, and nobody's look changes without a choice.
//   npm run build && npx astro preview --host 127.0.0.1 --port 4495 &   then   node scripts/mode-check.mjs
import { chromium } from 'playwright-core';
import { exe } from './browser.mjs';

const BASE = process.env.BASE ?? 'http://127.0.0.1:4495';
const sleep = (/** @type {number} */ ms) => new Promise((r) => setTimeout(r, ms));
let fails = 0;
/** @param {string} n @param {boolean} ok */
const check = (n, ok, x = '') => (ok || fails++, console.log(`${ok ? 'ok  ' : 'FAIL'} ${n}${x ? ` (${x})` : ''}`));

// The page ground of each look (themes/bento/theme.css and dark.css, styles/tokens.css).
const LIGHT = 'rgb(230, 233, 240)';
const DARK = 'rgb(13, 15, 20)';
const ORIGINAL = 'rgb(11, 12, 15)';

const browser = await chromium.launch({ executablePath: exe });

/**
 * A fresh browser with `saved` as its settings (null: none) on a computer that asks for `scheme`.
 * @param {Record<string, unknown> | null} saved @param {'light' | 'dark'} scheme
 */
async function open(saved, scheme, { holdScripts = false } = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, colorScheme: scheme });
  await ctx.route('**/api/**', (r) => {
    const p = new URL(r.request().url()).pathname;
    if (p === '/api/machines') return r.fulfill({ status: 404, json: {} });
    return r.fulfill({ json: p === '/api/games' ? { games: [], ownedAvailable: true } : p === '/api/sessions' ? { sessions: [] } : {} });
  });
  // Every app script held back: what shows then is the head script and the CSS alone, which is the first paint.
  if (holdScripts) await ctx.route('**/_astro/*.js', (r) => r.abort());
  await ctx.addInitScript((s) => {
    if (s && !sessionStorage.getItem('seeded')) localStorage.setItem('brisk.settings', s);
    sessionStorage.setItem('seeded', '1'); // later loads keep what the page saved
    /** Every ground colour a frame was drawn with. */
    const seen = new Set();
    Object.assign(window, { __grounds: seen });
    const look = () => {
      const bg = document.body && getComputedStyle(document.body).backgroundColor;
      if (bg && bg !== 'rgba(0, 0, 0, 0)') seen.add(bg);
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
    // a swap drops <html>'s attributes; this sees the page as each swap left it
    document.addEventListener('astro:after-swap', () => queueMicrotask(() => seen.add(getComputedStyle(document.body).backgroundColor)));
  }, saved && JSON.stringify(saved));
  const page = await ctx.newPage();
  page.on('pageerror', (e) => check('no page error', false, e.message));
  return { ctx, page };
}
const ground = (/** @type {import('playwright-core').Page} */ p) => p.evaluate(() => getComputedStyle(document.body).backgroundColor);
const grounds = (/** @type {import('playwright-core').Page} */ p) =>
  p.evaluate(() => [.../** @type {{ __grounds: Set<string> }} */ (/** @type {unknown} */ (window)).__grounds]);
const saved = (/** @type {import('playwright-core').Page} */ p) =>
  p.evaluate(() => JSON.parse(localStorage.getItem('brisk.settings') ?? '{}'));
/** Through the client router, as a click on the dock does. */
const goTo = async (/** @type {import('playwright-core').Page} */ p, /** @type {string} */ path) => {
  await p.locator(`.side a[href="${path}"]`).first().click();
  await p.waitForURL(`**${path}`);
  await sleep(500);
};

try {
  // 1. before any app script: already in the right mode
  for (const [name, s, scheme, want] of /** @type {const} */ ([
    ['dark, on a light computer', { ui: 'bento', mode: 'dark' }, 'light', DARK],
    ['light, on a dark computer', { ui: 'bento', mode: 'light' }, 'dark', LIGHT],
    ['match, on a dark computer', { ui: 'bento', mode: 'system' }, 'dark', DARK],
    ['bento saved before modes existed, on a dark computer', { ui: 'bento' }, 'dark', LIGHT],
    ['nothing saved, on a dark computer', null, 'dark', ORIGINAL],
    ['the original style with mode dark saved', { ui: 'brisk', mode: 'dark' }, 'light', ORIGINAL],
  ])) {
    for (const path of ['/', '/library', '/settings', '/machines', '/history', '/stream']) {
      const { ctx, page } = await open(s, scheme, { holdScripts: true });
      await page.goto(BASE + path);
      await sleep(150);
      const [now, all] = [await ground(page), await grounds(page)];
      check(`first paint ${path}: ${name}`, now === want && all.every((g) => g === want), `${now}; seen ${all.join(' ')}`);
      await ctx.close();
    }
  }

  // 2. load, then page changes, then a reload: never another ground
  for (const [mode, scheme, want] of /** @type {const} */ ([
    ['dark', 'light', DARK],
    ['system', 'dark', DARK],
    ['light', 'dark', LIGHT],
  ])) {
    const { ctx, page } = await open({ ui: 'bento', mode }, scheme);
    await page.goto(`${BASE}/`);
    await page.waitForLoadState('networkidle');
    for (const p of ['/library', '/machines', '/settings', '/history', '/']) await goTo(page, p);
    await page.goBack();
    await sleep(500);
    const all = await grounds(page);
    check(`page changes: ${mode} on a ${scheme} computer`, all.length === 1 && all[0] === want, all.join(' '));
    await page.reload();
    await page.waitForLoadState('networkidle');
    const again = await grounds(page);
    check(`reload: ${mode} on a ${scheme} computer`, again.length === 1 && again[0] === want, again.join(' '));
    await ctx.close();
  }

  // 3. Match my computer follows live, also after a page change; Light and Dark do not
  {
    const { ctx, page } = await open({ ui: 'bento', mode: 'system' }, 'light');
    await page.goto(`${BASE}/settings`);
    await page.waitForLoadState('networkidle');
    const flip = async (/** @type {'light' | 'dark'} */ to) => (
      await page.emulateMedia({ colorScheme: to }), await sleep(150), ground(page)
    );
    check('match starts light', (await ground(page)) === LIGHT);
    check('match follows the computer to dark', (await flip('dark')) === DARK);
    check('and back to light', (await flip('light')) === LIGHT);
    await goTo(page, '/library');
    check('still follows after a page change', (await flip('dark')) === DARK && (await flip('light')) === LIGHT);
    await goTo(page, '/settings');

    await page.getByRole('button', { name: 'Dark', exact: true }).click();
    await sleep(150);
    check('choosing Dark switches at once and is saved', (await ground(page)) === DARK && (await saved(page)).mode === 'dark');
    check('Dark stays on a light computer', (await flip('light')) === DARK);
    await page.getByRole('button', { name: 'Light', exact: true }).click();
    check('Light stays on a dark computer', (await flip('dark')) === LIGHT);

    // Alt+U flips styles as before and leaves the mode alone
    await page.getByRole('button', { name: 'Dark', exact: true }).click();
    await page.keyboard.press('Alt+u');
    await sleep(150);
    const next = await saved(page);
    check('Alt+U goes to the next style and keeps the mode', next.ui !== 'bento' && next.mode === 'dark', JSON.stringify(next));
    await page.keyboard.press('Alt+Shift+U');
    await sleep(150);
    check('Alt+Shift+U comes back to Bento, still dark', (await ground(page)) === DARK && (await saved(page)).ui === 'bento');
    await ctx.close();
  }

  // 4. picking a mode from another style switches to Bento
  {
    const { ctx, page } = await open({ ui: 'brisk' }, 'light');
    await page.goto(`${BASE}/settings`);
    await page.waitForLoadState('networkidle');
    await page.getByRole('button', { name: 'Match my computer' }).click();
    await sleep(150);
    const s = await saved(page);
    check('a mode picked on another style switches to Bento', s.ui === 'bento' && s.mode === 'system', JSON.stringify(s));
    check('and shows it', (await ground(page)) === LIGHT);
    await ctx.close();
  }
} catch (e) {
  check('mode-check ran', false, (e instanceof Error && e.stack) || String(e));
} finally {
  await browser.close();
}
console.log(fails ? `${fails} FAILED` : 'all ok');
process.exit(fails ? 1 : 0);
