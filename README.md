# workwrapped

[![npm](https://img.shields.io/npm/v/workwrapped?logo=npm&color=cb3837)](https://www.npmjs.com/package/workwrapped)
[![GitHub release](https://img.shields.io/github/v/release/jagritvats/workwrapped?logo=github)](https://github.com/jagritvats/workwrapped/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

**Your developer year, wrapped. In about 10 seconds. 100% on your machine.**

[npm](https://www.npmjs.com/package/workwrapped) · [Leaderboard](https://wrapped.crossroom.dev) · [Demo deck](https://wrapped.crossroom.dev/demo/) · [Releases](https://github.com/jagritvats/workwrapped/releases/latest)

Spotify Wrapped, but for the stuff you actually did all year: the prompts you yelled at your coding agents, the weekend startups you abandoned, the 3 AM commits, the job boards you browsed on company time, and the uptime streak your laptop is still recovering from. You get a terminal recap and a single-file HTML story deck you can screenshot and share.

Nothing leaves your machine. No account, no daemon, no telemetry.

<p align="center">
  <img src="docs/screenshots/wrapped-archetype.png" width="200" alt="Finale slide: your 2026 archetype, The Polite-Turned-Ferocious Prompt Commander, with an archetype blend and tier badges">
  <img src="docs/screenshots/wrapped-politeness-decay.png" width="200" alt="Act II slide: the politeness decay curve, polite vs rage prompts month by month">
  <img src="docs/screenshots/wrapped-dev-graveyard.png" width="200" alt="Act III slide: the dev graveyard, abandoned weekend startups, oldest git stash and dead build artifacts">
  <img src="docs/screenshots/wrapped-receipt.png" width="200" alt="Finale slide: receipt-style summary card with a QR code">
</p>

<details>
<summary><b>The terminal recap</b></summary>
<br>
<p align="center">
  <img src="docs/screenshots/terminal-recap.png" width="820" alt="Colored terminal recap: headline, also-this-year stats, Act I laptop forensics and Act II agent therapy with politeness decay bars">
</p>
</details>

<sub>Screenshots use `workwrapped demo`, fictional data. Try it yourself: `npx workwrapped demo`.</sub>

## Install

No install needed if you have Node.js 16+ ([workwrapped on npm](https://www.npmjs.com/package/workwrapped)):

```sh
npx workwrapped
```

Or keep it around:

```sh
npm i -g workwrapped
workwrapped
```

The npm package ships prebuilt native binaries for Windows (x64, ARM64), Linux (x64, ARM64; static, any distro) and macOS (Intel, Apple Silicon); npm only downloads the one for your machine.

On WSL, `npx` must come from a Node installed *inside* WSL: if it resolves to Windows' Node, you get the Windows binary scanning your Windows home. Install Node in WSL or use `install.sh`.

Without Node:

```sh
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.ps1 | iex
```

Both scripts install a single binary (`~/.local/bin` or `%LOCALAPPDATA%\Programs\workwrapped`) after checking its SHA-256. Pin a version with `WORKWRAPPED_VERSION=v0.2.5` (or `0.2.1`). If the checksum can't be downloaded the install aborts; set `WORKWRAPPED_SKIP_CHECKSUM=1` to override.

Or grab a binary straight from [Releases](https://github.com/jagritvats/workwrapped/releases/latest): `workwrapped-<target>` for `x86_64-pc-windows-msvc.exe`, `aarch64-pc-windows-msvc.exe`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin` and `aarch64-apple-darwin`, each with a `.sha256` (plus `SHA256SUMS.txt` for all of them). Rename it to `workwrapped`, `chmod +x` it and put it on your `PATH`.

Or build it with Rust: `cargo install --git https://github.com/jagritvats/workwrapped`

## Run it

```sh
workwrapped
```

That's it. It finds your sources on its own, scans for a few seconds (hard cap: about 8), writes `workwrapped-2026.html` to the current folder (or your home folder if that isn't writable) and opens it.

```
  workwrapped · your 2026, scanned 100% locally

  ✔ Act I   Laptop Forensics  52,310 visits · 214 job-board peeks on the clock 👀  0.4s
  ✔ Act II  Agent Therapy     4,812 prompts · 1,307 angry 😬  2.2s
  ✔ Act III Dev Graveyard     87 repos · 2,941 commits · 9 abandoned 🪦  3.1s
  ✔ Act IV  Hardware Torture  41-day uptime streak · 6 crashes 🔥  1.4s

  ✨ Your 2026 is wrapped: 🌙 The Vibe Architect (3.1s)
  → /home/you/workwrapped-2026.html
```

If an act runs out of time it keeps whatever it already found and says so. Want everything, however long it takes? `workwrapped scan`.

No real data handy? `workwrapped demo -o demo.html --open` builds a full synthetic deck.

## The 4 acts

| Act | What it digs up | Where it looks |
|---|---|---|
| **I. Laptop Forensics** | Job hunting during work hours, the 2 PM shopping peak, bookmarks you never opened, `Resume_FINAL_v2 (3).pdf`, screenshot hoarding, your hourly rhythm | Chrome / Edge / Brave / Arc / Firefox / Safari history (read from temp copies), bookmarks, Downloads & Desktop |
| **II. Agent Therapy** | Prompt count, rage vs. please, the month politeness died, "You're absolutely right!" count, longest retry loop, zombie MCP servers, most fought-over file | Claude Code, Codex CLI, OpenCode, Gemini CLI / Antigravity transcripts + MCP configs |
| **III. Dev Graveyard** | Weekend startups dead within 72h, the oldest `git stash`, commit messages descending into madness, 3 AM commits, `gti` typos, `push --force` and `rm -rf` counts, GB of dead `node_modules`/`target` | Local `.git` repos + shell history (PowerShell, zsh, bash, fish) |
| **IV. Hardware Torture** | Longest uptime streak, crashes, sleep/wake cycles, the latest lid close, search amnesia ("git undo last commit" × 19), rabbit holes, meeting hours from `.ics` exports | OS power/event logs, browser searches, `.ics` files |

## Custom cover line (hooks)

The deck opens on one big sentence. Write your own with `{variables}` (numbers only, never names):

```sh
workwrapped --hook "I sent {prompts} prompts and said please {polite_prompts} times"
WORKWRAPPED_HOOK="..." workwrapped            # same thing via env
workwrapped hooks                             # list every variable, with demo values
workwrapped hooks --hook "..."                # preview a template against the demo data
```

Works with `scan` and `demo` too.

## Leaderboard

The deck can post a **PII-free share card** (archetype, scores, numeric metrics, your rendered hook) to a leaderboard. Nothing is posted unless you click the button. Point it at a server with:

```sh
WORKWRAPPED_LEADERBOARD_URL=https://your-leaderboard.example workwrapped
```

With no URL set, the button is hidden.

## Privacy

- Everything runs locally. The tool makes no network calls; the HTML deck is a single offline file with no fonts, scripts or CDNs.
- Browser databases are copied to a temp folder and read from there, never opened in place.
- `--redact` anonymizes repo names, filenames, URLs, search queries and meeting titles across the terminal, JSON and HTML output. The deck also has a live **Privacy Shield** (`P`).
- The leaderboard share card contains numbers, fixed labels and your hook text only: no paths, hostnames, repo names, domains or queries.

## The story deck

- 9:16 story slides: cover, Acts I–IV, archetype finale and a receipt-style summary card.
- One-click **1080×1920 PNG export** for Stories, Reels, X or LinkedIn.
- **Privacy Shield** (`P`) masks names live, in exported PNGs too.
- Offline procedural soundtrack (`M`) that changes per act.

## All the flags

```
workwrapped [COMMAND] [OPTIONS]

Commands:
  (none)   quick, time-boxed scan: auto-discover, write the deck, open it, short recap
  scan     full scan with no time limit (unless --quick / --budget)
  demo     synthetic showcase report
  hooks    list --hook template variables

Options:
  -o, --html <PATH>       where to write the HTML deck (quick mode default: ./workwrapped-<year>.html)
      --open / --no-open  open the deck or not (quick mode opens by default; env WORKWRAPPED_NO_OPEN=1)
      --quick             time-boxed scan with auto-discovered sources (`scan --quick`)
      --budget <SECS>     scan time budget (quick default 7)
      --hook <TEMPLATE>   custom cover line (env WORKWRAPPED_HOOK)
      --dev-root <DIR>    folders with git repos (repeatable; default: auto-discovered)
      --ics <PATH>        .ics files or folders (repeatable; default: recent exports in Downloads)
      --browser-path <P>  explicit browser History / places.sqlite files or profile folders
      --act <ACT>         only run some acts: laptop, agents, graveyard, torture (repeatable)
      --year <YEAR>       year to wrap (default: the current year)
      --redact            anonymize names in all output
      --json              machine-readable report on stdout (loader goes silent)
      --summary           full terminal recap instead of the short one
      --no-color          no ANSI colors (NO_COLOR is honored too)
```

Examples:

```sh
workwrapped scan --dev-root ~/work --ics ~/Downloads/calendar.ics --redact -o wrapped.html
workwrapped scan --act agents --act graveyard --json > report.json
workwrapped --budget 20          # quick mode, but give it more time
```

## Build from source

```sh
cargo build --release
cargo test
```

The quick scan uses Python's built-in `sqlite3` (or the `sqlite3` CLI) to read browser history when available; without either, Act I and the search stats are skipped.

## License

MIT
