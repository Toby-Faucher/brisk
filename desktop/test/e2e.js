// Drives the packaged shell against test/server.py. Needs a display (X11 or Wayland).
// BRISK_TRIAL_BIN: the brisk-trial binary. ARGS: extra Chromium switches, space separated.
// KEYS=wtype (Wayland) or xdotool (X11) types real keys, to test the shortcut and Esc under
// Keyboard Lock. Without it the menu item starts the measurement and Esc is not tested.
// wtype makes up its own keycodes, so only Esc (its first key) is the physical key there, and a
// headless compositor has no pointer: the shortcut and pointer lock are tested with xdotool.
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { _electron } = require('../../web/node_modules/playwright-core');

const KEYS = {
  wtype: {
    tapEsc: ['-k', 'Escape'],
    holdEsc: ['-P', 'Escape', '-s', '3000', '-p', 'Escape'],
  },
  xdotool: {
    shortcut: ['key', 'ctrl+alt+shift+period'],
    tapEsc: ['key', 'Escape'],
    holdEsc: ['keydown', 'Escape', 'sleep', '3', 'keyup', 'Escape'],
  },
}[process.env.KEYS];
// wtype adds a new virtual keyboard each time: give the app a moment to notice it before typing.
const lead = process.env.KEYS === 'wtype' ? ['-s', '700'] : [];
const type = (what) => execFileSync(process.env.KEYS, [...lead, ...KEYS[what]], { stdio: 'inherit' });

