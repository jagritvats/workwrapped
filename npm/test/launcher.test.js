// Tests for the npm launcher: platform table consistency, SHA256SUMS parsing, and the
// GitHub-release download fallback against a local HTTP server (no network needed).
//
//   node --test npm/test/launcher.test.js
//
// The "release binary" served by the fake server is a copy of the running node executable,
// so the downloaded file is a real runnable program on every OS.
'use strict';

const test = require('node:test');
const assert = require('node:assert');
const http = require('http');
const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { execFile } = require('child_process');

const NPM_DIR = path.resolve(__dirname, '..');
const MAIN_DIR = path.join(NPM_DIR, 'workwrapped');
const launcher = require(path.join(MAIN_DIR, 'bin', 'workwrapped.js'));
const mainPkg = require(path.join(MAIN_DIR, 'package.json'));

const hostKey = launcher.platformKey();
const supported = Boolean(launcher.PLATFORMS[hostKey]);

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

/** Copy the main package (launcher only, no node_modules) into a fresh temp dir. */
function isolatedLauncher(tmp) {
  const dir = path.join(tmp, 'pkg', 'workwrapped');
  fs.mkdirSync(path.join(dir, 'bin'), { recursive: true });
  fs.copyFileSync(path.join(MAIN_DIR, 'package.json'), path.join(dir, 'package.json'));
  fs.copyFileSync(path.join(MAIN_DIR, 'bin', 'workwrapped.js'), path.join(dir, 'bin', 'workwrapped.js'));
  return path.join(dir, 'bin', 'workwrapped.js');
}

function runLauncher(script, args, env) {
  return new Promise((resolve) => {
    const childEnv = Object.assign({}, process.env, env);
    delete childEnv.WORKWRAPPED_BINARY_PATH;
    Object.assign(childEnv, env);
    execFile(process.execPath, [script].concat(args), { env: childEnv, maxBuffer: 1 << 20 }, (err, stdout, stderr) => {
      resolve({ code: err ? (typeof err.code === 'number' ? err.code : 1) : 0, stdout, stderr });
    });
  });
}

/** Fake GitHub release: /dl/v<ver>/<asset> 302-redirects to /cdn/<asset>, like the real thing. */
function startServer(files) {
  const hits = {};
  const server = http.createServer((req, res) => {
    hits[req.url] = (hits[req.url] || 0) + 1;
    const m = /^\/dl\/[^/]+\/(.+)$/.exec(req.url);
    if (m && m[1] !== 'SHA256SUMS.txt') {
      res.writeHead(302, { location: '/cdn/' + m[1] });
      return res.end();
    }
    const name = m ? m[1] : req.url.replace(/^\/cdn\//, '');
    const body = files[name];
    if (body === undefined) {
      res.writeHead(404);
      return res.end('not found');
    }
    res.writeHead(200, { 'content-length': body.length });
    res.end(body);
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      resolve({ server, hits, base: 'http://127.0.0.1:' + server.address().port + '/dl/v' + mainPkg.version });
    });
  });
}

test('launcher platform table matches npm/scripts/platforms.mjs and package dirs', async () => {
  const { PLATFORMS } = await import(require('url').pathToFileURL(path.join(NPM_DIR, 'scripts', 'platforms.mjs')).href);
  assert.deepStrictEqual(
    Object.fromEntries(PLATFORMS.map((p) => [p.key, p.target])),
    launcher.PLATFORMS,
  );
  for (const p of PLATFORMS) {
    const pkg = JSON.parse(fs.readFileSync(path.join(p.dir, 'package.json'), 'utf8'));
    assert.strictEqual(pkg.name, p.name);
    assert.deepStrictEqual(pkg.os, [p.os]);
    assert.deepStrictEqual(pkg.cpu, [p.cpu]);
    assert.strictEqual(pkg.version, mainPkg.version, p.name + ' version');
    assert.strictEqual(pkg.bin, undefined, 'platform packages must not declare bin');
    assert.deepStrictEqual(pkg.files, ['bin/' + p.exe]);
    assert.strictEqual(pkg.repository.url, mainPkg.repository.url);
    assert.strictEqual(mainPkg.optionalDependencies[p.name], mainPkg.version);
    assert.strictEqual(launcher.assetName(p.key), p.asset);
  }
  assert.strictEqual(Object.keys(mainPkg.optionalDependencies).length, PLATFORMS.length);
});

test('assetName / exeName', () => {
  assert.strictEqual(launcher.assetName('win32-arm64'), 'workwrapped-aarch64-pc-windows-msvc.exe');
  assert.strictEqual(launcher.assetName('linux-x64'), 'workwrapped-x86_64-unknown-linux-musl');
  assert.strictEqual(launcher.assetName('darwin-arm64'), 'workwrapped-aarch64-apple-darwin');
  assert.strictEqual(launcher.assetName('freebsd-x64'), null);
  assert.strictEqual(launcher.exeName('win32'), 'workwrapped.exe');
  assert.strictEqual(launcher.exeName('linux'), 'workwrapped');
});

test('parseSums accepts sha256sum text and binary mode, ignores junk', () => {
  const a = 'a'.repeat(64);
  const b = 'B'.repeat(64);
  const sums = launcher.parseSums(
    a + '  workwrapped-x86_64-apple-darwin\r\n' + b + ' *dist/workwrapped-x86_64-pc-windows-msvc.exe\n\nnot a line\n',
  );
  assert.strictEqual(sums.get('workwrapped-x86_64-apple-darwin'), a);
  assert.strictEqual(sums.get('workwrapped-x86_64-pc-windows-msvc.exe'), 'b'.repeat(64));
  assert.strictEqual(sums.size, 2);
});

