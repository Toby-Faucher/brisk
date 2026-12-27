// The DS pop-out (docs/ui-notes.md, "Pop out a DS screen") on the built page, against `astro preview` with a mocked /api
// and a mocked WebTransport: a melonDS-like test picture, H.264 encoded in the page, runs through the real decoder, and
// what the page writes on its input stream is recorded.
//   npm run build && npx astro preview --host 127.0.0.1 --port 4471 &   then   node scripts/ds-popout-check.mjs
// Real window focus needs a window manager: with HEADED=1 (inside a sway, see docs/ui-notes.md) `swaymsg` moves the focus
// and covers the main window; without it both windows always count as focused and those checks are skipped.
// Screenshots go to $OUT.
import { chromium } from 'playwright-core';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { exe } from './browser.mjs';

const BASE = process.env.BASE ?? 'http://127.0.0.1:4471';
const OUT = process.env.OUT ?? '/tmp/ds-popout-shots';
const HEADED = !!process.env.HEADED;
fs.mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let fails = 0;
const check = (n, ok, x = '') => (ok || fails++, console.log(`${ok ? 'ok  ' : 'FAIL'} ${n}${x !== '' ? ` (${x})` : ''}`));

// The picture: 1920x1080, a 28 px menu bar, the screens stacked below it as melonDS does by default.
const [W, H, MENU] = [1920, 1080, 28];
const K = (H - MENU) / 384;
const X0 = W / 2 - 128 * K;
const topY = MENU;
const botY = MENU + 192 * K;
const ABS = 32767;
/** Where a DS touch pixel is, as the bridge gets it. */
const abs = (dx, dy) => [((X0 + dx * K) / W) * ABS, ((botY + dy * K) / H) * ABS];

const game = { id: 'emu:melonds:kart', appid: 7, name: 'Test Kart DS', emulator: 'melonds', system: 'nds', source: 'emu', installed: true };
const steam = { id: 'steam:620', appid: 620, name: 'Portal 2', source: 'steam', installed: true };
const live = {
  state: 'live',
  preset: 'balanced',
  codec: 'h264',
  appid: 7,
  gameId: game.id,
  wt: 'https://127.0.0.1:1/x',
  hash: '00'.repeat(32),
  width: W,
  height: H,
  fps: 60,
  bitrateKbps: 20000,
  hostSize: [W, H],
};
const LAYOUT = { rotation: 0, gap: 0, layout: 0, sizing: 0, swap: false, integerScaling: false, aspectTop: 0, aspectBottom: 0 };

