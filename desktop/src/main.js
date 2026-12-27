// A thin shell around the Brisk web app, for a trial against Chrome. The page comes from the server;
// nothing of web/ is copied here.
'use strict';
const { app, BrowserWindow, Menu, ipcMain, session, shell } = require('electron');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { parseServer, sameOrigin, PERMISSIONS } = require('./origin');
const { briskProbe, briskNote, briskPageLines } = require('./probe');
const sampler = require('./sampler');
const { n, session: desktopSession, systemLines, scrub, stamp } = require('./report');

const SETUP = path.join(__dirname, 'setup.html');
const SETUP_URL = pathToFileURL(SETUP).href;
const SECONDS = Number(process.env.BRISK_TRIAL_SECONDS) || 60; // shorter only in tests

app.setName('brisk-trial');
app.enableSandbox();

let origin = null; // the one server this shell talks to
let win = null; // the Brisk window
let setupWin = null;
let setupError = '';

const configFile = () => path.join(app.getPath('userData'), 'config.json');

function loadOrigin() {
  try {
    return parseServer(JSON.parse(fs.readFileSync(configFile(), 'utf8')).server).origin;
  } catch {
    return null;
  }
}

function saveOrigin(server) {
  fs.mkdirSync(app.getPath('userData'), { recursive: true });
  fs.writeFileSync(configFile(), JSON.stringify({ server }, null, 2), { mode: 0o600 });
}

/** The security origin of what a window shows; an about:blank popup has its opener's. */
const originOf = (contents) => {
  try {
    return contents.mainFrame.origin;
  } catch {
    return null;
  }
};

function allowed(contents, permission, url, details) {
  if (!origin || !PERMISSIONS.has(permission)) return false;
  const ours = sameOrigin(url, origin) || ((!url || url === 'about:blank') && !!contents && originOf(contents) === origin);
  if (!ours || details.isMainFrame === false) return false;
  if (permission !== 'media') return true;
  const types = details.mediaTypes ?? (details.mediaType ? [details.mediaType] : []);
  return types.length > 0 && types.every((t) => t === 'audio'); // the microphone, never a camera
}

function guardSession(ses) {
  ses.setPermissionRequestHandler((contents, permission, callback, details) => {
    const ok = allowed(contents, permission, details.requestingUrl, details);
    if (!ok) console.log(`refused permission: ${permission}`);
    callback(ok);
  });
  ses.setPermissionCheckHandler((contents, permission, requestingOrigin, details) => allowed(contents, permission, requestingOrigin, details));
  // Screenshots and replay clips go to Downloads without a dialog, as in Chrome.
  ses.on('will-download', (_event, item) => {
    const dir = app.getPath('downloads');
    const { name, ext } = path.parse(path.basename(item.getFilename()));
    let file = path.join(dir, `${name}${ext}`);
    for (let i = 1; fs.existsSync(file); i++) file = path.join(dir, `${name} (${i})${ext}`);
    item.setSavePath(file);
  });
}

/** Every window and frame: stay on the server, open new windows only for it. */
app.on('web-contents-created', (_event, contents) => {
  const stay = (event, url) => {
    if (sameOrigin(url, origin) || url === SETUP_URL) return;
    event.preventDefault();
    console.log('refused navigation to another address');
  };
  contents.on('will-frame-navigate', (event) => stay(event, event.url));
  contents.on('will-redirect', (event) => stay(event, event.url));
  contents.on('will-attach-webview', (event) => event.preventDefault());
  contents.setWindowOpenHandler(({ url }) => {
    const blank = (url === '' || url === 'about:blank') && originOf(contents) === origin;
    if (blank || sameOrigin(url, origin)) {
      return { action: 'allow', overrideBrowserWindowOptions: { backgroundColor: '#000000' } };
    }
    console.log('refused a window for another address');
    // Store, news and art credit links: the default browser shows them, this shell never does.
    if (url.startsWith('https://')) shell.openExternal(url);
    return { action: 'deny' };
  });
  contents.on('did-create-window', (child) => child.removeMenu()); // Chrome popups have none
  contents.on('before-input-event', (event, input) => {
    // Caught before the page. The key must be one Brisk does not lock (keylock.ts): under Keyboard
    // Lock, Chromium hands locked keys (all the letters) straight to the page.
    if (input.type === 'keyDown' && input.control && input.alt && input.shift && input.code === 'Period') {
      event.preventDefault();
      if (!input.isAutoRepeat) measure();
    }
  });
});

function showSetup(error = '') {
  setupError = error;
  if (setupWin) return void setupWin.loadFile(SETUP);
  setupWin = new BrowserWindow({
    width: 560,
    height: 380,
    backgroundColor: '#121419',
    webPreferences: { preload: path.join(__dirname, 'setup-preload.js'), sandbox: true, contextIsolation: true, nodeIntegration: false },
  });
  setupWin.removeMenu();
  setupWin.on('closed', () => (setupWin = null));
  setupWin.loadFile(SETUP);
}

function openBrisk(url) {
  const old = win;
  const w = new BrowserWindow({
    width: 1280,
    height: 800,
    backgroundColor: '#121419',
    title: 'Brisk trial',
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  });
  win = w;
  old?.destroy();
  w.on('closed', () => {
    if (win === w) win = null;
  });
  w.webContents.on('did-fail-load', (_e, code, description, _url, mainFrame) => {
    if (!mainFrame || code === -3) return; // -3: replaced by another load
    showSetup(`Could not open the server (${description}). Check the address and that Tailscale is on.`);
    w.destroy();
  });
  w.loadURL(url).catch(() => {}); // did-fail-load says why
}