test('fallback: downloads, verifies, caches, runs and forwards args + exit code', { skip: !supported }, async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ww-launcher-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const fakeBin = fs.readFileSync(process.execPath);
  const asset = launcher.assetName(hostKey);
  const { server, hits, base } = await startServer({
    [asset]: fakeBin,
    'SHA256SUMS.txt': Buffer.from(sha256(fakeBin) + '  ' + asset + '\n' + 'f'.repeat(64) + '  other-asset\n'),
  });
  t.after(() => server.close());

  const script = isolatedLauncher(tmp);
  const env = { WORKWRAPPED_DOWNLOAD_BASE: base, WORKWRAPPED_CACHE_DIR: path.join(tmp, 'cache') };
  const prog = 'console.log("ran:" + process.argv.slice(1).join("|")); process.exit(7)';

  const first = await runLauncher(script, ['-e', prog, 'a', 'b c'], env);
  assert.strictEqual(first.code, 7, first.stderr);
  assert.match(first.stdout, /ran:a\|b c/);
  assert.match(first.stderr, /downloading/);
  assert.match(first.stderr, /verified sha256/);
  const cached = path.join(tmp, 'cache', mainPkg.version, launcher.exeName());
  assert.ok(fs.existsSync(cached), 'binary cached');
  assert.strictEqual(sha256(fs.readFileSync(cached)), sha256(fakeBin));
  if (process.platform !== 'win32') assert.ok(fs.statSync(cached).mode & 0o111, 'cached binary is executable');
  assert.strictEqual(hits['/cdn/' + asset], 1, 'followed the redirect once');

  const second = await runLauncher(script, ['-e', prog, 'x'], env);
  assert.strictEqual(second.code, 7);
  assert.match(second.stdout, /ran:x/);
  assert.doesNotMatch(second.stderr, /downloading/);
  assert.strictEqual(hits['/cdn/' + asset], 1, 'cache hit: no second download');
});

test('fallback: refuses a binary whose sha256 does not match', { skip: !supported }, async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ww-launcher-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const asset = launcher.assetName(hostKey);
  const { server, base } = await startServer({
    [asset]: Buffer.from('tampered'),
    'SHA256SUMS.txt': Buffer.from('0'.repeat(64) + '  ' + asset + '\n'),
  });
  t.after(() => server.close());

  const r = await runLauncher(isolatedLauncher(tmp), ['--version'], {
    WORKWRAPPED_DOWNLOAD_BASE: base,
    WORKWRAPPED_CACHE_DIR: path.join(tmp, 'cache'),
  });
  assert.strictEqual(r.code, 1);
  assert.match(r.stderr, /checksum mismatch/);
  const dir = path.join(tmp, 'cache', mainPkg.version);
  assert.deepStrictEqual(fs.existsSync(dir) ? fs.readdirSync(dir) : [], [], 'nothing left in the cache');
});

test('fallback: fails cleanly when the release has no SHA256SUMS.txt', { skip: !supported }, async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ww-launcher-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const { server, base } = await startServer({});
  t.after(() => server.close());

  const r = await runLauncher(isolatedLauncher(tmp), ['--version'], {
    WORKWRAPPED_DOWNLOAD_BASE: base,
    WORKWRAPPED_CACHE_DIR: path.join(tmp, 'cache'),
  });
  assert.strictEqual(r.code, 1);
  assert.match(r.stderr, /HTTP 404/);
  assert.match(r.stderr, /releases\/tag\/v/);
});

test('WORKWRAPPED_BINARY_PATH overrides resolution', async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ww-launcher-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const r = await runLauncher(isolatedLauncher(tmp), ['-e', 'process.stdout.write("override"); process.exit(3)'], {
    WORKWRAPPED_BINARY_PATH: process.execPath,
    WORKWRAPPED_DOWNLOAD_BASE: 'http://127.0.0.1:9/never-used',
  });
  assert.strictEqual(r.code, 3, r.stderr);
  assert.strictEqual(r.stdout, 'override');
});

test('signal exit of the child is propagated', { skip: process.platform === 'win32' }, async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ww-launcher-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const r = await new Promise((resolve) => {
    execFile(
      process.execPath,
      [isolatedLauncher(tmp), '-e', 'process.kill(process.pid, "SIGTERM")'],
      { env: Object.assign({}, process.env, { WORKWRAPPED_BINARY_PATH: process.execPath }) },
      (err) => resolve(err),
    );
  });
  assert.ok(r, 'launcher should not exit 0');
  assert.strictEqual(r.signal, 'SIGTERM');
});

test('detects Windows Node running on a WSL cwd', () => {
  const f = launcher.isWindowsNodeInWsl;
  assert.strictEqual(f('win32', '\\\\wsl.localhost\\Ubuntu\\home\\me'), true);
  assert.strictEqual(f('win32', '\\\\WSL$\\Ubuntu\\home\\me'), true);
  assert.strictEqual(f('win32', 'C:\\Users\\me'), false);
  assert.strictEqual(f('win32', '\\\\server\\share'), false);
  assert.strictEqual(f('linux', '\\\\wsl.localhost\\Ubuntu'), false);
});
