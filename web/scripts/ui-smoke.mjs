// UI smoke test: hostd (fixtures + fake bridge + mock Steam API, sentinel key) serving web/dist,
// driven by headless Chrome. Needs 127.0.0.1:8443 free (hostd binds it and checks Host against it; both are fixed in
// code), a built web/dist and openssl on PATH (hostd makes the bridge's certificate with it). Exit codes: 0 pass, 1 fail, 3 skipped because 8443 is taken (the live hostd service;
// BRISK_SMOKE_ALLOW_SKIP=1 turns a skip into exit 0). The axe rules it applies are also checked without hostd by
// scripts/axe-check.mjs.
//   node scripts/ui-smoke.mjs        (env: BRISK_HOSTD=path to brisk-hostd, BRISK_CHROMIUM=chrome-headless-shell)
// hostd gets none of the caller's Brisk settings, home folder or desktop session, so a run from a shell, a service or
// an agent behaves the same and never touches a real config or screen. Steam's art CDN is stood in for: no internet needed.
// It cannot prove video: a real WebTransport connect fails against the fake bridge, so the Stream
// page is only checked for degrading to its reconnecting/failed state without page errors.
import { chromium } from 'playwright-core';
import { exe } from './browser.mjs';
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { axe } from './axe.mjs';

const free = await new Promise((r) => {
  const s = net
    .createServer()
    .once('error', () => r(false))
    .listen(8443, '127.0.0.1', () => s.close(() => r(true)));
});
if (!free) {
  const code = process.env.BRISK_SMOKE_ALLOW_SKIP === '1' ? 0 : 3;
  console.log(
    `SMOKE SKIPPED (exit ${code}): 127.0.0.1:8443 is in use (the live hostd service?). Stop it first, or run scripts/axe-check.mjs for the a11y part.`,
  );
  process.exit(code);
}

if (spawnSync('openssl', ['version']).status !== 0) {
  console.log('SMOKE FAIL: openssl is not on PATH; hostd needs it for the stream certificate. Add it to PATH and run again.');
  process.exit(1);
}

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const FIX = `${root}/crates/brisk-hostd/tests/fixtures`;
const OUT = `${os.tmpdir()}/ui-smoke-shots-${process.getuid()}`; // per user: another user's folder is not writable
const hostd = process.env.BRISK_HOSTD ?? `${root}/target/release/brisk-hostd`;
const KEY = 'SMOKE-SENTINEL-KEY-0123456789';
const TOTAL = 139;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// What every cover, hero and logo on Steam's CDN is answered with: one pixel.
const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');

fs.mkdirSync(OUT, { recursive: true });
const work = fs.mkdtempSync(`${OUT}/work-`);
const w = (p, s, mode) => (fs.mkdirSync(path.dirname(`${work}/${p}`), { recursive: true }), fs.writeFileSync(`${work}/${p}`, s, { mode }));

// Installed: Portal 2 and the quoted Pokemon (from the fixtures) plus Half-Life 2 below; everything else is owned only.
const installed = { 620: 'Portal 2', 1091500: 'Pokemon Legends', 220: 'Half-Life 2' };
for (const [id, name] of Object.entries(installed))
  w(
    `steam/steamapps/appmanifest_${id}.acf`,
    `"AppState"\n{\n\t"appid"\t\t"${id}"\n\t"name"\t\t"${name}"\n\t"StateFlags"\t\t"4"\n\t"installdir"\t\t"x"\n\t"LastPlayed"\t\t"1700000000"\n\t"SizeOnDisk"\t\t"1000000000"\n}\n`,
  );
