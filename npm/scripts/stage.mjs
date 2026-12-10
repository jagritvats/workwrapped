#!/usr/bin/env node
// Copy release binaries into the platform packages before `npm publish`.
//
//   node npm/scripts/stage.mjs <dist-dir>
//
// <dist-dir> holds the release assets (workwrapped-<target>[.exe]). Each one is copied to
// npm/workwrapped-<platform>/bin/workwrapped[.exe] with mode 755. The repo LICENSE, if
// present, is copied into every package. Fails if any platform binary is missing, or if
// <dist-dir>/SHA256SUMS.txt exists and a binary does not match it.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { MAIN_PACKAGE, NPM_DIR, PLATFORMS, REPO_ROOT } from './platforms.mjs';

const dist = process.argv[2];
if (!dist) {
  console.error('usage: node npm/scripts/stage.mjs <dist-dir>');
  process.exit(2);
}

const sumsFile = path.join(dist, 'SHA256SUMS.txt');
const sums = new Map();
if (fs.existsSync(sumsFile)) {
  for (const line of fs.readFileSync(sumsFile, 'utf8').split(/\r?\n/)) {
    const m = /^([0-9a-f]{64})\s+\*?(.+)$/i.exec(line.trim());
    if (m) sums.set(m[2].trim(), m[1].toLowerCase());
  }
}

let failed = false;
for (const p of PLATFORMS) {
  const src = path.join(dist, p.asset);
  if (!fs.existsSync(src)) {
    console.error(`stage: missing ${src}`);
    failed = true;
    continue;
  }
  const bytes = fs.readFileSync(src);
  const hash = crypto.createHash('sha256').update(bytes).digest('hex');
  if (sums.size && sums.get(p.asset) !== hash) {
    console.error(`stage: ${p.asset} sha256 ${hash} does not match SHA256SUMS.txt`);
    failed = true;
    continue;
  }
  const dest = path.join(p.dir, 'bin', p.exe);
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.writeFileSync(dest, bytes);
  fs.chmodSync(dest, 0o755);
  console.log(`staged ${p.asset} -> ${path.relative(REPO_ROOT, dest)} (${(bytes.length / 1048576).toFixed(1)} MiB)`);
}

const license = path.join(REPO_ROOT, 'LICENSE');
if (fs.existsSync(license)) {
  for (const dir of [path.join(NPM_DIR, MAIN_PACKAGE), ...PLATFORMS.map((p) => p.dir)]) {
    fs.copyFileSync(license, path.join(dir, 'LICENSE'));
  }
}

if (failed) process.exit(1);