/** Runs in the page before its own scripts. */
function fake({ W, H, MENU, K, X0, topY, botY }) {
  const src = new OffscreenCanvas(W, H);
  const g = src.getContext('2d');
  const paint = (n) => {
    g.fillStyle = '#000';
    g.fillRect(0, 0, W, H);
    g.fillStyle = '#ececec';
    g.fillRect(0, 0, W, MENU);
    g.fillStyle = '#222';
    g.font = '16px sans-serif';
    g.textAlign = 'left';
    g.fillText('File   System   View   Config   Help', 10, 20);
    for (const [y, bg, name] of [
      [topY, '#1d4ed8', 'TOP'],
      [botY, '#b45309', 'BOTTOM'],
    ]) {
      g.fillStyle = bg;
      g.fillRect(X0, y, 256 * K, 192 * K);
      g.strokeStyle = '#ffffff55';
      g.lineWidth = 1;
      for (let i = 32; i < 256; i += 32) g.strokeRect(X0 + i * K, y, 0.01, 192 * K);
      for (let i = 32; i < 192; i += 32) g.strokeRect(X0, y + i * K, 256 * K, 0.01);
      g.fillStyle = '#22c55e'; // the mark the stylus aims at
      g.fillRect(X0 + 36 * K, y + 146 * K, 8 * K, 8 * K);
      g.fillStyle = '#fff';
      g.font = `bold ${22 * K}px sans-serif`;
      g.textAlign = 'center';
      g.fillText(name, X0 + 128 * K, y + 104 * K);
      g.beginPath();
      g.arc(X0 + (20 + ((n * 2) % 216)) * K, y + 172 * K, 8 * K, 0, 7);
      g.fill();
    }
  };
  const sent = (window.__sent = []);
  let n = 0;
  let push = null;
  let closeIt;
  const closed = new Promise((r) => (closeIt = r));
  window.__stats = { encoded: 0, idr: true };
  window.WebTransport = class {
    ready = Promise.resolve();
    closed = closed;
    close() {
      closeIt();
      clearInterval(this.t);
    }
    datagrams = { readable: new ReadableStream() };
    getStats = async () => ({ smoothedRtt: 4 });
    async createUnidirectionalStream() {
      window.__stats.idr = true;
      return new WritableStream();
    }
    async createBidirectionalStream() {
      return {
        readable: new ReadableStream(),
        writable: new WritableStream({
          write: (f) =>
            void (f[1] !== 0x14 ? sent.push([...f]) : (window.__beats = (window.__beats ?? 0) + 1), (window.__last = performance.now())),
        }),
      };
    }
    incomingUnidirectionalStreams = new ReadableStream({ start: (c) => (push = c) });
    constructor() {
      const enc = new VideoEncoder({
        output: (chunk) => {
          const b = new Uint8Array(21 + chunk.byteLength);
          const v = new DataView(b.buffer);
          v.setUint32(0, window.__stats.encoded++, true);
          v.setUint8(4, chunk.type === 'key' ? 1 : 0);
          chunk.copyTo(b.subarray(21));
          push.enqueue(new ReadableStream({ start: (c) => (c.enqueue(b), c.close()) }));
        },
        error: (e) => console.error('encoder', e),
      });
      enc.configure({
        codec: 'avc1.640028',
        width: W,
        height: H,
        bitrate: 2e7,
        framerate: 60,
        avc: { format: 'annexb' },
        latencyMode: 'realtime',
      });
      // A worker's clock: the test picture must not slow down with the page's own timers (a real host's does not).
      const w = new Worker(URL.createObjectURL(new Blob(['setInterval(() => postMessage(0), 33)'])));
      w.onmessage = () => {
        if (enc.encodeQueueSize > 2) return;
        paint(n);
        const f = new VideoFrame(src, { timestamp: n++ * 33333 });
        enc.encode(f, { keyFrame: window.__stats.idr });
        window.__stats.idr = false;
        f.close();
      };
      closed.then(() => (w.terminate(), enc.close()));
    }
  };
}

let quit = () => browser.close();
/** Chromium as a person would start it: Playwright's own launch makes every page count as focused and turns off the
 *  slowing of covered windows, which are the two things to check here. */
async function plainBrowser() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ds-popout-'));
  const args = [
    `--user-data-dir=${dir}`,
    '--remote-debugging-port=0',
    '--ozone-platform=wayland',
    '--no-first-run',
    '--no-default-browser-check',
  ];
  const child = spawn(exe, [...args, 'about:blank'], { stdio: 'ignore' });
  quit = async () => {
    const ended = new Promise((r) => child.once('exit', r));
    await (await browser.newBrowserCDPSession()).send('Browser.close').catch(() => {});
    await Promise.race([ended, sleep(3000)]);
    child.kill('SIGKILL');
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  };
  const file = path.join(dir, 'DevToolsActivePort');
  for (let i = 0; i < 100 && !fs.existsSync(file); i++) await sleep(100);
  await sleep(200);
  return chromium.connectOverCDP(`http://127.0.0.1:${fs.readFileSync(file, 'utf8').split('\n')[0]}`, { noDefaults: true });
}
const browser = HEADED ? await plainBrowser() : await chromium.launch({ executablePath: exe });
const sway = (...a) => execFileSync('swaymsg', a, { encoding: 'utf8' });

