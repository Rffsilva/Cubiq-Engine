// Checks the site without a browser: node site/check.mjs
// Local links, pictures and scripts must exist, #anchors must be in their page,
// and every direct download must answer. Exits 1 and lists what is wrong.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), 'public');
const wrong = [], downloads = new Set();
const page = f => {
  if (existsSync(path.join(f, 'index.html'))) return path.join(f, 'index.html');
  return existsSync(f) ? f : existsSync(f + '.html') ? f + '.html' : null;
};
const ids = f => new Set([...readFileSync(f, 'utf8').matchAll(/\sid="([^"]+)"/g)].map(m => m[1]));

for (const file of readdirSync(root, { recursive: true })) {
  const full = path.join(root, file);
  if (file.endsWith('.js')) {
    try { execFileSync(process.execPath, ['--check', full], { stdio: 'pipe' }); }
    catch (e) { wrong.push(`${file}: ${e.stderr}`); }
  }
  if (!/\.(html|css)$/.test(file)) continue;
  const text = readFileSync(full, 'utf8');
  const links = file.endsWith('.css')
    ? [...text.matchAll(/url\(["']?([^"')]+)/g)]
    : [...text.matchAll(/\s(?:href|src|poster)="([^"]*)"/g), ...text.matchAll(/\scontent="(https:\/\/cubiqengine\.com\/[^"]*)"/g)];
  for (const [, raw] of links) {
    const link = raw.replace(/^https:\/\/cubiqengine\.com(?=\/)/, '');
    if (/\/releases\/(latest\/)?download\//.test(link)) downloads.add(link);
    if (/^(https?|data|mailto):/.test(link)) continue;
    const [to, anchor] = link.split('#');
    const target = to === '' ? full : page(path.join(to.startsWith('/') ? root : path.dirname(full), to));
    if (!target) wrong.push(`${file}: ${raw} does not exist`);
    else if (anchor && !ids(target).has(anchor)) wrong.push(`${file}: ${raw} has no such place in ${path.basename(target)}`);
  }
}

await Promise.all([...downloads].map(async url => {
  let got;
  for (let i = 0; i < 3 && got !== true; i++) {
    if (i) await new Promise(r => setTimeout(r, 3000));
    got = await fetch(url, { headers: { range: 'bytes=0-0' } }).then(async r => { await r.body?.cancel(); return r.ok; }, e => e.message);
  }
  if (got !== true) wrong.push(`${url} can't be downloaded${got ? ': ' + got : ''}`);
}));

if (wrong.length) { console.error(wrong.join('\n')); process.exit(1); }
console.log(`The site is fine: links, scripts and ${downloads.size} downloads.`);
