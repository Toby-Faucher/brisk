// Brisk's desktop app: a thin shell around the Brisk web app. The page comes from the server;
// nothing of web/ is copied here, and the page gets no bridge to the shell.
'use strict';
const { app, BrowserWindow, Menu, session, shell } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { parseServer, sameOrigin, PERMISSIONS, isPad } = require('./origin');
const { shortcut, isGamePage } = require('./keys');
const { measure } = require('./measure');

const SHELL = path.join(__dirname, 'shell.html');
const SHELL_URL = pathToFileURL(SHELL).href;
const ICON = path.join(__dirname, '..', 'icons', '192.png'); // used on X11; Wayland takes the .desktop file's
const PATIENCE = Number(process.env.BRISK_DESKTOP_PATIENCE_MS) || 10_000; // shorter only in tests
const RETRY = 3000;

app.setName('brisk-desktop'); // the settings folder, ~/.config/brisk-desktop; hostd owns ~/.config/brisk
app.enableSandbox();

let origin = null; // the one server this shell talks to
let win = null; // the Brisk window
let target = null; // the server page to open, or to retry
let patience = null; // gives up on a server that never answers
let retry = null; // the offline page asking again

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
  // The controller's extra buttons (WebHID): that one pad, for Brisk's own page. There is no list to pick from.
  ses.setDevicePermissionHandler(({ deviceType, origin: from, device }) => deviceType === 'hid' && sameOrigin(from, origin) && isPad(device));
  ses.on('select-hid-device', (event, { deviceList, frame }, callback) => {
    event.preventDefault();
    const pad = frame && !frame.parent && frame.origin === origin ? deviceList.find(isPad) : null;
    if (pad) callback(pad.deviceId);
    else callback();
  });
  // Screenshots and replay clips go to Downloads without a dialog, as in the browser.
  ses.on('will-download', (_event, item) => {
    const dir = app.getPath('downloads');
    const { name, ext } = path.parse(path.basename(item.getFilename()));
    let file = path.join(dir, `${name}${ext}`);
    for (let i = 1; fs.existsSync(file); i++) file = path.join(dir, `${name} (${i})${ext}`);
    item.setSavePath(file);
  });
}

function stopWaiting() {
  clearTimeout(patience);
  clearTimeout(retry);
  patience = retry = null;
}

/** The shell's own page in the Brisk window. */
function showShell(query) {
  stopWaiting();
  win.loadFile(SHELL, { query }).catch(() => {});
}

const showSetup = (error = '') => showShell({ mode: 'setup', server: origin ?? '', error });

/** A server page. If it cannot be had, did-fail-load and friends put up the offline page. */
function load(url) {
  stopWaiting();
  target = url;
  win.loadURL(url).catch(() => {});
}

async function answers(url) {
  try {
    return (await session.defaultSession.fetch(url, { cache: 'no-store', signal: AbortSignal.timeout(PATIENCE) })).status < 500;
  } catch {
    return false;
  }
}

/** "Can't reach Brisk", asking the server again until it answers. */
function showOffline(reason) {
  showShell({ mode: 'offline', server: origin, reason });
  const ask = () => {
    const mine = (retry = setTimeout(async () => {
      const ok = await answers(`${origin}/`);
      if (retry !== mine) return; // something else was opened meanwhile
      if (ok) load(target);
      else ask();
    }, RETRY));
  };
  ask();
}

/** The form and links of the shell page. */
function shellAction(q) {
  if (q.get('do') === 'retry') load(target);
  else if (q.get('do') === 'change') showSetup();
  else if (q.get('do') === 'open') {
    let parsed;
    try {
      parsed = parseServer(q.get('address'));
    } catch (e) {
      return showSetup(e.message);
    }
    origin = parsed.origin;
    saveOrigin(origin);
    load(parsed.url); // the whole link once: hostd's printed one carries a secret
  }
}

function toggleFullscreen(w) {
  w.setFullScreen(!w.isFullScreen());
}

function zoom(contents, step) {
  contents.setZoomLevel(step ? contents.getZoomLevel() + step : 0);
}

const ACTIONS = {
  reload: (c) => c.reload(),
  zoomIn: (c) => zoom(c, 0.5),
  zoomOut: (c) => zoom(c, -0.5),
  zoomReset: (c) => zoom(c, 0),
  fullscreen: (c) => toggleFullscreen(BrowserWindow.fromWebContents(c)),
  devtools: (c) => c.toggleDevTools(),
  measure: () => measure(win.webContents, origin),
  menu: (c) => popupMenu(c, false),
  quit: () => app.quit(),
};