async function open({ info = live, layout = LAYOUT, prefs } = {}) {
  const ctx = HEADED ? browser.contexts()[0] : await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await ctx.addInitScript(fake, { W, H, MENU, K, X0, topY, botY });
  // Not Playwright's `route`: with it on, every load in the popped-out window hangs.
  await ctx.addInitScript(
    (answers) => {
      const real = window.fetch;
      window.fetch = async (r, o) => {
        const p = new URL(r?.url ?? r, location.href).pathname;
        if (!p.startsWith('/api/')) return real(r, o);
        if (p === '/api/machines') return Response.json({}, { status: 404 }); // one host, no hub
        return Response.json(answers[p] ?? {});
      };
    },
    {
      '/api/games': { games: [game, steam], ownedAvailable: true, idScheme: 1 },
      '/api/stream': info,
      '/api/emulators/melonds/screens': layout,
      '/api/host': { name: 'host', sunshine: 'ready', uptimeS: 1, cpuTempC: 40, gpuTempC: 40, path: 'direct', relay: null },
      '/api/prefs': { prefs: {} },
      '/api/stream/play': { desktop: false, live: false, steamShown: false, game: null, error: null },
    },
  );
  if (prefs) await ctx.addInitScript((p) => localStorage.setItem('brisk.dsPopout', p), JSON.stringify(prefs));
  const page = await ctx.newPage();
  page.on('pageerror', (e) => (fails++, console.log('FAIL pageerror', e.message)));
  page.on('console', (m) => m.type() === 'error' && console.log('  console:', m.text()));
  await page.goto(`${BASE}/stream`);
  return { ctx, page };
}
const barIn = async (page) => {
  await page.mouse.move(640, 300);
  await page.mouse.move(640, 1);
};
async function pop({ ctx, page }) {
  await page
    .waitForFunction(() => document.querySelector('#video')?.width > 1000, null, { timeout: 6000 })
    .catch(async (e) => {
      console.log(
        '  state:',
        await page.evaluate(() =>
          [
            document.querySelector('.stream')?.dataset.state,
            JSON.stringify(window.__stats),
            document.querySelector('#video')?.width,
            document.body.innerText.slice(0, 200),
          ].join(' / '),
        ),
      );
      throw e;
    });
  await barIn(page);
  const [win] = await Promise.all([ctx.waitForEvent('page'), page.getByRole('button', { name: 'Pop out a DS screen' }).click()]);
  win.on('pageerror', (e) => (fails++, console.log('FAIL pageerror (window)', e.message)));
  await win.waitForFunction(() => document.querySelector('canvas')?.width > 300);
  await sleep(300);
  return win;
}
/** Colour of the shown picture near its corners and centre, and of just inside its edges: no black or neighbour bleeding in. */
const edges = (p, sel) =>
  p.evaluate((sel) => {
    const c = document.querySelector(sel);
    const o = new OffscreenCanvas(c.width, c.height).getContext('2d');
    o.drawImage(c, 0, 0);
    const at = (x, y) => [...o.getImageData(x, y, 1, 1).data.slice(0, 3)];
    const [w, h] = [c.width - 1, c.height - 1];
    return { size: [c.width, c.height], px: [at(9, 0), at(w - 9, 0), at(9, h), at(w - 9, h), at(0, 20), at(w, 20)] };
  }, sel);
/** The colour on the screen at a place in the window, from a screenshot: what the eye sees, turned and scaled. */
async function seen(p, x, y) {
  const png = (await p.screenshot({ timeout: 5000 })).toString('base64');
  return p.evaluate(
    async ([png, x, y]) => {
      const b = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
      const o = new OffscreenCanvas(b.width, b.height).getContext('2d');
      o.drawImage(b, 0, 0);
      return [...o.getImageData(x * (b.width / innerWidth), y * (b.height / innerHeight), 1, 1).data.slice(0, 3)];
    },
    [png, x, y],
  );
}
const near = (a, b, tol) => a.every((v, i) => Math.abs(v - b[i]) <= tol);
const sent = (page) => page.evaluate(() => window.__sent.splice(0));
const u16 = (f, i) => f[i] | (f[i + 1] << 8);
const points = (fs) => fs.filter((f) => f[1] === 0x17).map((f) => [u16(f, 2), u16(f, 4)]);
const TOL = 1.5 * (ABS / H); // about one and a half frame pixels
const ORANGE = [180, 83, 9];
const BLUE = [29, 78, 216];
const GREEN = [34, 197, 94];

