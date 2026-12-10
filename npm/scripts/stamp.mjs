#!/usr/bin/env node
// Stamp one version into every npm package.json (main + 6 platform packages) and into
// the main package's optionalDependencies.
//
//   node npm/scripts/stamp.mjs 0.2.0      # explicit
//   node npm/scripts/stamp.mjs v0.2.0     # a leading "v" (git tag) is stripped
//   node npm/scripts/stamp.mjs            # GITHUB_REF_NAME if it is a v* tag, else Cargo.toml's version
//
// Versioning scheme: the package.json files in the repo are kept equal to Cargo.toml's
// version so local `npm pack` testing works. The release workflow always re-stamps from
// the pushed tag (v0.2.0 -> 0.2.0) right before publishing, so the tag is what ships.
import fs from 'node:fs';
import path from 'node:path';
import { MAIN_PACKAGE, NPM_DIR, PLATFORMS, REPO_ROOT } from './platforms.mjs';

function cargoVersion() {
  const toml = fs.readFileSync(path.join(REPO_ROOT, 'Cargo.toml'), 'utf8');
  const m = /^\s*version\s*=\s*"([^"]+)"/m.exec(toml.split(/^\[dependencies\]/m)[0]);
  if (!m) throw new Error('no version in Cargo.toml [package]');
  return m[1];
}

let version = process.argv[2];
if (!version) {
  const ref = process.env.GITHUB_REF_NAME || '';
  version = /^v\d/.test(ref) ? ref : cargoVersion();
}
version = version.replace(/^v/, '');
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error(`stamp: "${version}" is not a semver version`);
  process.exit(1);
}

function update(file, fn) {
  const json = JSON.parse(fs.readFileSync(file, 'utf8'));
  fn(json);
  fs.writeFileSync(file, JSON.stringify(json, null, 2) + '\n');
}

for (const p of PLATFORMS) {
  update(path.join(p.dir, 'package.json'), (j) => {
    j.version = version;
  });
}
update(path.join(NPM_DIR, MAIN_PACKAGE, 'package.json'), (j) => {
  j.version = version;
  j.optionalDependencies = Object.fromEntries(PLATFORMS.map((p) => [p.name, version]));
});
console.log(`stamped ${PLATFORMS.length + 1} packages with version ${version}`);