const fromSetup = (event) => event.senderFrame?.url === SETUP_URL;
ipcMain.handle('setup:state', (event) => (fromSetup(event) ? { server: origin ?? '', error: setupError } : null));
ipcMain.handle('setup:save', (event, address) => {
  if (!fromSetup(event)) return 'refused';
  let parsed;
  try {
    parsed = parseServer(address);
  } catch (e) {
    return e.message;
  }
  origin = parsed.origin;
  saveOrigin(origin);
  openBrisk(parsed.url);
  setupWin?.close();
  return '';
});

/** hostd's decoder choice as Chromium records it (what DevTools' Media panel shows). */
async function decoderNames(contents) {
  const players = new Map();
  const onMessage = (_e, method, params) => {
    if (method !== 'Media.playerPropertiesChanged') return;
    const p = players.get(params.playerId) ?? {};
    for (const { name, value } of params.properties) p[name] = value;
    players.set(params.playerId, p);
  };
  try {
    contents.debugger.attach('1.3');
    contents.debugger.on('message', onMessage);
    await contents.debugger.sendCommand('Media.enable');
    await new Promise((r) => setTimeout(r, 500));
  } catch (e) {
    return `not readable (${e.message}; close the developer tools)`;
  } finally {
    contents.debugger.removeListener('message', onMessage);
    if (contents.debugger.isAttached()) contents.debugger.detach();
  }
  const names = [...players.values()]
    .filter((p) => p.kVideoDecoderName)
    .map((p) => `${p.kVideoDecoderName} (hardware: ${p.kIsPlatformVideoDecoder ?? 'unknown'})`);
  return names.length ? [...new Set(names)].join(', ') : 'no video decoder recorded';
}

const note = (contents, text, ms) => contents.executeJavaScript(`(${briskNote})(${JSON.stringify(text)}, ${ms})`).catch(() => {});

let measuring = false;
async function measure() {
  if (measuring || !win) return;
  measuring = true;
  const contents = win.webContents;
  try {
    note(contents, `Measuring ${SECONDS} s. Keep playing.`, 2000);
    const decoder = await decoderNames(contents);
    await new Promise((r) => setTimeout(r, 2500)); // the note is gone before anything is counted

    app.getAppMetrics(); // starts the CPU counters: the next call covers everything in between
    const machine = sampler.measure(SECONDS * 1000, () => [process.pid]);
    const page = contents.executeJavaScript(`(${briskProbe})(${SECONDS * 1000})`, true).catch((e) => ({ error: e.message }));
    const [s, p] = await Promise.all([machine, page]);
    const metrics = app.getAppMetrics();

    const gpu = await app.getGPUInfo('complete').catch(() => null);
    const device = gpu?.gpuDevice?.find((d) => d.active) ?? gpu?.gpuDevice?.[0];
    const hex = (v) => `0x${(v ?? 0).toString(16).padStart(4, '0')}`;
    const ozone = s.flags.find((f) => f.startsWith('--ozone-platform='))?.split('=')[1];
    const lines = [
      'Brisk measurement: Electron trial',
      `  taken ${new Date().toISOString()}`,
      `  Electron ${process.versions.electron}, Chromium ${process.versions.chrome}`,
      `  ${desktopSession()}; the app draws through: ${ozone ?? 'unknown'}`,
      '',
      'Graphics',
      `  GPU ${hex(device?.vendorId)}:${hex(device?.deviceId)} (PCI vendor:device)`,
      `  video decoder used: ${decoder}`,
      '  feature status:',
      ...Object.entries(app.getGPUFeatureStatus()).map(([k, v]) => `    ${k}: ${v}`),
      '',
      ...(p.error ? ['Page', `  not measured: ${p.error}`] : briskPageLines(p)),
      '',
      ...systemLines(s),
      '',
      'Electron app.getAppMetrics (CPU % of one thread, average; memory MB resident)',
      // Electron divides CPU by the thread count; multiplied back so 100 % means one thread.
      ...metrics.map((m) => {
        const kind = (m.name || m.serviceName || m.type).padEnd(28);
        return `  ${kind} ${n(m.cpu.percentCPUUsage * os.cpus().length).padStart(6)} %  ${n(m.memory.workingSetSize / 1024, 0).padStart(6)} MB`;
      }),
      '',
    ];
    const file = path.join(app.getPath('downloads'), `brisk-measure-electron-${stamp()}.txt`);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, scrub(lines.join('\n'), origin));
    console.log(`measurement saved: ${file}`);
    if (!contents.isDestroyed()) note(contents, `Saved ${file.replace(os.homedir(), '~')}`, 8000);
  } catch (e) {
    console.error('measurement failed', e);
    if (!contents.isDestroyed()) note(contents, 'The measurement failed. See the terminal.', 6000);
  } finally {
    measuring = false;
  }
}

function menu() {
  return Menu.buildFromTemplate([
    {
      label: 'Brisk',
      submenu: [
        { label: 'Measure 60 s', accelerator: 'Ctrl+Alt+Shift+.', registerAccelerator: false, click: measure },
        { type: 'separator' },
        { label: 'Change server...', click: () => showSetup() },
        { role: 'quit', accelerator: 'Ctrl+Shift+Q' },
      ],
    },
    {
      label: 'View',
      submenu: [
        { role: 'reload' },
        { role: 'togglefullscreen' },
        { role: 'resetZoom' },
        { role: 'zoomIn' },
        { role: 'zoomOut' },
        { role: 'toggleDevTools' },
      ],
    },
  ]);
}

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', () => (win ?? setupWin)?.focus());
  app.on('window-all-closed', () => app.quit());
  app.whenReady().then(() => {
    Menu.setApplicationMenu(menu());
    guardSession(session.defaultSession);
    origin = loadOrigin();
    if (origin) openBrisk(`${origin}/`);
    else showSetup();
  });
}
