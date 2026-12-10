#!/usr/bin/env node
// Launcher for the workwrapped native binary.
//
// 1. WORKWRAPPED_BINARY_PATH, if set, wins.
// 2. Otherwise use the binary from the matching optional dependency
//    (workwrapped-<platform>-<arch>), installed by npm for this OS/CPU.
// 3. If that package is missing (--omit=optional, --no-optional, odd lockfile),
//    download the binary for this exact version from the GitHub release,
//    verify it against SHA256SUMS.txt and cache it.
//
// Then run it with inherited stdio, forwarding arguments, exit code and signals.
// No dependencies; works on Node >= 16.
'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { spawn } = require('child_process');

const REPO = 'jagritvats/workwrapped';
const VERSION = require('../package.json').version;

// `${process.platform}-${process.arch}` -> Rust target triple of the release asset.
// Keep in sync with npm/scripts/platforms.mjs (checked by npm/test/launcher.test.js).
const PLATFORMS = {
  'win32-x64': 'x86_64-pc-windows-msvc',
  'win32-arm64': 'aarch64-pc-windows-msvc',
  'linux-x64': 'x86_64-unknown-linux-musl',
  'linux-arm64': 'aarch64-unknown-linux-musl',
  'darwin-x64': 'x86_64-apple-darwin',
  'darwin-arm64': 'aarch64-apple-darwin',
};

function platformKey(platform, arch) {
  return (platform || process.platform) + '-' + (arch || process.arch);
}

function exeName(platform) {
  return (platform || process.platform) === 'win32' ? 'workwrapped.exe' : 'workwrapped';
}

/** Release asset name for a platform key, e.g. "workwrapped-x86_64-pc-windows-msvc.exe". */
function assetName(key) {
  const triple = PLATFORMS[key];
  if (!triple) return null;
  return 'workwrapped-' + triple + (key.startsWith('win32-') ? '.exe' : '');
}

// npm's spam filter rejected the unscoped Windows x64 name, so that one ships scoped.
function platformPackageNames(key) {
  return ['@jagritvats/workwrapped-' + key, 'workwrapped-' + key];
}

function fromPlatformPackage(key) {
  for (const pkg of platformPackageNames(key)) {
    try {
      const manifest = require.resolve(pkg + '/package.json');
      const bin = path.join(path.dirname(manifest), 'bin', exeName());
      if (fs.existsSync(bin)) return bin;
    } catch (_) {
      // not installed
    }
  }
  return null;
}

function cacheDir(version) {
  if (process.env.WORKWRAPPED_CACHE_DIR) return path.join(process.env.WORKWRAPPED_CACHE_DIR, version);
  if (process.platform === 'win32') {
    const base = process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
    return path.join(base, 'workwrapped', 'cache', version);
  }
  const base = process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache');
  return path.join(base, 'workwrapped', version);
}

function downloadBase(version) {
  const override = process.env.WORKWRAPPED_DOWNLOAD_BASE;
  if (override) return override.replace(/\/+$/, '');
  return 'https://github.com/' + REPO + '/releases/download/v' + version;
}

/** GET with redirect following (GitHub release assets redirect to a CDN). Resolves the 200 response. */
function get(url, redirects) {
  redirects = redirects || 0;
  return new Promise(function (resolve, reject) {
    let mod;
    if (url.startsWith('https:')) mod = require('https');
    else if (url.startsWith('http:')) mod = require('http');
    else return reject(new Error('unsupported URL: ' + url));

    const req = mod.get(url, { headers: { 'user-agent': 'workwrapped-npm/' + VERSION } }, function (res) {
      const status = res.statusCode || 0;
      if (status >= 300 && status < 400 && res.headers.location) {
        res.resume();
        if (redirects >= 10) return reject(new Error('too many redirects for ' + url));
        const next = new URL(res.headers.location, url).toString();
        if (url.startsWith('https:') && !next.startsWith('https:')) {
          return reject(new Error('refusing https -> http redirect to ' + next));
        }
        return resolve(get(next, redirects + 1));
      }
      if (status !== 200) {
        res.resume();
        const err = new Error('HTTP ' + status + ' for ' + url);
        err.statusCode = status;
        return reject(err);
      }
      resolve(res);
    });
    req.setTimeout(60000, function () {
      req.destroy(new Error('timed out downloading ' + url));
    });
    req.on('error', reject);
  });
}

function downloadText(url) {
  return get(url).then(function (res) {
    return new Promise(function (resolve, reject) {
      const chunks = [];
      let size = 0;
      res.on('data', function (c) {
        size += c.length;
        if (size > 1024 * 1024) res.destroy(new Error('response too large: ' + url));
        else chunks.push(c);
      });
      res.on('end', function () {
        resolve(Buffer.concat(chunks).toString('utf8'));
      });
      res.on('error', reject);
    });
  });
}

/** Stream url into dest, resolving the hex sha256 of what was written. */
function downloadToFile(url, dest) {
  return get(url).then(function (res) {
    return new Promise(function (resolve, reject) {
      const hash = crypto.createHash('sha256');
      const out = fs.createWriteStream(dest, { mode: 0o755 });
      res.on('data', function (c) {
        hash.update(c);
      });
      res.on('error', function (e) {
        out.destroy();
        reject(e);
      });
      out.on('error', reject);
      out.on('finish', function () {
        resolve(hash.digest('hex'));
      });
      res.pipe(out);
    });
  });
}

