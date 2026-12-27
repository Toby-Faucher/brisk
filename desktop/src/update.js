// Run by update.sh with the bundled Electron as Node: finds the newest desktop release on GitHub
// and, if it is newer than this copy, downloads the tar.gz and its .sha256 into the given folder.
// The SHA256 guards against a damaged download; the trust is in GitHub over https.
'use strict';
const fs = require('node:fs');
const path = require('node:path');

const API = 'https://api.github.com/repos/Toby-Faucher/brisk/releases?per_page=50';
const TAG = /^desktop-v(\d+\.\d+\.\d+)$/;

/** Compares "1.2.3" versions: above 0 when `a` is newer. */
function compare(a, b) {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

/** The newest published desktop release -> { version, files: [{ name, url }] }, or null. */
function newest(releases) {
  let best = null;
  for (const r of releases) {
    const version = !r.draft && !r.prerelease && TAG.exec(r.tag_name)?.[1];
    if (!version || (best && compare(version, best.version) <= 0)) continue;
    const tar = `brisk-desktop-${version}-linux-x64.tar.gz`;
    const files = [tar, `${tar}.sha256`].map((name) => ({ name, url: r.assets?.find((a) => a.name === name)?.browser_download_url }));
    if (files.every((f) => f.url)) best = { version, files };
  }
  return best;
}

const safe = (url) => url.startsWith('https://') || /^http:\/\/127\.0\.0\.1[:/]/.test(url); // loopback: tests

async function get(url) {
  if (!safe(url)) throw new Error(`refusing to fetch ${url}: not https`);
  const r = await fetch(url, { headers: { 'user-agent': 'brisk-desktop' } });
  if (!r.ok) throw new Error(`${r.status} from ${new URL(url).host}`);
  return r;
}

async function main(dir) {
  const have = require('../package.json').version;
  const releases = await (await get(process.env.BRISK_UPDATE_API || API)).json();
  const found = newest(releases);
  if (!found) return console.log(`No desktop release is published yet. This copy is ${have}.`);
  if (compare(found.version, have) <= 0) return console.log(`Brisk ${have} is up to date.`);
  console.log(`Downloading Brisk ${found.version} (this copy is ${have}).`);
  for (const f of found.files) fs.writeFileSync(path.join(dir, f.name), Buffer.from(await (await get(f.url)).arrayBuffer()));
}

if (require.main === module) {
  main(process.argv[2]).catch((e) => {
    console.error(`Could not check for an update: ${e.message}`);
    process.exit(1);
  });
}

module.exports = { compare, newest };