w('steam/steamapps/libraryfolders.vdf', `"libraryfolders"\n{\n\t"0"\n\t{\n\t\t"path"\t\t"${work}/steam"\n\t}\n}\n`);
w('steam/config/loginusers.vdf', '"users"\n{\n\t"76561198000000000"\n\t{\n\t\t"MostRecent"\t"1"\n\t}\n}\n');
w('key', KEY);
const games = Object.entries(installed).map(([id, name]) => ({ appid: +id, name, playtime_forever: 10, rtime_last_played: 1700000000 }));
for (let i = 0; games.length < TOTAL; i++) games.push({ appid: 900000 + i, name: `Filler Game ${i}`, playtime_forever: 0 });
const mock = http.createServer((req, res) => {
  const ok = req.url.includes('/IPlayerService/GetOwnedGames/v1/') && req.url.includes(`key=${KEY}`);
  res.writeHead(ok ? 200 : 403).end(ok ? JSON.stringify({ response: { game_count: TOTAL, games } }) : '');
});
await new Promise((r) => mock.listen(0, '127.0.0.1', r));
w('bin/steam', `#!/bin/sh\necho "$@" >> '${work}/steam.log'\n`, 0o755);
w('bridge.sh', `#!/bin/sh\nFAKE_BRIDGE_LOG='${work}/bridge.log' exec '${FIX}/fake-bridge.sh' "$@"\n`, 0o755);