try {
  // 1. pop out, crops, screenshots, stylus in every turn
  const s = await open();
  const win = await pop(s);
  const { page } = s;
  await win.screenshot({ path: `${OUT}/window-bottom.png` });
  await page.mouse.move(640, 400);
  await sleep(1200);
  await page.screenshot({ path: `${OUT}/main-top.png` });
  const e = await edges(win, 'canvas');
  const wantSize = [Math.floor(256 * K), Math.floor(192 * K)];
  check('window: the bottom screen, exactly', near(e.size, wantSize, 1) && e.px.every((p) => near(p, ORANGE, 40)), JSON.stringify(e));
  const vars = await page.evaluate(() => document.querySelector('.stage').getAttribute('style'));
  check('main: the top screen fills it', vars?.includes(`--y: ${MENU};`), vars);
  const tl = await win.evaluate(() => document.title);
  check('window title', tl === 'Bottom screen · Test Kart DS', tl);

  await sent(page);
  const DS = [40, 150]; // a touch pixel off both axes, so no turn can be mistaken for another
  for (const t of [0, 1, 2, 3]) {
    const b = await win.locator('canvas').boundingBox();
    const [u, v] = [DS[0] / 256, DS[1] / 192];
    const [du, dv] = [
      [u, v],
      [1 - v, u],
      [1 - u, 1 - v],
      [v, 1 - u],
    ][t]; // clockwise
    const [vw, vh] = await win.evaluate(() => [innerWidth, innerHeight]);
    const spot = await seen(win, b.x + du * b.width, b.y + dv * b.height);
    const fits =
      Math.abs(b.width / b.height - (t % 2 ? 3 / 4 : 4 / 3)) < 0.01 &&
      Math.min(vw - b.width, vh - b.height) < 1 &&
      b.x >= -0.5 &&
      b.y >= -0.5;
    check(
      `turned ${t * 90}: fills the window, and the green mark is where it should be`,
      fits && near(spot, GREEN, 60),
      `${JSON.stringify(b)} in ${vw}x${vh}, ${spot}`,
    );
    await win.mouse.move(b.x + du * b.width, b.y + dv * b.height);
    await win.mouse.down();
    await win.mouse.up();
    await sleep(60);
    const f = await sent(page);
    const p = points(f).at(-1);
    const clicks = f.filter((x) => x[1] === 0x12).map((x) => x.slice(2));
    check(
      `stylus in the window, turned ${t * 90}`,
      near(p ?? [0, 0], abs(...DS), TOL) && JSON.stringify(clicks) === '[[1,1],[1,0]]',
      `${p} want ${abs(...DS).map(Math.round)}, clicks ${JSON.stringify(clicks)}`,
    );
    if (t === 1) await win.screenshot({ path: `${OUT}/window-turned.png` });
    await win.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await win.evaluate(() => document.querySelector('[aria-label=Turn]').click());
    await sleep(250);
  }
  // a drag that leaves the window stays on the screen's edge, and the release is sent
  {
    const b = await win.locator('canvas').boundingBox();
    await win.mouse.move(b.x + 30, b.y + 30);
    await win.mouse.down();
    await win.mouse.move(b.x - 500, b.y + 30, { steps: 3 });
    await win.mouse.up();
    await sleep(60);
    const f = await sent(page);
    const p = points(f).at(-1);
    check(
      'a drag past the edge stays on it',
      Math.abs(p[0] - abs(0, 0)[0]) < TOL && f.at(-1).join() === '3,18,1,0',
      `${p} last ${f.at(-1)}`,
    );
  }
  // keys in the window
  await win.keyboard.press('KeyX');
  await sleep(60);
  check('keys in the window go to the game', (await sent(page)).map((f) => f.join()).join(' ') === '4,16,88,1,0 4,16,88,0,0');

  // 2. swap: the main window has the touch screen now
  await win.evaluate(() => document.querySelector('[aria-label="Show the top screen here"]').click());
  await sleep(300);
  const e2 = await edges(win, 'canvas');
  check(
    'swapped: the window shows the top screen',
    e2.px.every((p) => near(p, BLUE, 40)),
    JSON.stringify(e2.px),
  );
  await sent(page);
  {
    const [vw, vh] = await page.evaluate(() => [innerWidth, innerHeight]);
    const k = Math.min(vw / 256, vh / 192);
    await page.mouse.click((vw - 256 * k) / 2 + DS[0] * k, (vh - 192 * k) / 2 + DS[1] * k);
    await sleep(100);
    const f = await sent(page);
    const p = points(f).at(-1);
    check('stylus in the main window', near(p ?? [0, 0], abs(...DS), TOL), `${p} want ${abs(...DS).map(Math.round)}`);
    check(
      'a click there takes no Pointer Lock or fullscreen',
      await page.evaluate(() => !document.pointerLockElement && !document.fullscreenElement),
    );
  }
  await page.mouse.move(640, 400);
  await sleep(1200);
  await page.screenshot({ path: `${OUT}/main-bottom.png` });
  await win.screenshot({ path: `${OUT}/window-top.png` });

  // 3. focus between the windows, and a covered main window (needs a window manager)
  if (HEADED) {
    const focus = (title) => (sway(`[title="${title}"] focus`), sleep(250));
    const has = () => Promise.all([page.evaluate(() => document.hasFocus()), win.evaluate(() => document.hasFocus())]);
    const MAIN = '^Stream';
    const POP = '^Top screen';
    await focus(MAIN);
    await page.evaluate(() => document.querySelector('#video').focus());
    await sent(page);
    const key = async (p, type) => {
      const c = await s.ctx.newCDPSession(p);
      await c.send('Input.dispatchKeyEvent', { type, code: 'KeyX', key: 'x', windowsVirtualKeyCode: 88 });
      await c.detach();
    };
    await key(page, 'keyDown');
    const before = (await has()).join();
    await focus(POP);
    const after = (await has()).join();
    check('sway moves the focus', before === 'true,false' && after === 'false,true', `${before} -> ${after}`);
    check('a key held while the focus moves to the window stays held', (await sent(page)).join(' ') === '4,16,88,1,0');
    await key(win, 'keyUp');
    await sleep(60);
    check('and its release in the window arrives', (await sent(page)).join(' ') === '4,16,88,0,0');
    await key(win, 'keyDown');
    await focus(MAIN);
    check('the same on the way back', (await sent(page)).join(' ') === '4,16,88,1,0');
    sway('workspace other');
    await sleep(400);
    check('neither focused: released', (await sent(page)).join(' ') === '4,16,88,0,0', (await has()).join());
    sway('workspace 1');

    // The main page hidden, which is what a browser makes of a fully covered window: here another tab is in front of it.
    await focus(MAIN);
    const front = await s.ctx.newPage();
    await front.bringToFront();
    await sleep(300);
    await focus(POP);
    const vis = await page.evaluate(() => document.visibilityState);
    const draws = () =>
      win.evaluate(async () => {
        const c = document.querySelector('canvas');
        const o = new OffscreenCanvas(64, 48).getContext('2d', { willReadFrequently: true });
        let [n, last] = [0, ''];
        const end = performance.now() + 3000;
        while (performance.now() < end) {
          o.drawImage(c, 0, 0, 64, 48);
          const h = o.getImageData(0, 36, 64, 8).data.join();
          if (h !== last) n++;
          last = h;
          await new Promise((r) => requestAnimationFrame(r));
        }
        return n / 3;
      });
    const fps = await draws();
    check(
      'hidden main page: the other window keeps its rate (30 fps sent)',
      vis === 'hidden' && fps > 24,
      `${fps.toFixed(1)} pictures/s, main is ${vis}`,
    );
    await sent(page);
    await key(win, 'keyDown');
    let gap = 0;
    for (let i = 0; i < 60; i++, await sleep(50)) gap = Math.max(gap, await page.evaluate(() => performance.now() - window.__last));
    const held = (await sent(page)).join(' ');
    check(
      'hidden main page: a held key keeps its heartbeat',
      gap < 700 && held === '4,16,88,1,0',
      `longest silence ${gap.toFixed(0)} ms, ${held}`,
    );
    await key(win, 'keyUp');
    await front.close();
    await sleep(300);
  } else console.log('skip focus and cover checks (HEADED=1 in a sway)');

  // 4. closing: by its button, by the window itself, and with the main window
  const [w1, h1] = await win.evaluate(() => [innerWidth, innerHeight]);
  await Promise.all([
    win.waitForEvent('close'),
    win.evaluate(() => void setTimeout(() => document.querySelector('[aria-label="Put it back"]').click())),
  ]);
  await sleep(200);
  const style = () => page.evaluate(() => document.querySelector('.stage').getAttribute('style'));
  check('put back: both screens in the main window', !(await style()));
  const kept = JSON.parse(await page.evaluate(() => localStorage.getItem('brisk.dsPopout')));
  check(
    'remembered: screen, turn, size',
    kept.screen === 'top' && kept.turn === 0 && kept.width === w1 && kept.height === h1,
    JSON.stringify(kept),
  );
  const win2 = await pop(s);
  check('and used again', (await win2.title()).startsWith('Top screen'));
  await win2.evaluate(() => window.close()).catch(() => {});
  await sleep(300);
  check(
    'closing the window itself does the same',
    !(await style()) && (await page.getByRole('button', { name: 'Pop out a DS screen' }).count()) === 1,
  );
  const win3 = await pop(s);
  await page.close({ runBeforeUnload: false });
  await sleep(400);
  check('closing the main window closes the other', win3.isClosed());
  if (!HEADED) await s.ctx.close();

  // 5. not offered for other games
  const o = await open({ info: { ...live, appid: 620, gameId: 'steam:620' } });
  await o.page.waitForFunction(() => document.querySelector('#video')?.width > 1000);
  await barIn(o.page);
  check('not offered for a Steam game', (await o.page.getByRole('button', { name: 'Pop out a DS screen' }).count()) === 0);
} catch (e) {
  fails++;
  console.log('FAIL', e);
} finally {
  await quit();
}
console.log(fails ? `${fails} failed` : 'all passed', `· screenshots in ${OUT}`);
process.exit(fails ? 1 : 0);
