# workwrapped

**Your developer year, wrapped. In about 10 seconds. 100% on your machine.**

```sh
npx workwrapped
```

That's it. It scans your laptop, coding agents (Claude Code, Codex, OpenCode, Gemini), local git repos and hardware logs for a few seconds, writes a single-file HTML story deck and opens it. Nothing leaves your machine: no account, no telemetry, no network calls.

```sh
npx workwrapped demo        # synthetic deck, no real data needed
npx workwrapped scan        # full scan, no time limit
npx workwrapped --redact    # anonymize names, URLs and queries
npx workwrapped --help
```

Install it for good with `npm i -g workwrapped`, then just run `workwrapped`.

## How the npm package works

`workwrapped` is a native Rust binary. npm installs only the build for your platform through an optional dependency (`workwrapped-win32-x64`, `-win32-arm64`, `-linux-x64`, `-linux-arm64`, `-darwin-x64`, `-darwin-arm64`); this package is a tiny Node launcher that runs it.

If the platform package is missing (for example `--omit=optional`), the launcher downloads the same version from the [GitHub release](https://github.com/jagritvats/workwrapped/releases), checks it against `SHA256SUMS.txt` and caches it in `~/.cache/workwrapped` (`%LOCALAPPDATA%\workwrapped\cache` on Windows).

Environment overrides: `WORKWRAPPED_BINARY_PATH` (use this binary), `WORKWRAPPED_CACHE_DIR`, `WORKWRAPPED_DOWNLOAD_BASE` (mirror of the release assets).

Other install options (curl/PowerShell one-liners, direct downloads, `cargo install`): see the [main README](https://github.com/jagritvats/workwrapped#install).

MIT licensed.