const results = [];
const check = (name, ok, extra = '') => (results.push(ok), console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${extra ? ` (${extra})` : ''}`));
let child, browser;
// axe reads colours as they are drawn, so text that is still fading in reads as low contrast. Wait until no animation
// with an end is running and no opacity has changed for a moment (that covers the tweens done in JavaScript).
const settled = async (page) => {
  let last = null;
  for (let i = 0; i < 100; i++) {
    const now = await page.evaluate(() => {
      const timed = document.getAnimations().filter((a) => a.playState === 'running' && a.timeline === document.timeline);
      const loops = new Set(timed.filter((a) => a.effect.getComputedTiming().endTime === Infinity).map((a) => a.effect.target));
      if (timed.some((a) => !loops.has(a.effect.target))) return null;
      return [...document.querySelectorAll('body *')].map((e) => (loops.has(e) ? '' : getComputedStyle(e).opacity)).join();
    });
    if (now !== null && now === last) return;
    last = now;
    await sleep(100);
  }
  throw new Error('the page never stopped fading');
};
// Until the islands are hydrated a click or a key press does nothing.
const hydrated = (page) => page.waitForFunction(() => !document.querySelector('astro-island[ssr]'));
const go = async (page, url) => (await page.goto(url), await hydrated(page));
const a11y = async (page, name) => {
  await settled(page);
  const bad = await axe(page);
  check(`axe (WCAG A/AA, serious+critical): ${name}`, bad.length === 0, bad.join('; '));
};
const shot = async (page, n) => (await page.screenshot({ path: `${OUT}/${n}.png` }), console.log(`screenshot ${OUT}/${n}.png`));

try {
  // Not the caller's: BRISK_* settings, INVOCATION_ID (under systemd hostd keeps the secret out of its page line, so
  // every page is 403) and the desktop session (a stream start could change the size of a real screen).
  const own = Object.entries(process.env).filter(
    ([k]) => !/^(BRISK_|XDG_(CONFIG|DATA)_HOME$|INVOCATION_ID$|SWAYSOCK$|WAYLAND_DISPLAY$)/.test(k),
  );
  fs.mkdirSync(`${work}/home`);
  child = spawn(hostd, [`${root}/web/dist`], {
    env: {
      ...Object.fromEntries(own),
      HOME: `${work}/home`,
      BRISK_OUTPUT_MODE: 'off',
      PATH: `${work}/bin:${process.env.PATH}`,
      BRISK_STEAM_DIR: `${work}/steam`,
      BRISK_STEAM_KEY_FILE: `${work}/key`,
      BRISK_STEAM_API_BASE: `http://127.0.0.1:${mock.address().port}`,
      BRISK_STEAM_STORE_BASE: `http://127.0.0.1:${mock.address().port}`,
      BRISK_BRIDGE_BIN: `${work}/bridge.sh`,
      BRISK_DATA_DIR: `${work}/data`,
      BRISK_LISTEN: '127.0.0.1:4433',
      BRISK_SECRET_FILE: `${work}/secret`,
      BRISK_TLS_DIR: `${work}/tls`,
    },
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  let out = '';
  child.stdout.on('data', (d) => (out += d));
  for (let i = 0; i < 100 && !/page\t\S+/.test(out); i++) await sleep(100);
  const pageUrl = out.match(/page\t(\S+)/)?.[1];
  if (!pageUrl) throw new Error(`hostd printed no page line: ${out}`);
  const secret = new URL(pageUrl).searchParams.get('s');

  browser = await chromium.launch({ executablePath: exe });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  // Record every canvas context type, to prove /stream creates no WebGL context.
  await ctx.addInitScript(() => {
    const g = HTMLCanvasElement.prototype.getContext;
    window.__ctx = [];
    HTMLCanvasElement.prototype.getContext = function (t, ...a) {
      window.__ctx.push(t);
      return g.call(this, t, ...a);
    };
  });
  await ctx.route('https://cdn.cloudflare.steamstatic.com/**', (r) => r.fulfill({ contentType: 'image/png', body: PIXEL }));
  const page = await ctx.newPage();
  const errs = [];
  // This hostd is a single host (no machines file), and says so by answering /api/machines with 404. The page asks
  // once per load and Chrome logs the status. Only that one answer is expected; it is checked below.
  const singleHost = (m) => m.text().includes('status of 404') && new URL(m.location().url).pathname === '/api/machines';
  page.on('console', (m) => {
    if (m.type() !== 'error' || singleHost(m)) return;
    const from = m.location().url;
    errs.push(`console: ${m.text()}${from ? ` [${new URL(from).pathname}]` : ''}`);
  });
  page.on('pageerror', (e) => errs.push(`pageerror: ${e}`));
  const take = () => errs.splice(0);

  await go(page, pageUrl);
  for (const [name, p] of [
    ['home', '/'],
    ['library', '/library'],
    ['machines', '/machines'],
    ['history', '/history'],
    ['settings', '/settings'],
  ]) {
    if (p !== '/') await go(page, new URL(p, pageUrl).href);
    await page.waitForLoadState('networkidle');
    await sleep(500);
    const raised = take();
    check(`${name} loads without console/page errors`, raised.length === 0, raised.join('; '));
    if (p === '/library') {
      await page.waitForSelector('button.g');
      const cards = await page.locator('button.g').count();
      check(`library renders ${cards} card nodes for ${TOTAL} games (< 60)`, cards > 0 && cards < 60);
    }
    await a11y(page, name);
    await shot(page, name);
  }
  const hub = await page.evaluate(async (sec) => (await fetch('/api/machines', { headers: { 'x-brisk-secret': sec } })).status, secret);
  check('GET /api/machines is 404 on a single host', hub === 404, String(hub));
  for (const tab of ['streaming', 'controller', 'about']) {
    await page.goto(new URL(`/settings#${tab}`, pageUrl).href);
    await sleep(500);
    await a11y(page, `settings #${tab}`);
  }
  await go(page, new URL('/machines', pageUrl).href);
  await page.getByRole('button', { name: 'Restart Sunshine' }).click();
  await page.getByRole('dialog').waitFor();
  await a11y(page, 'restart dialog open');
  await page.keyboard.press('Escape');

  // Command menu
  await go(page, new URL('/library', pageUrl).href);
  await page.waitForSelector('button.g');
  await page.keyboard.press('Control+k');
  await page.getByPlaceholder('Do something…').fill('portal 2');
  const found = await page
    .getByText('Launch Portal 2')
    .first()
    .waitFor()
    .then(
      () => true,
      () => false,
    );
  check('Ctrl+K finds a game by name', found);
  await a11y(page, 'command menu open');
  await shot(page, 'command-menu');
  await page.keyboard.press('Escape');

  // Accent persists across reload
  await go(page, new URL('/settings', pageUrl).href);
  await page.getByRole('radio', { name: 'pink' }).click();
  await page.reload();
  const accent = await page.evaluate(() => document.documentElement.dataset.accent);
  check('accent change persists after reload', accent === 'pink', accent);

  // Secret guard
  const st = await page.evaluate(async () => (await fetch('/api/stream', { method: 'POST', body: '{}' })).status);
  check('POST /api/stream without the secret is 403', st === 403, String(st));
  const stGet = await page.evaluate(async () => (await fetch('/api/stream')).status);
  check('GET /api/stream without the secret is 403', stGet === 403, String(stGet));

  // Launch Portal 2 from the Library: its card opens the detail panel, Play is in there (fake bridge: no video,
  // WebTransport will fail). The mock answers the Store with 403, so the panel shows "No store details".
  await go(page, new URL('/library', pageUrl).href);
  await page
    .getByRole('button', { name: /^Portal 2 / })
    .first()
    .click();
  const panel = page.getByRole('dialog', { name: 'Portal 2' });
  await panel.getByText('No store details').waitFor();
  await a11y(page, 'game detail panel');
  await panel.getByRole('button', { name: 'Play', exact: true }).click();
  await page.waitForURL(/\/stream/);
  let live = null;
  for (let i = 0; i < 40 && live?.state !== 'live'; i++) {
    live = await page.evaluate(async (sec) => (await fetch('/api/stream', { headers: { 'x-brisk-secret': sec } })).json(), secret);
    await sleep(250);
  }
  check("stream state reaches 'live'", live?.state === 'live', live?.state);
  const bridgeLog = fs.readFileSync(`${work}/bridge.log`, 'utf8');
  check(
    'default codec is H.264 (--codec h264)',
    live?.codec === 'h264' && bridgeLog.includes('--codec h264'),
    `${live?.codec}; ${bridgeLog.trim()}`,
  );
  const bad = await page.evaluate(
    async (sec) =>
      (
        await fetch('/api/stream', {
          method: 'POST',
          headers: { 'x-brisk-secret': sec, 'content-type': 'application/json' },
          body: '{"preset":"custom","codec":"av1"}',
        })
      ).status,
    secret,
  );
  check('unknown codec is 400', bad === 400, String(bad));
  await sleep(1000);
  const steamLog = fs.existsSync(`${work}/steam.log`) ? fs.readFileSync(`${work}/steam.log`, 'utf8') : '';
  check('steam://rungameid/620 sent after the tap', steamLog.includes('steam://rungameid/620'), steamLog.trim());
  await page.mouse.move(600, 300);
  await page.mouse.move(600, 1);
  await page.waitForSelector('[role=toolbar].on', { timeout: 5000 }).then(
    () => check('ghost bar appears at the top edge', true),
    () => check('ghost bar appears at the top edge', false),
  );
  await shot(page, 'stream-ghostbar');
  const degraded = await page
    .getByText('Lost the connection')
    .waitFor({ timeout: 30000 })
    .then(
      () => true,
      () => false,
    );
  await shot(page, 'stream-degraded');
  if (degraded) await a11y(page, 'stream degraded');
  check('stream degrades to the failed state (no real video to connect to)', degraded);
  const thrown = take().filter((e) => e.startsWith('pageerror'));
  check('stream page raised no page errors', thrown.length === 0, thrown.join('; '));

  // Stream page (fresh load): no smoke canvas, no WebGL context
  await page.goto(new URL('/stream', pageUrl).href);
  await sleep(1000);
  const s = await page.evaluate(() => ({ ctx: window.__ctx, smoke: document.querySelectorAll('canvas[aria-hidden="true"]').length }));
  check('/stream has no Smoke canvas and no WebGL context', s.smoke === 0 && !s.ctx.some((t) => /webgl/.test(t)), JSON.stringify(s));
} catch (e) {
  console.error(`error: ${e.stack ?? e}`);
  results.push(false);
} finally {
  await browser?.close().catch(() => {});
  if (child && child.exitCode === null) {
    child.kill('SIGTERM'); // hostd stops its bridge first
    await Promise.race([new Promise((r) => child.once('exit', r)), sleep(5000)]);
    if (child.exitCode === null) child.kill('SIGKILL');
  }
  mock.close();
  fs.rmSync(work, { recursive: true, force: true });
}
const ok = results.length > 0 && results.every(Boolean);
console.log(ok ? 'SMOKE PASS' : 'SMOKE FAIL');
process.exit(ok ? 0 : 1);
