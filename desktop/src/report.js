// The measurement as plain text. Nothing here may name the server: see scrub().
'use strict';
const os = require('node:os');

const n = (v, d = 1) => (v === null || v === undefined || Number.isNaN(v) ? 'n/a' : v.toFixed(d));

function session(env = process.env) {
  return `${env.XDG_SESSION_TYPE || 'unknown'} session, desktop ${env.XDG_CURRENT_DESKTOP || 'unknown'}`;
}

/** The /proc and /sys numbers as report lines. */
function systemLines(s) {
  const total = s.processes.reduce((a, p) => a + p.cpu, 0);
  const mb = s.processes.reduce((a, p) => a + p.mb, 0);
  const out = [
    `Machine (from /proc and /sys, ${n(s.seconds, 0)} s; same method in Electron and Chrome)`,
    `  kernel ${os.release()}, ${s.cores} CPU threads, ${os.cpus()[0]?.model ?? 'unknown CPU'}`,
    `  graphics switches in use: ${s.flags.join(' ') || 'none seen'}`,
    `  whole machine CPU: ${n(s.systemCpu)} % of all threads`,
    `  browser total: ${n(total)} % CPU (100 % = one thread), ${n(mb, 0)} MB`,
    '',
    'Browser processes (CPU % of one thread, memory MB; * = resident, not proportional)',
  ];
  for (const p of s.processes) out.push(`  ${p.kind.padEnd(28)} ${n(p.cpu).padStart(6)} %  ${n(p.mb, 0).padStart(6)} MB${p.pss ? '' : ' *'}`);
  const engines = Object.entries(s.engines);
  out.push('', 'GPU engine time of the browser (% of the window; "video" or "dec" busy = hardware decode)');
  if (engines.length) for (const [k, v] of engines) out.push(`  ${k.padEnd(14)} ${n(v)} %`);
  else out.push('  none reported');
  if (s.gpuBlocked) out.push('  (some processes did not allow reading this, so it may be incomplete)');
  out.push('', 'Heat, clocks and power (average / peak)');
  for (const [k, v] of Object.entries(s.heat)) out.push(`  ${k.padEnd(28)} ${n(v.avg)} / ${n(v.max)}`);
  if (!s.heat['battery draw W']) out.push('  battery draw: n/a (unplug the charger to record it)');
  out.push('', 'Busiest other programs (CPU % of one thread)');
  for (const p of s.others) out.push(`  ${p.name.padEnd(16)} ${n(p.cpu)} %`);
  return out;
}

/** Last guard: the server's name and any IP address never leave in a report. */
function scrub(text, origin) {
  let out = text;
  if (origin) {
    const u = new URL(origin);
    const names = [origin, u.host, u.hostname];
    if (!/^[\d.]+$|^\[/.test(u.hostname)) names.push(u.hostname.split('.')[0]); // the short machine name
    for (const s of names) {
      if (s.length < 3 || s === 'localhost') continue;
      // Whole words only, so a short machine name does not eat parts of other words.
      out = out.replace(new RegExp(`(?<![\\w-])${s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\w-])`, 'gi'), '<server>');
    }
  }
  return out.replace(/\b(?:\d{1,3}\.){3}\d{1,3}\b(?![\d.])/g, (ip, at, all) => (/(Chrome|Electron|Chromium|driver|version)[ /]?$/i.test(all.slice(0, at)) ? ip : '<ip>'));
}

const stamp = (d = new Date()) => d.toISOString().slice(0, 19).replace(/[:T]/g, '-');

module.exports = { n, session, systemLines, scrub, stamp };
