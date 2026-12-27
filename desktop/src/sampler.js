// CPU, memory, GPU, heat and power from /proc and /sys, for one browser's process tree. Both
// Electron and Chrome are measured with this file, so the numbers are comparable.
'use strict';
const fs = require('node:fs');
const path = require('node:path');

const HZ = 100; // USER_HZ on x86_64 Linux
const read = (f) => {
  try {
    return fs.readFileSync(f, 'utf8');
  } catch {
    return null;
  }
};
const list = (d) => {
  try {
    return fs.readdirSync(d);
  } catch {
    return [];
  }
};
const num = (f) => {
  const s = read(f);
  return s === null ? null : Number(s.trim());
};

/** Every process: pid -> { ppid, comm, ticks, words (command line) }. */
function processes() {
  const out = new Map();
  for (const d of list('/proc')) {
    if (!/^\d+$/.test(d)) continue;
    const stat = read(`/proc/${d}/stat`);
    if (!stat) continue;
    const end = stat.lastIndexOf(')');
    const f = stat.slice(end + 2).split(' ');
    // Chromium rewrites its children's titles with spaces instead of NULs.
    const words = (read(`/proc/${d}/cmdline`) || '').split(/[\0 ]+/).filter(Boolean);
    out.set(Number(d), { ppid: Number(f[1]), comm: stat.slice(stat.indexOf('(') + 1, end), ticks: Number(f[11]) + Number(f[12]), words });
  }
  return out;
}

/** `roots` and everything they started. */
function tree(procs, roots) {
  const mine = new Set(roots);
  for (let grew = true; grew; ) {
    grew = false;
    for (const [pid, p] of procs) {
      if (!mine.has(pid) && mine.has(p.ppid)) {
        mine.add(pid);
        grew = true;
      }
    }
  }
  return mine;
}

const chromeRoots = (procs) =>
  [...procs].filter(([, p]) => /^(chrome|chromium)(-[a-z]+)?$/.test(path.basename(p.words[0] || ''))).map(([pid]) => pid);

function kind(words) {
  const v = (name) => words.find((w) => w.startsWith(name))?.slice(name.length);
  const type = v('--type=');
  if (!type) return 'browser (main)';
  if (type === 'gpu-process') return 'GPU';
  const sub = v('--utility-sub-type=');
  if (sub) return `utility ${sub.split('.')[0]}`;
  return words.includes('--extension-process') ? 'renderer (extension)' : type;
}

/** Proportional memory in MB where the kernel lets us read it, else resident. */
function memory(pid) {
  const pss = read(`/proc/${pid}/smaps_rollup`)?.match(/^Pss:\s+(\d+)/m);
  if (pss) return { mb: Number(pss[1]) / 1024, pss: true };
  const pages = Number(read(`/proc/${pid}/statm`)?.split(' ')[1] || 0);
  return { mb: (pages * 4096) / 1e6, pss: false };
}

/** GPU engine time (ns) per DRM client of these processes; `blocked` when the kernel refuses to say. */
function gpuTime(pids) {
  const clients = new Map();
  let blocked = false;
  for (const pid of pids) {
    let fds;
    try {
      fds = fs.readdirSync(`/proc/${pid}/fdinfo`);
    } catch {
      blocked = true;
      continue;
    }
    for (const fd of fds) {
      const s = read(`/proc/${pid}/fdinfo/${fd}`);
      const id = s?.match(/^drm-client-id:\s+(\d+)/m)?.[1];
      if (!id) continue;
      for (const [, engine, ns] of s.matchAll(/^drm-engine-([a-z0-9_-]+):\s+(\d+) ns/gm)) clients.set(`${id} ${engine}`, Number(ns));
    }
  }
  return { clients, blocked };
}

