// The machine half of the Chrome comparison: run ./measure-chrome.sh while Chrome streams. The page
// half is the bookmarklet in chrome-bookmarklet.txt.
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { measure, chromeRoots, processes } = require('./sampler');
const { session, systemLines, stamp } = require('./report');

const arg = (name, fallback) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? Number(process.argv[i + 1]) : fallback;
};

function downloads() {
  try {
    return execFileSync('xdg-user-dir', ['DOWNLOAD'], { encoding: 'utf8' }).trim();
  } catch {
    return path.join(os.homedir(), 'Downloads');
  }
}

async function main() {
  if (!chromeRoots(processes()).length) {
    console.error('Chrome is not running. Start Chrome, open the stream, then run this again.');
    process.exit(1);
  }
  const wait = arg('--wait', 20);
  console.log(`Measuring starts in ${wait} s. Switch to Chrome, click the "Brisk measure" bookmark, and play.`);
  await new Promise((r) => setTimeout(r, wait * 1000));
  console.log('Measuring...');
  const s = await measure(arg('--secs', 60) * 1000, chromeRoots);
  const text = ['Brisk measurement: Chrome, machine half', `  taken ${new Date().toISOString()}, ${session()}`, '', ...systemLines(s), ''].join('\n');
  const file = path.join(downloads(), `brisk-measure-chrome-machine-${stamp()}.txt`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
  console.log(`${text}\nSaved ${file}`);
}

main();
