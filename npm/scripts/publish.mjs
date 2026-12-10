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
// - A `latest` release is staged: the main package goes out under `next`, then we poll the
//   registry until its tarball and every platform tarball download (the CDN lags a few
//   minutes behind `npm publish`), and only then move `latest` to it. Until then
//   `npx workwrapped` keeps resolving to the previous, fully available version.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { MAIN_PACKAGE, NPM_DIR, PLATFORMS } from './platforms.mjs';

const REGISTRY = 'https://registry.npmjs.org';
const STAGING_TAG = 'next';
const WAIT_TIMEOUT_MS = 15 * 60 * 1000;
const POLL_INTERVAL_MS = 15 * 1000;

const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
function runNpm(args, opts = {}) {
  // shell: true on Windows because npm is a .cmd shim; all args here are fixed tokens.
  return spawnSync(npm, args, { encoding: 'utf8', shell: process.platform === 'win32', ...opts });
}

function readPkg(dir) {
  return JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
}

/** Registry tarball URL, e.g. `@scope/pkg` 1.2.3 -> `<registry>/@scope/pkg/-/pkg-1.2.3.tgz`. */
export function tarballUrl(name, version, registry = REGISTRY) {
  const base = name.split('/').pop();
  return `${registry}/${name}/-/${base}-${version}.tgz`;
}

/** Plain x.y.z comparison (prereleases never reach `latest`). NaN parts compare as 0. */
export function compareVersions(a, b) {
  const pa = String(a).split('-')[0].split('.').map((n) => parseInt(n, 10) || 0);
  const pb = String(b).split('-')[0].split('.').map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < 3; i++) {
    if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) < (pb[i] || 0) ? -1 : 1;
  }
  return 0;
}

/**
 * Polls until every URL answers 200. Resolves true when all are ready, false on timeout.
 * `fetchImpl`, `sleep` and `now` are injectable for tests.
 */
export async function waitForTarballs(urls, {
  timeoutMs = WAIT_TIMEOUT_MS,
  intervalMs = POLL_INTERVAL_MS,
  fetchImpl = globalThis.fetch,
  sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
  now = () => Date.now(),
  log = console.log,
} = {}) {
  const deadline = now() + timeoutMs;
  let pending = [...urls];
  for (;;) {
    const still = [];
    for (const url of pending) {
      let status = 0;
      try {
        const res = await fetchImpl(url, { method: 'HEAD', redirect: 'follow', cache: 'no-store' });
        status = res.status;
      } catch {
        status = 0;
      }
      if (status !== 200) still.push(url);
    }
    pending = still;
    if (pending.length === 0) return true;
    if (now() >= deadline) {
      for (const url of pending) log(`timeout ${url} still not downloadable`);
      return false;
    }
    log(`waiting for ${pending.length} tarball(s) to reach the registry CDN…`);
    await sleep(intervalMs);
  }
}

function existsOnRegistry(name, version) {
  const r = runNpm(['view', `${name}@${version}`, 'version', '--json']);
  if (r.status === 0) return r.stdout.trim() !== '' && r.stdout.includes(version);
  const out = (r.stdout || '') + (r.stderr || '');
  if (/E404|404 Not Found|is not in this registry/i.test(out)) return false;
  throw new Error(`npm view ${name}@${version} failed:\n${out}`);
}

function currentDistTag(name, tag) {
  const r = runNpm(['view', name, `dist-tags.${tag}`]);
  return r.status === 0 ? r.stdout.trim() : '';
}

function publish(dir, name, version, { tag, provenance, dryRun }) {
  if (existsOnRegistry(name, version)) {
    console.log(`skip    ${name}@${version} (already published)`);
    return 'skipped';
  }
  const args = ['publish', '--access', 'public'];
  if (tag) args.push('--tag', tag);
  if (provenance && !dryRun) args.push('--provenance');
  if (dryRun) args.push('--dry-run');
  console.log(`publish ${name}@${version}${dryRun ? ' (dry run)' : ''}: npm ${args.join(' ')}`);
  const r = runNpm(args, { cwd: dir, stdio: 'inherit' });
  if (r.status !== 0) throw new Error(`npm publish failed for ${name}@${version} (exit ${r.status})`);
  return 'published';
}

async function main(argv) {
  const dryRun = argv.includes('--dry-run');
  const provenance = argv.includes('--provenance');
  const tagIdx = argv.indexOf('--tag');
  let distTag = tagIdx >= 0 ? argv[tagIdx + 1] : null;

  const mainPkg = readPkg(path.join(NPM_DIR, MAIN_PACKAGE));
  const version = mainPkg.version;
  if (!distTag && version.includes('-')) distTag = 'next';
  const finalTag = distTag || 'latest';

  let ok = true;
  for (const p of PLATFORMS) {
    const pkg = readPkg(p.dir);
    if (pkg.version !== version) {
      console.error(`error   ${p.name} is ${pkg.version}, main package is ${version}; run stamp.mjs`);
      ok = false;
      continue;
    }
    if (mainPkg.optionalDependencies?.[p.name] !== version) {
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
      publish(p.dir, p.name, version, { tag: distTag, provenance, dryRun });
    } catch (e) {
      console.error(`error   ${e.message}`);
      ok = false;
    }
  }

  if (!ok) {
    console.error(`not publishing ${MAIN_PACKAGE}@${version}: a platform package failed`);
    process.exit(1);
  }

  // `latest` is moved only after every tarball is downloadable (see header).
  const staged = finalTag === 'latest';
  publish(path.join(NPM_DIR, MAIN_PACKAGE), MAIN_PACKAGE, version, {
    tag: staged ? STAGING_TAG : distTag,
    provenance,
    dryRun,
  });
  if (dryRun) {
    if (staged) console.log(`(dry run: would wait for tarballs, then dist-tag ${MAIN_PACKAGE}@${version} latest)`);
    console.log('dry run complete');
    return;
  }
  if (staged) {
    const urls = [MAIN_PACKAGE, ...PLATFORMS.map((p) => p.name)].map((n) => tarballUrl(n, version));
    console.log(`waiting for ${urls.length} tarballs before tagging latest (up to ${WAIT_TIMEOUT_MS / 60000} min)`);
    if (!(await waitForTarballs(urls))) {
      console.error(`error   tarballs not downloadable after ${WAIT_TIMEOUT_MS / 60000} min; ` +
        `${MAIN_PACKAGE}@${version} stays on '${STAGING_TAG}'. Re-run this script to retry.`);
      process.exit(1);
    }
    const current = currentDistTag(MAIN_PACKAGE, 'latest');
    if (current && compareVersions(current, version) > 0) {
      console.log(`skip    dist-tag latest: already at newer ${current}`);
    } else {
      console.log(`dist-tag ${MAIN_PACKAGE}@${version} latest`);
      const r = runNpm(['dist-tag', 'add', `${MAIN_PACKAGE}@${version}`, 'latest'], { stdio: 'inherit' });
      if (r.status !== 0) {
        console.error(`error   npm dist-tag add failed (exit ${r.status})`);
        process.exit(1);
      }
    }
  }
  console.log(`done: ${MAIN_PACKAGE}@${version} (${finalTag})`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(`error   ${e.stack || e.message}`);
    process.exit(1);
  });
}