const APP = 'http://127.0.0.1:18480';
const OTHER = 'http://127.0.0.1:18481';
const BADTLS = 'https://127.0.0.1:18482';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (ok, name, detail = '') => {
  if (!ok) failed++;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? `  [${detail}]` : ''}`);
};
const info = (name, detail) => console.log(`INFO  ${name}  [${detail}]`);

async function until(fn, ms = 15000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn().catch(() => null);
    if (v || Date.now() > end) return v;
    await sleep(200);
  }
}

async function main() {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'brisk-trial-e2e-'));
  const data = path.join(home, 'data');
  fs.mkdirSync(path.join(home, 'Downloads'));
  fs.mkdirSync(path.join(home, '.config'));
  fs.writeFileSync(path.join(home, '.config', 'user-dirs.dirs'), 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n');
  const launch = () =>
    _electron.launch({
      executablePath: process.env.BRISK_TRIAL_BIN,
      chromiumSandbox: true, // Playwright would otherwise add --no-sandbox
      args: [`--user-data-dir=${data}`, '--use-fake-device-for-media-stream', ...(process.env.ARGS ? process.env.ARGS.split(' ') : [])],
      env: { ...process.env, HOME: home, XDG_CONFIG_HOME: path.join(home, '.config'), BRISK_TRIAL_SECONDS: '10' },
    });
  let app = await launch();
  const out = [];
  app.process().stdout.on('data', (d) => out.push(String(d)));
  app.process().stderr.on('data', (d) => /measurement|Error:/.test(d) && out.push(String(d)));
  const find = (test) => until(async () => app.windows().find(test));

  // First run: the address form.
  const setup = await app.firstWindow();
  await setup.waitForSelector('#address');
  check(setup.url().endsWith('/setup.html'), 'first run shows the server form');
  const submit = async (value) => {
    await setup.fill('#address', value);
    await setup.click('button');
  };
  await submit('http://example.test');
  check(/https/.test((await until(async () => setup.textContent('#error'))) || ''), 'plain http to another computer is refused');

  // A certificate nobody trusts is not accepted.
  await submit(BADTLS);
  const certError = await until(async () => {
    const s = app.windows().find((w) => w.url().endsWith('/setup.html'));
    const t = s && (await s.textContent('#error'));
    return t && t.includes('CERT') ? t : null;
  });
  check(!!certError, 'an untrusted certificate is refused', certError);

  const form = await find((w) => w.url().endsWith('/setup.html'));
  await form.fill('#address', `${APP}/?s=not-a-real-secret`);
  await form.click('button');
  const page = await find((w) => w.url().startsWith(APP));
  check(!!page, 'the web app opens from the typed address');
  const config = fs.readFileSync(path.join(data, 'config.json'), 'utf8');
  check(config.includes(APP) && !config.includes('secret'), 'only the address is saved, not the ?s= part', config.replace(/\s+/g, ' '));

  const secret = await until(() => page.evaluate(() => Object.values(localStorage).includes('not-a-real-secret')));
  check(!!secret, 'a pasted ?s= link still reaches the page, which keeps it');

  const { sandboxed, renderers } = await app.evaluate(({ app }) => {
    const fs = process.getBuiltinModule('node:fs');
    const tabs = app.getAppMetrics().filter((m) => m.type === 'Tab');
    const read = (pid, f) => fs.readFileSync(`/proc/${pid}/${f}`, 'utf8');
    return {
      renderers: tabs.length,
      sandboxed: tabs.filter((m) => /^Seccomp:\s+2/m.test(read(m.pid, 'status')) && !read(m.pid, 'cmdline').includes('--no-sandbox')).length,
    };
  });
  check(renderers > 0 && sandboxed === renderers, 'every renderer runs in the sandbox', `${sandboxed} of ${renderers}`);

  const env = await page.evaluate(() => ({
    require: typeof require,
    process: typeof process,
    setup: typeof window.briskSetup,
    keyboardLock: typeof navigator.keyboard?.lock,
    secure: isSecureContext,
  }));
  check(env.require === 'undefined' && env.process === 'undefined' && env.setup === 'undefined', 'the page has no Node and no bridge to the shell', JSON.stringify(env));
  check(env.keyboardLock === 'function', 'navigator.keyboard.lock exists');

  const codecs = await page.evaluate(async () => {
    const r = {};
    for (const [n, codec] of [['H.264 high', 'avc1.640028'], ['HEVC main', 'hvc1.1.6.L123.B0']]) {
      for (const hardwareAcceleration of ['prefer-hardware', 'no-preference']) {
        r[`${n} ${hardwareAcceleration}`] = (await VideoDecoder.isConfigSupported({ codec, hardwareAcceleration })).supported;
      }
    }
    return r;
  });
  check(codecs['H.264 high no-preference'], 'VideoDecoder supports H.264');
  info('codec support', JSON.stringify(codecs));

  // The stream page: WebTransport, then real frames through WebCodecs to the canvas.
  await page.goto(`${APP}/stream/`);
  const video = await until(() => page.evaluate(() => {
    const c = document.querySelector('canvas#video');
    return c && c.width === 1920 ? `${c.width}x${c.height}` : null;
  }));
  check(!!video, 'WebTransport connects and video decodes onto the page', video || 'no 1920 wide canvas');
  await sleep(1000);

  // Fullscreen through Brisk's own button, then pointer and keyboard lock.
  // The top bar shows when the mouse reaches the top edge.
  await page.mouse.move(960, 300);
  await page.mouse.move(960, 2, { steps: 8 });
  await sleep(700);
  await page.getByRole('button', { name: 'Stats', exact: true }).click(); // the report records it
  const button = page.getByRole('button', { name: 'Fullscreen', exact: true });
  await button.click().catch(async (e) => info('fullscreen button', e.message.split('\n')[0]));
  const full = await until(() => page.evaluate(() => !!document.fullscreenElement), 5000);
  check(!!full, "Brisk's fullscreen button goes fullscreen");
  await sleep(1000);
  const toasts = await page.evaluate(() => document.body.innerText);
  check(toasts.includes('Fullscreen: Esc goes to the game'), "Brisk's keyboard lock succeeds in fullscreen");
  const menuVisible = await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isMenuBarVisible());
  const size = await page.evaluate(() => `${innerWidth}x${innerHeight} of ${screen.width}x${screen.height}`);
  info('fullscreen size', `${size}, menu bar visible ${menuVisible}`);
  await page.mouse.click(400, 300);
  const pointer = await until(() => page.evaluate(() => !!document.pointerLockElement), 4000);
  if (process.env.KEYS === 'wtype') info('SKIPPED pointer lock', 'this compositor has no pointer device');
  else check(!!pointer, 'pointer lock works on the video');

  if (KEYS) {
    await page.evaluate(() => {
      window.escs = 0;
      addEventListener('keydown', (e) => e.code === 'Escape' && window.escs++, true);
    });
    type('tapEsc');
    await sleep(800);
    const tap = await page.evaluate(() => ({ full: !!document.fullscreenElement, escs: window.escs }));
    check(tap.full && tap.escs > 0, 'a tap on Esc reaches the page and stays fullscreen', JSON.stringify(tap));
  }

  // The measurement, started while the page holds the keyboard.
  if (KEYS?.shortcut) type('shortcut');
  else await app.evaluate(({ Menu }) => Menu.getApplicationMenu().items[0].submenu.items[0].click());
  const downloads = path.join(home, 'Downloads');
  const report = await until(async () => {
    const f = fs.readdirSync(downloads).find((n) => n.startsWith('brisk-measure-electron-'));
    return f && fs.readFileSync(path.join(downloads, f), 'utf8');
  }, 40000);
  check(!!report, KEYS?.shortcut ? 'the shortcut records a report' : 'the menu item records a report');
  if (report) {
    check(!/127\.0\.0\.1|18480|not-a-real-secret/.test(report), 'the report names no server or secret');
    check(/frames: [1-9]\d* sent to the decoder/.test(report), 'the report has page numbers');
    check(/video decoder used: \w+Decoder/.test(report), 'the report names the video decoder');
    check(/Brisk Stats card: Connection.*Delay/.test(report), "the report has Brisk's Stats card");
    console.log(`----- report -----\n${report}------------------`);
  }
  if (KEYS) {
    type('holdEsc');
    const out = await until(() => page.evaluate(() => !document.fullscreenElement), 3000);
    check(!!out, 'holding Esc leaves fullscreen');
  }
  await page.evaluate(() => document.exitFullscreen().catch(() => {}));
  await page.keyboard.press('Control+Alt+KeyS'); // Brisk's screenshot shortcut
  const png = await until(async () => fs.readdirSync(downloads).find((f) => f.endsWith('.png')), 8000);
  check(!!png, 'a screenshot is saved to Downloads without a dialog', png);

  // Permissions: what Brisk uses, and nothing else.
  const perms = await page.evaluate(async () => {
    const r = {};
    r.clipboard = await navigator.clipboard.writeText('brisk-trial').then(() => navigator.clipboard.readText()).catch((e) => e.name);
    r.queries = (await Promise.all(['camera', 'microphone'].map((name) => navigator.permissions.query({ name })))).map((p) => p.state).join(' ');
    r.camera = await navigator.mediaDevices.getUserMedia({ video: true }).then(() => 'granted', (e) => e.name);
    r.mic = await navigator.mediaDevices.getUserMedia({ audio: true }).then((s) => (s.getTracks().forEach((t) => t.stop()), 'granted'), (e) => e.name);
    r.location = await new Promise((done) => navigator.geolocation.getCurrentPosition(() => done('granted'), (e) => done(`code ${e.code}`), { timeout: 3000 }));
    r.notifications = await Notification.requestPermission();
    r.sound = await new Promise((done) => {
      const c = new AudioContext();
      setTimeout(() => done(c.state), 500);
    });
    r.wake = await navigator.wakeLock.request('screen').then(() => 'granted', (e) => e.name);
    r.gamepad = typeof navigator.getGamepads;
    localStorage.setItem('brisk-trial-e2e', 'kept');
    return r;
  });
  check(perms.clipboard === 'brisk-trial', 'clipboard write and read work', perms.clipboard);
  check(perms.camera === 'NotAllowedError', 'a (fake) camera is refused', perms.camera);
  check(perms.mic === 'granted', 'the (fake) microphone is allowed', perms.mic);
  info('permissions.query camera, microphone', perms.queries);
  check(perms.location === 'code 1', 'location is refused', perms.location);
  check(perms.notifications !== 'granted', 'notifications are refused', perms.notifications);
  info('sound, wake lock, gamepad', `${perms.sound}, ${perms.wake}, ${perms.gamepad}`);

  // A second window, the way the DS pop-out branch opens it (blank, then drawn into), and a Brisk page.
  const before = app.windows().length;
  const blank = await page.evaluate(() => {
    const w = window.open('', 'brisk-ds-screen', 'popup,width=400,height=300');
    if (!w) return 'blocked';
    const c = w.document.createElement('canvas');
    w.document.body.append(c);
    c.getContext('2d').drawImage(document.querySelector('canvas#video'), 0, 0, 300, 150);
    w.document.title = 'Top screen';
    window.pop = w;
    return `${w.innerWidth}x${w.innerHeight}`;
  });
  await until(async () => app.windows().length > before, 5000);
  check(app.windows().length === before + 1, 'a blank pop-out window opens and can be drawn into', blank);
  const popClipboard = await page.evaluate(() => window.pop.navigator.keyboard.lock ? 'has keyboard.lock' : 'none');
  info('pop-out', popClipboard);
  await page.evaluate(() => window.pop.close());
  await page.evaluate(() => void window.open('/settings/', 'own', 'popup,width=500,height=400'));
  const own = await find((w) => w.url().startsWith(`${APP}/settings`));
  check(!!own, "window.open of a Brisk page opens a second window");
  await own?.close();

  // Brisk's own DS pop-out, on the stream page.
  await page.goto(`${APP}/stream/`);
  await until(() => page.evaluate(() => document.querySelector('canvas#video')?.width === 1920));
  await page.mouse.move(960, 300);
  await page.mouse.move(960, 2, { steps: 8 });
  await sleep(700);
  await page.getByRole('button', { name: 'Pop out a DS screen', exact: true }).click();
  const ds = await find((w) => w.url() === 'about:blank');
  const drawn = ds && (await until(() => ds.evaluate(() => {
    const c = document.querySelector('canvas');
    const lit = c?.width && c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 !== 3 && v > 40);
    return lit ? `${document.title}, ${c.width}x${c.height}` : null;
  })));
  check(!!drawn, "Brisk's DS pop-out opens and shows the stream", drawn);
  const bars = await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().map((w) => w.getTitle().includes('screen') && w.isMenuBarVisible()));
  info('pop-out windows with a menu bar', bars.filter(Boolean).length);
  await page.mouse.move(960, 300);
  await page.mouse.move(960, 2, { steps: 8 });
  await sleep(700);
  await page.getByRole('button', { name: 'Put the DS screen back', exact: true }).click();
  const closed = await until(async () => app.windows().length === 1);
  check(!!closed, 'and closes again from the main window');

  // Links to other sites go to the normal browser (stubbed here), https only.
  await app.evaluate(({ shell }) => {
    globalThis.opened = [];
    shell.openExternal = async (u) => void globalThis.opened.push(u);
  });
  await page.evaluate(() => {
    window.open('https://news.example.test/1');
    window.open('file:///etc/hostname');
  });
  await sleep(1000);
  const external = await app.evaluate(() => globalThis.opened);
  check(JSON.stringify(external) === '["https://news.example.test/1"]', 'only https links are handed to the system browser', JSON.stringify(external));

  // Another origin: no navigation, no window.
  const count = app.windows().length;
  const opened = await page.evaluate((u) => (window.open(u) ? 'opened' : 'refused'), `${OTHER}/`);
  await sleep(1000);
  check(opened === 'refused' && app.windows().length === count, 'window.open to another origin is refused', opened);
  await page.evaluate((u) => void (location.href = u), `${OTHER}/`);
  await sleep(1500);
  check(page.url().startsWith(APP), 'navigation to another origin is refused', page.url());
  await page.evaluate((u) => {
    const f = document.createElement('iframe');
    f.src = u;
    document.body.append(f);
  }, `${OTHER}/`);
  await sleep(1500);
  check(!page.frames().some((f) => f.url().startsWith(OTHER)), 'a frame from another origin is refused');
  await app.close();

  // Second run: straight to the server, with the page's saved settings.
  app = await launch();
  const again = await until(async () => app.windows().find((w) => w.url().startsWith(APP)));
  check(!!again, 'the second run opens the saved server without asking');
  const kept = again && (await again.evaluate(() => localStorage.getItem('brisk-trial-e2e')));
  check(kept === 'kept', "the page's saved settings survive a restart");

  // Change server: an unreachable one comes back to the form, a good one opens again.
  const change = async (address) => {
    await app.evaluate(({ Menu }) => Menu.getApplicationMenu().items[0].submenu.items[2].click());
    const f = await find((w) => w.url().endsWith('/setup.html'));
    await f.fill('#address', address);
    await f.click('button');
  };
  await change('http://127.0.0.1:1');
  const unreachable = await until(async () => {
    const s = app.windows().find((w) => w.url().endsWith('/setup.html'));
    const t = s && (await s.textContent('#error'));
    return t && t.includes('Could not open') ? t : null;
  });
  check(!!unreachable, 'an unreachable server comes back to the form', unreachable);
  const retry = await find((w) => w.url().endsWith('/setup.html'));
  await retry.fill('#address', APP);
  await retry.click('button');
  const back = await until(async () => app.windows().length === 1 && app.windows()[0].url().startsWith(APP));
  check(!!back, 'Change server opens the new address in one window');
  await app.close();

  info('shell log', out.join('').trim().replace(/\n/g, ' | ').slice(0, 600));
  fs.rmSync(home, { recursive: true, force: true });
  console.log(failed ? `${failed} FAILED` : 'all passed');
  process.exit(failed ? 1 : 0);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
