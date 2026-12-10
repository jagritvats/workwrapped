// Single source of truth for the npm platform packages and the release assets they wrap.
// The launcher (npm/workwrapped/bin/workwrapped.js) has its own copy of this table;
// npm/test/launcher.test.js fails if the two drift apart.
import { fileURLToPath } from 'node:url';
import path from 'node:path';

export const NPM_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(NPM_DIR, '..');
export const MAIN_PACKAGE = 'workwrapped';

/** key = `${process.platform}-${process.arch}`, target = Rust triple used in the release asset name. */
export const PLATFORMS = [
  { key: 'win32-x64', os: 'win32', cpu: 'x64', target: 'x86_64-pc-windows-msvc' },
  { key: 'win32-arm64', os: 'win32', cpu: 'arm64', target: 'aarch64-pc-windows-msvc' },
  { key: 'linux-x64', os: 'linux', cpu: 'x64', target: 'x86_64-unknown-linux-musl' },
  { key: 'linux-arm64', os: 'linux', cpu: 'arm64', target: 'aarch64-unknown-linux-musl' },
  { key: 'darwin-x64', os: 'darwin', cpu: 'x64', target: 'x86_64-apple-darwin' },
  { key: 'darwin-arm64', os: 'darwin', cpu: 'arm64', target: 'aarch64-apple-darwin' },
].map((p) => {
  const ext = p.os === 'win32' ? '.exe' : '';
  return {
    ...p,
    // npm's spam filter rejected the unscoped Windows x64 name, so that one ships scoped.
    name: p.key === 'win32-x64' ? `@jagritvats/workwrapped-${p.key}` : `workwrapped-${p.key}`,
    dir: path.join(NPM_DIR, `workwrapped-${p.key}`),
    exe: `workwrapped${ext}`,
    asset: `workwrapped-${p.target}${ext}`,
  };
});
