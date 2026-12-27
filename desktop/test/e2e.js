// Drives the packaged app against test/server.py. Needs a display (X11 or Wayland).
// BRISK_DESKTOP_BIN: the brisk-desktop binary. ARGS: extra Chromium switches, space separated.
// KEYS=wtype (Wayland) or xdotool (X11) types real keys, to test Esc and the keys under Keyboard
// Lock. wtype makes up its own keycodes, so only Esc (its first key) is the physical key there, and
// a headless compositor has no pointer: the shortcuts and pointer lock are tested with xdotool.
// Window sizes are checked, so the window manager must let windows float (in sway:
// for_window [app_id="brisk-desktop"] floating enable), and X11 must be at 96 DPI.
// For real keys, a pointer and keyboard focus on Wayland, run sway nested in an X server
// (WLR_BACKENDS=x11) with KEYS=xdotool and KEYS_DISPLAY set to that X server.
// SWAYMSG (the swaymsg binary, with SWAYSOCK) adds the checks that the screen stays awake; they need
// that nested set-up, since only a focused window can ask.
'use strict';
const fs = require('node:fs');
const http = require('node:http');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawn } = require('node:child_process');
const { _electron } = require('../../web/node_modules/playwright-core');

const KEYS = {
  wtype: {
    tapEsc: ['-k', 'Escape'],
    holdEsc: ['-P', 'Escape', '-s', '3000', '-p', 'Escape'],
  },
  xdotool: {
    shortcut: ['key', 'ctrl+alt+shift+period'],
    reload: ['key', 'ctrl+r'],
    zoom: ['key', 'ctrl+equal'],
    tapEsc: ['key', 'Escape'],
    holdEsc: ['keydown', 'Escape', 'sleep', '3', 'keyup', 'Escape'],
  },
}[process.env.KEYS];
// wtype adds a new virtual keyboard each time: give the app a moment to notice it before typing.
const lead = process.env.KEYS === 'wtype' ? ['-s', '700'] : [];
const keysEnv = process.env.KEYS_DISPLAY ? { ...process.env, DISPLAY: process.env.KEYS_DISPLAY } : process.env;
const type = (what) => execFileSync(process.env.KEYS, [...lead, ...KEYS[what]], { stdio: 'inherit', env: keysEnv });

