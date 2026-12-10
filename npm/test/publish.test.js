// Tests for npm/scripts/publish.mjs helpers (no network, no npm calls).
//
//   node --test npm/test/publish.test.js
'use strict';

const test = require('node:test');
const assert = require('node:assert');
const path = require('path');
const { execFileSync } = require('child_process');
const { pathToFileURL } = require('url');

const SCRIPT = path.resolve(__dirname, '..', 'scripts', 'publish.mjs');
const load = () => import(pathToFileURL(SCRIPT).href);

test('tarball URLs for plain and scoped packages', async () => {
  const { tarballUrl } = await load();
  assert.strictEqual(
    tarballUrl('workwrapped', '0.2.1'),
    'https://registry.npmjs.org/workwrapped/-/workwrapped-0.2.1.tgz',
  );
  assert.strictEqual(
    tarballUrl('@jagritvats/workwrapped-win32-x64', '0.2.1'),
    'https://registry.npmjs.org/@jagritvats/workwrapped-win32-x64/-/workwrapped-win32-x64-0.2.1.tgz',
  );
});

test('version comparison', async () => {
  const { compareVersions } = await load();
  assert.strictEqual(compareVersions('0.2.1', '0.2.1'), 0);
  assert.strictEqual(compareVersions('0.2.1', '0.10.0'), -1);
  assert.strictEqual(compareVersions('1.0.0', '0.99.99'), 1);
});

test('waitForTarballs polls until every tarball answers 200', async () => {
  const { waitForTarballs } = await load();
  let clock = 0;
  const calls = {};
  // a.tgz is ready at once; b.tgz only on its 3rd check.
  const fetchImpl = async (url, opts) => {
    assert.strictEqual(opts.method, 'HEAD');
    calls[url] = (calls[url] || 0) + 1;
    return { status: url.endsWith('a.tgz') || calls[url] >= 3 ? 200 : 404 };
  };
  const sleeps = [];
  const ok = await waitForTarballs(['https://r/a.tgz', 'https://r/b.tgz'], {
    timeoutMs: 60_000,
    intervalMs: 15_000,
    fetchImpl,
    sleep: async (ms) => { sleeps.push(ms); clock += ms; },
    now: () => clock,
    log: () => {},
  });
  assert.strictEqual(ok, true);
  assert.deepStrictEqual(sleeps, [15_000, 15_000]);
  assert.strictEqual(calls['https://r/a.tgz'], 1, 'ready tarballs are not re-polled');
  assert.strictEqual(calls['https://r/b.tgz'], 3);
});

test('waitForTarballs gives up after the timeout (network errors count as not ready)', async () => {
  const { waitForTarballs } = await load();
  let clock = 0;
  const ok = await waitForTarballs(['https://r/never.tgz'], {
    timeoutMs: 45_000,
    intervalMs: 15_000,
    fetchImpl: async () => { throw new Error('ECONNRESET'); },
    sleep: async (ms) => { clock += ms; },
    now: () => clock,
    log: () => {},
  });
  assert.strictEqual(ok, false);
  assert.strictEqual(clock, 45_000);
});

test('importing the script does not run a publish', () => {
  // Top-level side effects would call npm; the import must be inert.
  const out = execFileSync(process.execPath, [
    '--input-type=module',
    '-e',
    `await import(${JSON.stringify(pathToFileURL(SCRIPT).href)}); console.log('imported');`,
  ], { encoding: 'utf8' });
  assert.strictEqual(out.trim(), 'imported');
});