/** Temperatures, clocks and battery draw right now. */
function machine() {
  const temps = {};
  for (const h of list('/sys/class/hwmon')) {
    const dir = `/sys/class/hwmon/${h}`;
    const name = read(`${dir}/name`)?.trim();
    if (!['k10temp', 'coretemp', 'zenpower', 'amdgpu', 'i915', 'xe', 'nvme', 'cros_ec'].includes(name)) continue;
    for (const f of list(dir)) {
      const m = f.match(/^temp(\d+)_input$/);
      const c = m && num(`${dir}/${f}`) / 1000;
      if (!c) continue;
      const label = read(`${dir}/temp${m[1]}_label`)?.trim();
      if (label?.startsWith('Core ')) continue; // the package reading covers them
      temps[`${name}${label ? ` ${label}` : ''} C`] = c;
    }
  }
  const out = { ...temps };
  const mhz = list('/sys/devices/system/cpu')
    .map((c) => num(`/sys/devices/system/cpu/${c}/cpufreq/scaling_cur_freq`))
    .filter(Boolean);
  if (mhz.length) out['CPU clock MHz (average)'] = mhz.reduce((a, b) => a + b, 0) / mhz.length / 1000;
  for (const c of list('/sys/class/drm').filter((c) => /^card\d+$/.test(c))) {
    const busy = num(`/sys/class/drm/${c}/device/gpu_busy_percent`);
    if (busy !== null) out[`${c} GPU busy %`] = busy;
    const gt = num(`/sys/class/drm/${c}/gt_cur_freq_mhz`);
    if (gt !== null) out[`${c} GPU clock MHz`] = gt;
  }
  for (const b of list('/sys/class/power_supply').filter((b) => b.startsWith('BAT'))) {
    const dir = `/sys/class/power_supply/${b}`;
    const state = read(`${dir}/status`)?.trim();
    const uw = num(`${dir}/power_now`) ?? (num(`${dir}/current_now`) * num(`${dir}/voltage_now`)) / 1e6;
    if (state === 'Discharging' && uw) out['battery draw W'] = uw / 1e6;
  }
  return out;
}

const cpuTotals = () => {
  const f = read('/proc/stat').split('\n')[0].trim().split(/\s+/).slice(1, 9).map(Number);
  const total = f.reduce((a, b) => a + b, 0);
  return { total, busy: total - f[3] - f[4] };
};

/** Samples for `ms`. `rootsOf(procs)` picks the browser. */
async function measure(ms, rootsOf, every = 2000) {
  const first = processes();
  const mine = tree(first, rootsOf(first));
  const gpu0 = gpuTime(mine);
  const cpu0 = cpuTotals();
  const t0 = process.hrtime.bigint();
  const seen = new Map([...first].map(([pid, p]) => [pid, { from: p.ticks, to: p.ticks, p }]));
  const readings = [];
  const end = Date.now() + ms;
  let procs = first;
  while (Date.now() < end) {
    await new Promise((r) => setTimeout(r, Math.min(every, Math.max(0, end - Date.now()))));
    readings.push(machine());
    procs = processes();
    for (const [pid, p] of procs) {
      const s = seen.get(pid);
      if (s) Object.assign(s, { to: p.ticks, p });
      else seen.set(pid, { from: 0, to: p.ticks, p }); // started during the measurement
    }
    for (const pid of tree(procs, rootsOf(procs))) mine.add(pid);
  }
  const seconds = Number(process.hrtime.bigint() - t0) / 1e9;
  const cpu1 = cpuTotals();
  const gpu1 = gpuTime([...mine].filter((pid) => procs.has(pid)));

  const percent = (s) => ((s.to - s.from) / HZ / seconds) * 100;
  const ours = [];
  const others = [];
  for (const [pid, s] of seen) {
    if (mine.has(pid)) ours.push({ kind: kind(s.p.words), cpu: percent(s), ...(procs.has(pid) ? memory(pid) : { mb: 0, pss: true }) });
    else others.push({ name: s.p.comm, cpu: percent(s) });
  }
  const engines = {};
  for (const [key, ns] of gpu1.clients) {
    const engine = key.split(' ')[1];
    engines[engine] = (engines[engine] || 0) + Math.max(0, ns - (gpu0.clients.get(key) ?? 0)) / 1e7 / seconds;
  }
  const heat = {};
  for (const r of readings) for (const [k, v] of Object.entries(r)) (heat[k] ||= []).push(v);

  // Only the switches that change how video is drawn and decoded; never paths or addresses.
  const flags = new Set();
  for (const pid of mine) {
    for (const w of seen.get(pid)?.p.words ?? []) {
      if (/^--(ozone-platform|enable-features|disable-features|use-gl|use-angle|disable-gpu[a-z-]*|ignore-gpu-blocklist)(=[\w.,:<>/*-]*)?$/.test(w)) flags.add(w);
    }
  }
  return {
    seconds,
    cores: require('node:os').cpus().length,
    systemCpu: ((cpu1.busy - cpu0.busy) / Math.max(1, cpu1.total - cpu0.total)) * 100,
    processes: ours.sort((a, b) => b.cpu - a.cpu),
    others: others.sort((a, b) => b.cpu - a.cpu).slice(0, 5),
    engines,
    gpuBlocked: gpu0.blocked || gpu1.blocked,
    heat: Object.fromEntries(Object.entries(heat).map(([k, a]) => [k, { avg: a.reduce((x, y) => x + y, 0) / a.length, max: Math.max(...a) }])),
    flags: [...flags],
  };
}

module.exports = { measure, processes, tree, chromeRoots, kind };