const APP = 'http://127.0.0.1:18480';
const OTHER = 'http://127.0.0.1:18481';
const BADTLS = 'https://127.0.0.1:18482';
const FLAKY = 'http://127.0.0.1:18485'; // served by this test, to be down and up again
const STALL = 'http://127.0.0.1:18486'; // accepts and never answers
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (ok, name, detail = '') => {
  if (!ok) failed++;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? `  [${detail}]` : ''}`);
};
const info = (name, detail) => console.log(`INFO  ${name}  [${detail}]`);

/** Sway only: does any window hold an idle inhibitor? */
const awake = () => /"inhibit_idle": true/.test(execFileSync(process.env.SWAYMSG, ['-t', 'get_tree'], { encoding: 'utf8' }));

async function until(fn, ms = 15000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await Promise.resolve()
      .then(fn)
      .catch(() => null);
    if (v || Date.now() > end) return v;
    await sleep(200);
  }
}

/**
 * A crashed page. The app runs on its own here, because the test driver cannot follow a page
 * through a crash; the server sees whether the app comes back to it.
 */
async function crash() {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'brisk-desktop-crash-'));
  let visits = 0;
  const server = http.createServer((q, res) => {
    if (q.headers['sec-fetch-mode'] === 'navigate') visits++;
    res.writeHead(200, { 'content-type': 'text/html' }).end('<title>Brisk</title>');
  });
  await new Promise((r) => server.listen(18487, '127.0.0.1', r));
  fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({ server: 'http://127.0.0.1:18487' }));
  const extra = process.env.ARGS ? process.env.ARGS.split(' ') : [];
  const app = spawn(process.env.BRISK_DESKTOP_BIN, [`--user-data-dir=${data}`, ...extra], { detached: true, stdio: 'ignore' });
  /** The renderer among the processes in the app's group. */
  const renderer = () =>
    fs.readdirSync('/proc').find((pid) => {
      try {
        const group = fs.readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1].split(' ')[2];
        return group === String(app.pid) && fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').includes('--type=renderer');
      } catch {
        return false;
      }
    });
  const loaded = await until(() => visits === 1 && renderer());
  await sleep(1000);
  if (loaded) process.kill(Number(renderer()), 'SIGKILL');
  check(!!loaded && !!(await until(() => visits === 2, 10000)), 'after a page crash the app comes back to the server by itself');
  process.kill(-app.pid, 'SIGKILL');
  server.closeAllConnections();
  server.close();
  await sleep(500);
  fs.rmSync(data, { recursive: true, force: true });
}

async function main() {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'brisk-desktop-e2e-'));
  const data = path.join(home, 'data');
  const downloads = path.join(home, 'Downloads');
  fs.mkdirSync(downloads);
  fs.mkdirSync(path.join(home, '.config'));
  fs.writeFileSync(path.join(home, '.config', 'user-dirs.dirs'), 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n');
  const args = [`--user-data-dir=${data}`, '--use-fake-device-for-media-stream', ...(process.env.ARGS ? process.env.ARGS.split(' ') : [])];
  const env = { ...process.env, HOME: home, XDG_CONFIG_HOME: path.join(home, '.config'), BRISK_DESKTOP_SECONDS: '10', BRISK_DESKTOP_PATIENCE_MS: '3000' };
  const out = [];
  let app;
  let page; // the Brisk window
  const launch = async () => {
    // chromiumSandbox: Playwright would otherwise add --no-sandbox.
    app = await _electron.launch({ executablePath: process.env.BRISK_DESKTOP_BIN, chromiumSandbox: true, args, env });
    app.process().stdout.on('data', (d) => out.push(String(d)));
    app.process().stderr.on('data', (d) => /measurement|Error:/.test(d) && out.push(String(d)));
    page = await app.firstWindow();
    // Native menus cannot be clicked from here: keep the last one shown instead.
    await app.evaluate(({ Menu }) => {
      Menu.prototype.popup = function () {
        globalThis.lastMenu = this;
      };
    });
  };
  const main1 = (fn, arg) => app.evaluate(fn, arg);
  const onShell = (mode) => until(() => page.url().includes('/shell.html') && page.url().includes(`mode=${mode}`));
  const onApp = (base = APP) => until(() => page.url().startsWith(base));
  const reason = () => page.textContent('#reason');
  const submit = async (value) => {
    await page.fill('#address', value);
    await page.click('button');
  };
  /** Right-clicks and picks `labels` from the menu that came up. */
  const menu = async (...labels) => {
    await main1(() => (globalThis.lastMenu = null));
    await page.mouse.click(40, 300, { button: 'right' });
    await until(() => main1(() => !!globalThis.lastMenu), 3000);
    return main1((_, path) => {
      let items = globalThis.lastMenu.items;
      let item;
      for (const label of path) {
        item = items.find((i) => i.label === label);
        if (!item) return `no item ${label} in ${items.map((i) => i.label).join(', ')}`;
        items = item.submenu?.items;
      }
      item.click();
      return 'clicked';
    }, labels);
  };
  const state = () =>
    main1(({ BrowserWindow }) => {
      const w = BrowserWindow.getAllWindows().find((x) => !x.webContents.getURL().startsWith('about:'));
      return { zoom: w.webContents.getZoomLevel(), size: w.getSize().join('x'), content: w.getContentSize().join('x'), full: w.isFullScreen(), bar: w.isMenuBarVisible(), title: w.getTitle() };
    });
  /** A key press as the window gets it, before the page. */
  const press = (keyCode, modifiers = ['control']) =>
    main1(
      ({ BrowserWindow }, k) => {
        const c = BrowserWindow.getAllWindows()[0].webContents;
        c.sendInputEvent({ type: 'keyDown', ...k });
        c.sendInputEvent({ type: 'keyUp', ...k });
      },
      { keyCode, modifiers },
    ).then(() => sleep(600));
  const reloaded = async (keys) => {
    await page.evaluate(() => (window.marker = 1));
    await keys();
    await sleep(800);
    return (await until(() => page.evaluate(() => (document.readyState === 'complete' ? { gone: window.marker !== 1 } : null)))).gone;
  };

  // ---- First run: the address form ----
  await launch();
  // Nested: the X pointer must be over the compositor's window for it to get keys.
  if (process.env.KEYS_DISPLAY) execFileSync('xdotool', ['mousemove', '960', '540'], { env: keysEnv });
  check(!!(await onShell('setup')), 'first run shows the server form');
  await submit('http://example.test');
  check(/https/.test((await until(async () => /https/.test(await page.textContent('#error')) && page.textContent('#error'))) || ''), 'plain http to another computer is refused');

  // A certificate nobody trusts is not accepted.
  await submit(BADTLS);
  await onShell('offline');
  const certError = await until(async () => /CERT/.test(await reason()) && reason());
  check(!!certError, 'an untrusted certificate is refused', certError);
  await page.click('text=Change server');
  check(!!(await onShell('setup')), '"Change server" on the offline page opens the form');

  await submit(`${APP}/?s=not-a-real-secret`);
  check(!!(await onApp()), 'the web app opens from the typed address');
  const config = fs.readFileSync(path.join(data, 'config.json'), 'utf8');
  check(config.includes(APP) && !config.includes('secret'), 'only the address is saved, not the ?s= part', config.replace(/\s+/g, ' '));
  check(!!(await until(() => page.evaluate(() => Object.values(localStorage).includes('not-a-real-secret')))), 'a pasted ?s= link still reaches the page, which keeps it');

  const sandbox = await main1(({ app, BrowserWindow }) => {
    const fs = process.getBuiltinModule('node:fs');
    const tabs = app.getAppMetrics().filter((m) => m.type === 'Tab');
    const read = (pid, f) => fs.readFileSync(`/proc/${pid}/${f}`, 'utf8');
    const prefs = BrowserWindow.getAllWindows()[0].webContents.getLastWebPreferences();
    return {
      renderers: tabs.length,
      sandboxed: tabs.filter((m) => /^Seccomp:\s+2/m.test(read(m.pid, 'status')) && !read(m.pid, 'cmdline').includes('--no-sandbox')).length,
      preload: prefs.preload ?? null,
      isolation: prefs.contextIsolation,
      node: prefs.nodeIntegration,
    };
  });
  check(sandbox.renderers > 0 && sandbox.sandboxed === sandbox.renderers, 'every renderer runs in the sandbox', `${sandbox.sandboxed} of ${sandbox.renderers}`);
  check(!sandbox.preload && sandbox.isolation && !sandbox.node, 'the window has no preload, is context isolated and has no Node', JSON.stringify(sandbox));
  const globals = await page.evaluate(() => `${typeof require} ${typeof process} ${typeof module}`);
  check(globals === 'undefined undefined undefined', 'the page has no Node', globals);

  // ---- No menu bar; the right-click menu and the keys instead ----
  const s0 = await state();
  check((await main1(({ Menu }) => Menu.getApplicationMenu())) === null && !s0.bar && s0.size === s0.content, 'there is no menu bar', JSON.stringify(s0));
  check(s0.title.includes('Brisk') || !!s0.title, 'the window has a title', s0.title);
  await press('=');
  check((await state()).zoom === 0.5, 'Ctrl+= zooms in');
  await press('0');
  check((await state()).zoom === 0, 'Ctrl+0 is actual size');
  check(await reloaded(() => press('R')), 'Ctrl+R reloads outside a game');
  check((await menu('Zoom', 'Zoom in')) === 'clicked' && (await until(async () => (await state()).zoom === 0.5, 3000)), 'right-click opens the menu, and it works');
  await menu('Zoom', 'Actual size');

  // ---- The stream page ----
  await page.goto(`${APP}/stream/`);
  const video = await until(() =>
    page.evaluate(() => {
      const c = document.querySelector('canvas#video');
      return c && c.width === 1920 ? `${c.width}x${c.height}` : null;
    }),
  );
  check(!!video, 'WebTransport connects and video decodes onto the page', video || 'no 1920 wide canvas');
  await sleep(1000);
  if (process.env.SWAYMSG) check(!!(await until(awake, 5000)), 'the compositor is asked to stay awake while a game plays');
  await press('=');
  await press('0', []);
  check((await state()).zoom === 0, 'Ctrl+= does not zoom on the game page');
  check(!(await reloaded(() => press('R'))) && !(await reloaded(() => press('F5', []))), 'Ctrl+R and F5 do not reload on the game page');

  const topBar = async () => {
    await page.mouse.move(960, 300);
    await page.mouse.move(960, 2, { steps: 8 });
    await sleep(700);
  };
  await topBar();
  await page.getByRole('button', { name: 'Stats', exact: true }).click(); // the report records it

  // The measurement: by its shortcut where real keys can be typed, else from the menu.
  if (KEYS?.shortcut) type('shortcut');
  else check((await menu('Help and diagnostics', 'Measure 60 s')) === 'clicked', 'Measure 60 s is under Help and diagnostics');

  await topBar();
  await page
    .getByRole('button', { name: 'Fullscreen', exact: true })
    .click()
    .catch((e) => info('fullscreen button', e.message.split('\n')[0]));
  check(!!(await until(() => page.evaluate(() => !!document.fullscreenElement), 5000)), "Brisk's fullscreen button goes fullscreen");
  await sleep(1000);
  check((await page.evaluate(() => document.body.innerText)).includes('Fullscreen: Esc goes to the game'), "Brisk's keyboard lock succeeds in fullscreen");
  info('fullscreen size', await page.evaluate(() => `${innerWidth}x${innerHeight} of ${screen.width}x${screen.height}`));
  await page.mouse.click(400, 300);
  const pointer = await until(() => page.evaluate(() => !!document.pointerLockElement), 4000);
  if (process.env.KEYS === 'wtype') info('SKIPPED pointer lock', 'this compositor has no pointer device');
  else check(!!pointer, 'pointer lock works on the video');

  if (KEYS) {
    await page.evaluate(() => {
      window.seen = [];
      addEventListener('keydown', (e) => window.seen.push(`${e.ctrlKey ? 'Ctrl+' : ''}${e.code}`), true);
    });
    type('tapEsc');
    await sleep(800);
    const tap = await page.evaluate(() => ({ full: !!document.fullscreenElement, seen: window.seen }));
    check(tap.full && tap.seen.includes('Escape'), 'a tap on Esc reaches the page and stays fullscreen', JSON.stringify(tap));
  }
  if (KEYS?.reload) {
    const kept = !(await reloaded(async () => {
      type('reload');
      type('zoom');
    }));
    const got = await page.evaluate(() => window.seen.join(' '));
    check(kept && got.includes('Ctrl+KeyR') && got.includes('Ctrl+Equal') && (await state()).zoom === 0, 'in fullscreen Ctrl+R and Ctrl+= go to the game', got);
    type('shortcut');
    await sleep(800);
    info('the measure shortcut in fullscreen goes to', (await page.evaluate(() => window.seen.some((k) => k.endsWith('Period')))) ? 'the game' : 'the app');
  }

  const report = await until(() => {
    const f = fs.readdirSync(downloads).find((n) => n.startsWith('brisk-measure-'));
    return f && fs.readFileSync(path.join(downloads, f), 'utf8');
  }, 40000);
  check(!!report, KEYS?.shortcut ? 'the shortcut records a report' : 'the menu item records a report');
  if (report) {
    check(!/127\.0\.0\.1|18480|not-a-real-secret/.test(report), 'the report names no server or secret');
    check(/frames: [1-9]\d* sent to the decoder/.test(report), 'the report has page numbers');
    check(/video decoder used: \w+Decoder/.test(report), 'the report names the video decoder', report.match(/video decoder used: .*/)?.[0]);
    check(/Brisk Stats card: Connection.*Delay/.test(report), "the report has Brisk's Stats card");
    if (process.env.REPORT) console.log(`----- report -----\n${report}------------------`);
  }
  if (KEYS) {
    type('holdEsc');
    check(!!(await until(() => page.evaluate(() => !document.fullscreenElement), 3000)), 'holding Esc leaves fullscreen');
  }
  await page.evaluate(() => document.exitFullscreen().catch(() => {}));
  await sleep(500);
  const s1 = await state();
  check(!s1.full && !s1.bar && s1.size === s1.content, 'leaving fullscreen brings no menu bar back', JSON.stringify(s1));
  await page.keyboard.press('Control+Alt+KeyS'); // Brisk's screenshot shortcut
  const png = await until(() => fs.readdirSync(downloads).find((f) => f.endsWith('.png')), 8000);
  check(!!png, 'a screenshot is saved to Downloads without a dialog', png);

  // ---- Permissions: what Brisk uses, and nothing else ----
  const perms = await page.evaluate(async () => {
    const r = {};
    r.clipboard = await navigator.clipboard
      .writeText('brisk-desktop')
      .then(() => navigator.clipboard.readText())
      .catch((e) => e.name);
    r.camera = await navigator.mediaDevices.getUserMedia({ video: true }).then(
      () => 'granted',
      (e) => e.name,
    );
    r.mic = await navigator.mediaDevices.getUserMedia({ audio: true }).then(
      (s) => (s.getTracks().forEach((t) => t.stop()), 'granted'),
      (e) => e.name,
    );
    r.location = await new Promise((done) => navigator.geolocation.getCurrentPosition(() => done('granted'), (e) => done(`code ${e.code}`), { timeout: 3000 }));
    r.notifications = await Notification.requestPermission();
    r.wake = await navigator.wakeLock.request('screen').then(
      () => 'granted',
      (e) => e.name,
    );
    localStorage.setItem('brisk-desktop-e2e', 'kept');
    return r;
  });
  check(perms.clipboard === 'brisk-desktop', 'clipboard write and read work', perms.clipboard);
  check(perms.camera === 'NotAllowedError', 'a (fake) camera is refused', perms.camera);
  check(perms.mic === 'granted', 'the (fake) microphone is allowed', perms.mic);
  check(perms.location === 'code 1', 'location is refused', perms.location);
  check(perms.notifications !== 'granted', 'notifications are refused', perms.notifications);
  check(perms.wake === 'granted', 'the page may keep the screen awake', perms.wake);

  // ---- Brisk's own DS pop-out ----
  await page.goto(`${APP}/stream/`);
  await until(() => page.evaluate(() => document.querySelector('canvas#video')?.width === 1920));
  const popOut = async () => {
    await topBar();
    await page.getByRole('button', { name: 'Pop out a DS screen', exact: true }).click();
    return until(() => app.windows().find((w) => w.url() === 'about:blank'));
  };
  const putBack = async () => {
    await topBar();
    await page.getByRole('button', { name: 'Put the DS screen back', exact: true }).click();
    return until(() => app.windows().length === 1);
  };
  const popState = () =>
    main1(({ BrowserWindow }) => {
      const w = BrowserWindow.getAllWindows().find((x) => x.webContents.getURL() === 'about:blank');
      return w && { size: w.getSize().join('x'), content: w.getContentSize().join('x'), bar: w.isMenuBarVisible(), title: w.getTitle() };
    });
  let ds = await popOut();
  const drawn =
    ds &&
    (await until(() =>
      ds.evaluate(() => {
        const c = document.querySelector('canvas');
        return c?.width && c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 !== 3 && v > 40);
      }),
    ));
  check(!!drawn, "Brisk's DS pop-out opens and shows the stream");
  await sleep(500);
  const first = await popState();
  check(/^Bottom screen · /.test(first.title) && !first.bar && first.size === first.content, 'it has a title and no menu bar', JSON.stringify(first));
  await main1(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()
      .find((x) => x.webContents.getURL() === 'about:blank')
      .setSize(640, 500),
  );
  await sleep(1000);
  const resized = await popState();
  check(!!(await putBack()), 'and closes again from the main window');
  ds = await popOut();
  await sleep(1500);
  const again = await popState();
  check(again?.size === resized.size, 'it opens again at the size it was left', `left ${resized.size}, opened ${again?.size}`);
  await putBack();

  // ---- Other addresses ----
  await main1(({ shell }) => {
    globalThis.opened = [];
    shell.openExternal = async (u) => void globalThis.opened.push(u);
  });
  await page.evaluate(() => {
    window.open('https://news.example.test/1');
    window.open('file:///etc/hostname');
  });
  await sleep(1000);
  const external = await main1(() => globalThis.opened);
  check(JSON.stringify(external) === '["https://news.example.test/1"]', 'only https links are handed to the system browser', JSON.stringify(external));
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
  await page.evaluate(() => void (location.href = 'file:///etc/hostname'));
  await sleep(800);
  check(page.url().startsWith(APP), 'the page cannot open a local file or the shell page', page.url());

  // ---- Closing the main window closes the pop-out and the app ----
  await page.goto(`${APP}/stream/`);
  await until(() => page.evaluate(() => document.querySelector('canvas#video')?.width === 1920));
  check(!!(await popOut()), 'the pop-out is open when the main window is closed');
  const gone = new Promise((r) => app.process().once('exit', () => r(true)));
  await main1(({ BrowserWindow }) =>
    setImmediate(() =>
      BrowserWindow.getAllWindows()
        .find((x) => x.webContents.getURL() !== 'about:blank')
        .close(),
    ),
  );
  check(!!(await Promise.race([gone, sleep(8000)])), 'closing the main window closes the pop-out and quits');

  // ---- What is kept across restarts ----
  await launch();
  check(!!(await onApp()), 'the next run opens the saved server without asking');
  check((await until(() => page.evaluate(() => localStorage.getItem('brisk-desktop-e2e')))) === 'kept', "the page's saved settings survive a restart");
  await main1(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setSize(1000, 700));
  await sleep(1500);
  const left = await state();
  await app.close();
  await launch();
  await onApp();
  await sleep(1000);
  const came = await state();
  check(came.size === left.size && !came.full, 'the window comes back at its size', `left ${left.size}, opened ${came.size}`);
  await press('F11', []);
  check(!!(await until(async () => (await state()).full, 4000)), 'F11 goes full screen');
  await sleep(1000);
  await app.close();
  await launch();
  await onApp();
  check(!!(await until(async () => (await state()).full, 5000)), 'and comes back full screen');
  await sleep(2000); // not while the compositor is still placing it
  await press('F11', []);
  await until(async () => (await state()).size === left.size, 6000);
  const windowed = await state();
  check(!windowed.full && windowed.size === left.size && !windowed.bar && windowed.size === windowed.content, 'F11 again returns to the same window', JSON.stringify(windowed));

  // ---- One instance; "Change server" from the launcher ----
  const second = spawn(process.env.BRISK_DESKTOP_BIN, [...args, '--change-server'], { env, stdio: 'ignore' });
  const exited = await Promise.race([new Promise((r) => second.once('exit', () => r(true))), sleep(8000)]);
  check(!!exited && !!(await onShell('setup')) && app.windows().length === 1, 'a second start hands over to the first and opens the form');

  // ---- "Can't reach Brisk" ----
  let status = 502;
  let server = null;
  const serve = () =>
    new Promise((r) => {
      server = http.createServer((_q, res) => res.writeHead(status, { 'content-type': 'text/html' }).end(`<title>Brisk</title><h1>up ${status}</h1>`));
      server.listen(18485, '127.0.0.1', r);
    });
  const stop = () =>
    new Promise((r) => {
      server.closeAllConnections();
      server.close(r);
    });
  await submit(FLAKY); // nothing listens yet
  await onShell('offline');
  check(/REFUSED/.test(await reason()), 'a server that is down shows "Can\'t reach Brisk"', await reason());
  await serve();
  await sleep(4500);
  check(page.url().includes('mode=offline'), 'it waits while the server answers with an error');
  status = 200;
  check(!!(await onApp(FLAKY)), 'and opens Brisk by itself once the server is back');
  status = 502;
  await press('R');
  await onShell('offline');
  check(/502/.test(await reason()), "a proxy's 502 shows it too", await reason());
  status = 200;
  await page.click('text=Try again');
  check(!!(await onApp(FLAKY)), '"Try again" opens Brisk');
  await stop();
  await press('R');
  await onShell('offline');
  check(/REFUSED/.test(await reason()), 'and so does a reload after the server stops', await reason());
  const held = [];
  const stall = net.createServer((s) => held.push(s));
  await new Promise((r) => stall.listen(18486, '127.0.0.1', r));
  await menu('Change server...');
  await onShell('setup');
  await submit(STALL);
  await onShell('offline');
  check(/did not answer/.test(await reason()), 'a server that never answers does not leave a blank window', await reason());
  held.forEach((s) => s.destroy());
  stall.close();
  await menu('Change server...');
  await onShell('setup');
  await submit(APP);
  check(!!(await onApp()), 'and the right address opens again');
  if (process.env.SWAYMSG) check(!!(await until(async () => !awake(), 5000)), 'and is not asked away from the game page');
  await app.close();
  await crash();

  info('shell log', out.join('').trim().replace(/\n/g, ' | ').slice(0, 900));
  fs.rmSync(home, { recursive: true, force: true });
  console.log(failed ? `${failed} FAILED` : 'all passed');
  process.exit(failed ? 1 : 0);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
