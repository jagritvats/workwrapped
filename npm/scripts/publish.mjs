#!/usr/bin/env node
// Publish the 6 platform packages, then the main `workwrapped` package.
//
//   node npm/scripts/publish.mjs [--dry-run] [--provenance] [--tag <dist-tag>]
//
// - A package whose name@version is already on the registry is skipped, so re-running a
//   half-finished release only publishes what is missing.
// - A platform package without its binary in bin/ is never published.
// - The main package is only published once every platform package is on the registry
//   (or, with --dry-run, would be), so `npm i workwrapped` never points at missing versions.
// - Prerelease versions (x.y.z-foo) default to the `next` dist-tag instead of `latest`.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { MAIN_PACKAGE, NPM_DIR, PLATFORMS } from './platforms.mjs';

const argv = process.argv.slice(2);
const dryRun = argv.includes('--dry-run');
const provenance = argv.includes('--provenance');
const tagIdx = argv.indexOf('--tag');
let distTag = tagIdx >= 0 ? argv[tagIdx + 1] : null;

const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
function runNpm(args, opts = {}) {
  // shell: true on Windows because npm is a .cmd shim; all args here are fixed tokens.
  return spawnSync(npm, args, { encoding: 'utf8', shell: process.platform === 'win32', ...opts });
}

function readPkg(dir) {
  return JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
}

function existsOnRegistry(name, version) {
  const r = runNpm(['view', `${name}@${version}`, 'version', '--json']);
  if (r.status === 0) return r.stdout.trim() !== '' && r.stdout.includes(version);
  const out = (r.stdout || '') + (r.stderr || '');
  if (/E404|404 Not Found|is not in this registry/i.test(out)) return false;
  throw new Error(`npm view ${name}@${version} failed:\n${out}`);
}

function publish(dir, name, version) {
  if (existsOnRegistry(name, version)) {
    console.log(`skip    ${name}@${version} (already published)`);
    return 'skipped';
  }
  const args = ['publish', '--access', 'public'];
  if (distTag) args.push('--tag', distTag);
  if (provenance && !dryRun) args.push('--provenance');
  if (dryRun) args.push('--dry-run');
  console.log(`publish ${name}@${version}${dryRun ? ' (dry run)' : ''}: npm ${args.join(' ')}`);
  const r = runNpm(args, { cwd: dir, stdio: 'inherit' });
  if (r.status !== 0) throw new Error(`npm publish failed for ${name}@${version} (exit ${r.status})`);
  return 'published';
}

const main = readPkg(path.join(NPM_DIR, MAIN_PACKAGE));
const version = main.version;
if (!distTag && version.includes('-')) distTag = 'next';

let ok = true;
for (const p of PLATFORMS) {
  const pkg = readPkg(p.dir);
  if (pkg.version !== version) {
    console.error(`error   ${p.name} is ${pkg.version}, main package is ${version}; run stamp.mjs`);
    ok = false;
    continue;
  }
  if (main.optionalDependencies?.[p.name] !== version) {
    console.error(`error   main optionalDependencies["${p.name}"] is not ${version}; run stamp.mjs`);
    ok = false;
    continue;
  }
  if (!fs.existsSync(path.join(p.dir, 'bin', p.exe))) {
    console.error(`error   ${p.name}: bin/${p.exe} missing; run stage.mjs first`);
    ok = false;
    continue;
  }
  try {
    publish(p.dir, p.name, version);
  } catch (e) {
    console.error(`error   ${e.message}`);
    ok = false;
  }
}

if (!ok) {
  console.error(`not publishing ${MAIN_PACKAGE}@${version}: a platform package failed`);
  process.exit(1);
}
publish(path.join(NPM_DIR, MAIN_PACKAGE), MAIN_PACKAGE, version);
console.log(dryRun ? 'dry run complete' : `done: ${MAIN_PACKAGE}@${version}`);