/** The right-click menu: what a menu bar would hold. `accelerator` is only the hint shown beside. */
function popupMenu(contents, editable) {
  const w = BrowserWindow.fromWebContents(contents);
  const item = (label, action, accelerator) => ({ label, accelerator, registerAccelerator: false, click: () => ACTIONS[action](contents) });
  const edit = ['cut', 'copy', 'paste', 'selectAll'].map((role) => ({ role }));
  Menu.buildFromTemplate([
    ...(editable ? [...edit, { type: 'separator' }] : []),
    item('Reload', 'reload', 'Ctrl+R'),
    item(w.isFullScreen() ? 'Leave full screen' : 'Full screen', 'fullscreen', 'F11'),
    { label: 'Zoom', submenu: [item('Zoom in', 'zoomIn', 'Ctrl+='), item('Zoom out', 'zoomOut', 'Ctrl+-'), item('Actual size', 'zoomReset', 'Ctrl+0')] },
    { type: 'separator' },
    { label: 'Change server...', click: () => showSetup() },
    {
      label: 'Help and diagnostics',
      submenu: [
        item('Measure 60 s', 'measure', 'Ctrl+Alt+Shift+.'),
        item('Developer tools', 'devtools', 'Ctrl+Shift+I'),
        { label: `Brisk ${app.getVersion()}, Chromium ${process.versions.chrome}`, enabled: false },
      ],
    },
    item('Quit Brisk', 'quit', 'Ctrl+Shift+Q'),
  ]).popup({ window: w });
}

/** Every window and frame: stay on the server, open new windows only for it. */
app.on('web-contents-created', (_event, contents) => {
  const stay = (event, url) => {
    if (sameOrigin(url, origin)) return;
    event.preventDefault();
    if (contents === win?.webContents && url.startsWith(`${SHELL_URL}?`) && contents.getURL().startsWith(SHELL_URL)) {
      setImmediate(shellAction, new URL(url).searchParams);
    } else {
      console.log('refused navigation to another address');
    }
  };
  contents.on('will-frame-navigate', (event) => stay(event, event.url));
  contents.on('will-redirect', (event) => stay(event, event.url));
  contents.on('will-attach-webview', (event) => event.preventDefault());
  contents.setWindowOpenHandler(({ url }) => {
    const blank = (url === '' || url === 'about:blank') && originOf(contents) === origin;
    if (blank || sameOrigin(url, origin)) {
      return { action: 'allow', overrideBrowserWindowOptions: { backgroundColor: '#000000', icon: ICON } };
    }
    console.log('refused a window for another address');
    // Store, news and art credit links: the default browser shows them, this shell never does.
    if (url.startsWith('https://')) shell.openExternal(url);
    return { action: 'deny' };
  });
  contents.on('context-menu', (_e, params) => popupMenu(contents, params.isEditable));
  // Before the page. Under Brisk's keyboard lock the locked keys never come here: they go to the game.
  contents.on('before-input-event', (event, input) => {
    const action = shortcut(input, isGamePage(contents.getURL()));
    if (!action) return;
    event.preventDefault();
    if (!input.isAutoRepeat) ACTIONS[action](contents);
  });
});

function createWindow() {
  win = new BrowserWindow({
    name: 'main',
    windowStatePersistence: true, // size, place, maximized and full screen, across restarts
    width: 1280,
    height: 800,
    backgroundColor: '#121419',
    title: 'Brisk',
    icon: ICON,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  });
  win.on('closed', () => {
    stopWaiting();
    win = null;
    app.quit(); // pop-out windows close with it
  });
  const contents = win.webContents;
  contents.on('did-start-navigation', (e) => {
    if (!e.isMainFrame || e.isSameDocument || !sameOrigin(e.url, origin)) return;
    stopWaiting();
    target = e.url;
    patience = setTimeout(() => showOffline('The server did not answer.'), PATIENCE);
  });
  contents.on('did-navigate', (_e, url, status) => {
    if (!sameOrigin(url, origin)) return;
    clearTimeout(patience);
    // A proxy in front of a stopped server answers for it, with 502 or the like.
    if (status >= 500) showOffline(`The server answered with error ${status}.`);
    else contents.navigationHistory.clear(); // nothing to go "back" to in the shell's own pages
  });
  contents.on('did-fail-load', (_e, code, description, url, mainFrame) => {
    if (!mainFrame || code === -3 || !sameOrigin(url, origin)) return; // -3: replaced by another load
    showOffline(description);
  });
  contents.on('did-stop-loading', () => clearTimeout(patience));
  contents.on('render-process-gone', (_e, details) => {
    // Not from inside this event: a load started here can be thrown away with the dead process.
    if (details.reason !== 'clean-exit') setImmediate(() => win && showOffline(`The page stopped (${details.reason}).`));
  });
}

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', (_e, argv) => {
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.focus();
    if (argv.includes('--change-server')) showSetup();
  });
  app.on('window-all-closed', () => app.quit());
  app.whenReady().then(() => {
    Menu.setApplicationMenu(null); // no menu bar: keys.js and the right-click menu instead
    guardSession(session.defaultSession);
    origin = loadOrigin();
    createWindow();
    if (origin && !process.argv.includes('--change-server')) load(`${origin}/`);
    else showSetup();
  });
}
