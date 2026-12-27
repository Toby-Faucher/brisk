// Help and diagnostics > Measure 60 s: CPU, memory, GPU and decoder numbers as a text file in
// Downloads. Nothing is uploaded and the server is not named (report.js scrub).
'use strict';
const { app } = require('electron');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { briskProbe, briskNote, briskPageLines } = require('./probe');
const sampler = require('./sampler');
const { n, session, systemLines, scrub, stamp } = require('./report');

const SECONDS = Number(process.env.BRISK_DESKTOP_SECONDS) || 60; // shorter only in tests

/** The decoder choice as Chromium records it (what DevTools' Media panel shows). */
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

/** Measures the page in `contents`, which came from `origin`. */
async function measure(contents, origin) {
  if (measuring) return;
  measuring = true;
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
      `Brisk measurement: desktop app ${app.getVersion()}`,
      `  taken ${new Date().toISOString()}`,
      `  Electron ${process.versions.electron}, Chromium ${process.versions.chrome}`,
      `  ${session()}; the app draws through: ${ozone ?? 'unknown'}`,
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
    const file = path.join(app.getPath('downloads'), `brisk-measure-${stamp()}.txt`);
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

module.exports = { measure };
