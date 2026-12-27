// Builds the Chrome bookmarklet from probe.js, so Chrome runs the very same page measurement.
'use strict';
const { briskProbe, briskNote, briskPageLines } = require('./probe');

async function run(wait, ms) {
  if (window.briskMeasuring) return;
  window.briskMeasuring = true;
  try {
    briskNote(`Measuring starts in ${wait / 1000} s. Go fullscreen and play.`, 4000);
    await new Promise((r) => setTimeout(r, wait));
    const p = await briskProbe(ms);
    const text = ['Brisk measurement: Chrome, page half', `  taken ${new Date().toISOString()}, ${p.browser}`, '', ...briskPageLines(p), ''].join('\n');
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
    a.download = `brisk-measure-chrome-page-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-')}.txt`;
    a.click();
    briskNote('Measurement saved to Downloads.', 5000);
  } finally {
    window.briskMeasuring = false;
  }
}

function bookmarklet(wait = 15000, ms = 60000) {
  const code = `(()=>{${briskProbe}\n${briskNote}\n${briskPageLines}\n(${run})(${wait},${ms});})()`;
  return `javascript:${encodeURIComponent(code)}`;
}

module.exports = { bookmarklet };
if (require.main === module) process.stdout.write(`${bookmarklet()}\n`);