/** Parse `sha256sum` output ("<hex>  <name>" or "<hex> *<name>") into Map<name, hex>. */
function parseSums(text) {
  const sums = new Map();
  for (const line of text.split(/\r?\n/)) {
    const m = /^([0-9a-fA-F]{64})\s+\*?(.+?)\s*$/.exec(line.trim());
    if (m) sums.set(path.basename(m[2]), m[1].toLowerCase());
  }
  return sums;
}

async function ensureDownloaded(key, version) {
  const asset = assetName(key);
  const dir = cacheDir(version);
  const dest = path.join(dir, exeName());
  if (fs.existsSync(dest)) return dest;

  const base = downloadBase(version);
  process.stderr.write(
    'workwrapped: platform package workwrapped-' + key + ' is not installed; ' +
      'downloading ' + asset + ' v' + version + ' from ' + base + '\n'
  );

  const sums = parseSums(await downloadText(base + '/SHA256SUMS.txt'));
  const expected = sums.get(asset);
  if (!expected) throw new Error('SHA256SUMS.txt has no entry for ' + asset);

  fs.mkdirSync(dir, { recursive: true });
  const tmp = dest + '.' + process.pid + '.' + Date.now() + '.tmp';
  try {
    const actual = await downloadToFile(base + '/' + asset, tmp);
    if (actual !== expected) {
      throw new Error('checksum mismatch for ' + asset + ': expected ' + expected + ', got ' + actual);
    }
    if (process.platform !== 'win32') fs.chmodSync(tmp, 0o755);
    try {
      fs.renameSync(tmp, dest);
    } catch (e) {
      // Another launcher may have won the race (Windows refuses to replace a running exe).
      if (!fs.existsSync(dest)) throw e;
    }
  } finally {
    try {
      fs.unlinkSync(tmp);
    } catch (_) {
      // already renamed
    }
  }
  process.stderr.write('workwrapped: verified sha256 and cached at ' + dest + '\n');
  return dest;
}

function ensureExecutable(bin) {
  if (process.platform === 'win32') return;
  try {
    fs.accessSync(bin, fs.constants.X_OK);
  } catch (_) {
    try {
      fs.chmodSync(bin, 0o755);
    } catch (_e) {
      // spawn will report EACCES
    }
  }
}

function run(bin, args) {
  ensureExecutable(bin);
  const child = spawn(bin, args, { stdio: 'inherit' });

  // Ctrl+C already reaches the child through the shared terminal / console; the parent
  // only has to stay alive until the child exits. Signals sent to this process alone
  // (kill <pid>, a supervisor stopping npx) are forwarded on Unix.
  const signals =
    process.platform === 'win32' ? ['SIGINT', 'SIGBREAK', 'SIGHUP'] : ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT'];
  const handlers = {};
  for (const sig of signals) {
    handlers[sig] = function () {
      if (process.platform === 'win32' && sig !== 'SIGHUP') return;
      try {
        child.kill(sig);
      } catch (_) {
        // child already gone
      }
    };
    process.on(sig, handlers[sig]);
  }
  const cleanup = function () {
    for (const sig of signals) process.removeListener(sig, handlers[sig]);
  };

  child.on('error', function (err) {
    cleanup();
    process.stderr.write('workwrapped: failed to start ' + bin + ': ' + err.message + '\n');
    process.exit(1);
  });
  child.on('exit', function (code, signal) {
    cleanup();
    if (signal) {
      const num = os.constants.signals[signal];
      process.exitCode = num ? 128 + num : 1;
      if (process.platform !== 'win32') {
        process.kill(process.pid, signal);
        return;
      }
      process.exit(process.exitCode);
    }
    process.exit(code === null ? 1 : code);
  });
}

// Windows Node started from a WSL shell (WSL's PATH resolved `npx` to the Windows one):
// the cwd is a \\wsl.localhost\ or \\wsl$\ UNC path.
function isWindowsNodeInWsl(platform, cwd) {
  if ((platform || process.platform) !== 'win32') return false;
  const dir = String(cwd === undefined ? process.cwd() : cwd).toLowerCase();
  return dir.indexOf('\\\\wsl.localhost\\') === 0 || dir.indexOf('\\\\wsl$\\') === 0;
}

async function main() {
  const args = process.argv.slice(2);
  const key = platformKey();
  if (isWindowsNodeInWsl()) {
    process.stderr.write(
      'workwrapped: Running Windows Node inside WSL: this scans your Windows home. ' +
        'For your Linux home, install Node inside WSL or use install.sh.\n'
    );
  }
  let bin = process.env.WORKWRAPPED_BINARY_PATH || fromPlatformPackage(key);

  if (!bin) {
    if (!PLATFORMS[key]) {
      process.stderr.write(
        'workwrapped: no prebuilt binary for ' + key + '.\n' +
          'Build it from source: cargo install --git https://github.com/' + REPO + '\n'
      );
      process.exit(1);
    }
    try {
      bin = await ensureDownloaded(key, VERSION);
    } catch (err) {
      process.stderr.write(
        'workwrapped: could not get the ' + key + ' binary: ' + err.message + '\n' +
          'Reinstall without omitting optional dependencies (npm i workwrapped), or download it from\n' +
          '  https://github.com/' + REPO + '/releases/tag/v' + VERSION + '\n'
      );
      process.exit(1);
    }
  }
  run(bin, args);
}

module.exports = {
  PLATFORMS,
  platformKey,
  exeName,
  assetName,
  parseSums,
  cacheDir,
  downloadBase,
  ensureDownloaded,
  isWindowsNodeInWsl,
};

if (require.main === module) main();
