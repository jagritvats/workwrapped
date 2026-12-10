# WorkWrapped leaderboard

A small Cloudflare Worker + D1 app the WorkWrapped story deck can share to.

- **Share cards**: `POST /api/cards` stores a PII-free `SharePayload` and returns a public
  link like `https://<host>/c/Xk3...`. The card page has Open Graph and Twitter meta, so links
  unfurl with a 1200×630 image.
- **Public leaderboard** at `/`. It lists cards put on the board one of two ways:
  - **Anonymously** (`POST /api/cards/:id/list` with the deck's delete token): shown as
    "Anonymous" with the archetype emoji, no avatar.
  - **Claimed through GitHub**: shown as `@login` with a ✓ verified badge, one per GitHub user
    per year (the latest claim wins). Claiming an anonymous card upgrades it.

  `?verified=1` (the "Verified only" toggle, a plain link) shows only GitHub entries. Tabs:
  Chaos score, Rage prompts, Est. spend, Abandoned side projects, Uptime days, Agent-commit %,
  Late-night commits. A stat line under the hero ("12,345 devs wrapped in 2026 · 1,234 on the
  board") and a "Who's who" archetype split below the board come from the global counters.
- **Global counters** (`counters` table, per year): cards created, per archetype, and how many
  are on the board (GitHub / anonymous). They count every card ever wrapped, listed or not, and
  only an owner's DELETE takes a card back out: the 30-day expiry never decrements them.
- **GitHub claim** (optional) uses OAuth with no scopes. When the secrets aren't set, claim
  links show a friendly "public board not configured" page and everything else still works.

No frameworks, no third-party scripts, no runtime dependencies. The bundle is about
20 KiB gzipped.

## Layout

```
src/index.js       router + handlers
src/validate.js    strict SharePayload validation/sanitization (copy of SHARE_METRIC_KEYS)
src/png.js         og_png validation (PNG signature, IHDR 1200x630, <=400 KB, metadata stripped)
src/pages.js       card page, leaderboard, message pages (all output escaped)
src/html.js        escaping, CSP headers, shared CSS + ~1 KB client script
src/db.js          all D1 SQL
src/github.js      OAuth helpers
src/config.js      repo URL / install command, archetypes, metric caps, leaderboard tabs
migrations/        D1 schema
public/            default-og.png (fallback social image), favicon.svg
scripts/           default-og.html + render script that produced public/default-og.png
test/unit/         node:test unit tests (validation, PNG, escaping, ids/cookies)
test/smoke.mjs     end-to-end test against `wrangler dev --local`
test/seed.mjs      fills a local board with fictional claimed cards
test/sample-share.json  sample payload matching the Rust contract
```

## Local development

Requires Node 20+.

```sh
cd leaderboard
npm install
cp .dev.vars.example .dev.vars        # sets APP_SECRET for local use
npm run dev                           # applies D1 migrations locally, then wrangler dev --local
# -> http://127.0.0.1:8787
```

To fill a local board with demo data, turn on the test-only claim route and seed it:

```sh
npx wrangler dev --local --var ENABLE_TEST_ROUTES:1
node test/seed.mjs http://127.0.0.1:8787
```

To post the sample card by hand:

```sh
curl -s -X POST http://127.0.0.1:8787/api/cards -H 'content-type: application/json' \
  --data "{\"card\": $(cat test/sample-share.json)}"
```

### Tests

```sh
npm test        # unit tests (node:test, no extra deps)
npm run smoke   # starts wrangler dev --local on a throwaway D1 (port 8799, or SMOKE_PORT), runs end-to-end checks, stops it
```

The smoke test checks these:

- CORS works with `Origin: null`.
- Creating a card works, with and without `og_png`.
- Invalid payloads get a 400 and oversized bodies get a 413.
- The card page has OG/Twitter meta and a CSP header, and text is escaped.
- `og.png` serves the uploaded image with its metadata stripped, or falls back to the default.
- The board leaves out unclaimed cards.
- Anonymous listing: `/list` needs the delete token (bad token 404), is idempotent, shows the
  card as "Anonymous" on the board but not under `?verified=1`, the card page says "On the
  2022 board anonymously", `/unlist` takes it off, and `/api/stats` counts follow
  create / list / unlist / delete.
- Claim links show the "not configured" page when there are no OAuth secrets.
- A simulated claim works through `POST /__test/claim`. That route only exists when
  `ENABLE_TEST_ROUTES=1` and never calls GitHub.
- The confirmation page (`GET /__test/pending`, test-only, renders what the OAuth callback
  would) lists nothing until the form is POSTed with its CSRF token, and works once.
- Past the daily image byte budget a card is still created, with the default image.
- Worker responses send HSTS; `/demo/` and `/favicon.svg` get the `public/_headers` headers.
- A card can't be claimed by a second account.
- A GitHub user gets one listed card per year.
- Unlist and delete need the delete token.
- A payload full of free text (hook, metric label/display, badge, agent, tier) is accepted, but
  none of that text shows up on the card page, its OG/Twitter meta, `/api/leaderboard` or the
  board. A card inserted straight into D1 under the old, looser rules renders clean too.
- The per-IP rate limit returns 429.

## API

All `/api/*` responses send `Access-Control-Allow-Origin: *`. That includes `Origin: null`,
because the deck is usually opened from `file://`. No credentials or cookies are involved.

### `POST /api/cards`

```json
{ "card": { "schema": 1, "year": 2026, "archetype_title": "...", ... }, "og_png": "data:image/png;base64,..." }
```

- The body can be at most 600 KB, or you get a 413.
- `card` must be a `SharePayload` (see `src/model.rs`). These fields are rejected with a 400
  when they're wrong:
  - `schema` must be exactly `1`.
  - `year` must be an integer from 2020 to 2100.
  - `archetype_title` must be one of the 6 known titles.
  - `chaos_score` and `caffeine_index` must be numbers. They're clamped to 0..100.
- Nothing the client typed is stored or shown. The board carries stats only:
  - `hook` is ignored. The card's headline is generated on the server from the stored
    metrics with a few fixed templates (e.g. "7,676 prompts to coding agents. 2,188 of them in
    rage."). It is also the page, `og:description` and `twitter:description` text.
  - Metrics: only keys in `SHARE_METRIC_KEYS` (mirrored from `src/model.rs`) with a finite value
    within that key's cap. Only `key` and `value` are read; the label and display string
    ("Est. token spend", "$8,360") are rendered by the server from `METRICS` in `src/config.js`.
  - Tiers must be an exact `(metric, tier)` pair from `TIER_NAMES`, badges an exact title from
    `BADGE_TITLES`, agents a name from `KNOWN_AGENTS` (all mirrored from `src/model.rs` and
    compared by unit tests). Anything else is dropped.
  - Every emoji (archetype, mix, tier, badge) is the canonical one from `src/config.js`; the
    client's emoji are ignored.
- Stored cards are re-validated with the same rules every time they're rendered, so a card
  stored under older, looser rules shows only whitelisted data.
- `og_png` is optional. It's ignored unless it is a PNG of exactly 1200×630 and at most
  400 KB. Text, EXIF and unknown chunks are removed before it's stored.
- Each network can create `RATE_LIMIT_CARDS_PER_HOUR` cards per hour (default 20). A network
  is one IPv4 address or one IPv6 /64. Over that you get a 429.
- Global daily budgets (UTC day, both wrangler vars): past `GLOBAL_CARDS_PER_DAY` (default
  20,000) new cards get a 503 with a friendly `error` and `Retry-After`; past
  `GLOBAL_OG_BYTES_PER_DAY` (default 300 MiB) of stored images, cards are still created but
  get the default OG image (`"og_image": "default"`).
- Cards nobody claims with GitHub or lists anonymously are deleted 30 days after they're
  created (daily cron, `scheduled()` in `src/index.js`). Claimed and anonymously listed cards
  stay until their owner unlists or deletes them (an unlisted unclaimed card falls back under
  the 30-day rule). Expiry never changes the counters.

Response `201`:

```json
{ "id": "Xk3pQ7mZr2Ta",
  "url": "https://<host>/c/Xk3pQ7mZr2Ta",
  "claim_url": "https://<host>/auth/github?card=Xk3pQ7mZr2Ta&token=<claim token>",
  "delete_token": "<keep this>",
  "og_image": "uploaded" | "default" }
```

Only SHA-256 hashes of the claim and delete tokens are stored.

### `POST /api/cards/:id/list`, `POST /api/cards/:id/unlist` and `DELETE /api/cards/:id`

All three need the delete token, sent as `Authorization: Bearer <delete_token>` or in the JSON
body as `{ "delete_token": "..." }`.

- **List** puts the card on its year's board anonymously. It's idempotent and answers
  `{ "ok": true, "id", "year", "listed": "anonymous", "verified": false }`. A card already
  claimed with GitHub stays claimed (`"listed": "github", "verified": true`); a claimed card
  that was unlisted gets a 409 (claim it again instead). Each network can make
  `ANON_LISTS_PER_DAY` (default 5) new anonymous listings per UTC day (429 past that);
  re-listing an already listed card doesn't count.
- **Unlist** takes the card off the board (GitHub or anonymous) but keeps its link working.
- **Delete** removes the card and its image, and takes it out of the counters.

List and unlist share a per-network limit of 60 calls an hour. An unknown card and a bad token
both get the same 404 (`"not found or bad token"`); an unknown route answers `"not found"`,
which is how the deck tells an older server without `/list` apart.

### `GET /api/leaderboard?year=2026[&verified=1]`

Returns the board as JSON: GitHub-claimed and anonymous entries (only GitHub ones with
`verified=1`), plus the board's archetype counts. Each entry has `verified` (boolean);
anonymous entries have `login` and `avatar` set to `null`. Cached 30 s.

### `GET /api/stats?year=2026`

The year's global counters, cached 60 s:

```json
{ "year": 2026, "cards_total": 12345, "on_board": 1234, "listed_github": 1000, "listed_anon": 234,
  "archetypes": [{ "title": "The 2 AM Vibe-Architect", "emoji": "🌙", "n": 2400, "pct": 19.4 }, ...] }
```

`cards_total` and `archetypes` count every card created that year (listed or not, expired or
not) minus cards their owner deleted; `on_board` is what's listed right now.

### Pages

| Path | What |
| --- | --- |
| `GET /` | The leaderboard. `?year=` picks the year (default: current UTC year), `?verified=1` shows GitHub-verified entries only. Tabs switch without a reload and work without JS too (`#rage` etc.). |
| `GET /c/:id` | The receipt-style card page, with OG/Twitter meta. `noindex` until the card is claimed and listed. An anonymously listed card says "On the 2026 board anonymously" and points the owner to the GitHub claim in their deck (the page has no claim token). |
| `GET /c/:id/og.png` | The social image: the uploaded PNG if there is one, else `public/default-og.png`. |
| `GET /auth/github?card=&token=` | Starts a claim. Checks the token, sets a signed HttpOnly state cookie and redirects to GitHub. |
| `GET /auth/github/callback` | Checks the state, exchanges the code, reads the GitHub `login`, `id` and `avatar_url`, and shows a confirmation page ("Put this card on the board as @login?"). Nothing is claimed yet. |
| `POST /auth/github/confirm` | The confirmation form. Needs the pending-claim cookie, its CSRF token and a same-origin request. Lists the card, then redirects to `/c/:id?claimed=1`. |
| `GET /auth/github/cancel` | Drops the pending claim and goes back to the card. |

## The OG image

The server doesn't render images. `og.png` serves the PNG the deck uploads (`og_png`), and
falls back to a static branded PNG. Why server-side rendering (satori + resvg-wasm or
`workers-og`) was ruled out:

- **Bundle size.** resvg-wasm is about 2.5 MB and yoga is about 90 KB. On top of that you
  need a bundled TTF font plus emoji images. That's close to the Free plan's 3 MB limit, and
  the emoji images would have to come from a third party at runtime.
- **CPU time.** Rasterizing a 1200×630 image takes tens to hundreds of ms of CPU. The Free
  plan allows 10 ms per request, so this needs a paid plan and makes cache misses slow.
- **It's redundant.** The deck already draws its share card on a `<canvas>` locally, so the
  browser can upload a pixel-perfect image of exactly what the user saw.

So the Worker stays about 20 KiB, unfurls are a single D1 read, and nothing is rendered on the
server. The uploaded PNG is stored as a D1 BLOB in its own table. D1 rows can be up to 2 MB
and images are capped at 400 KB. To use R2 later instead, swap `getImage`/`insertCard` in
`src/db.js`. If a card has no image, the default PNG (`public/default-og.png`, made from
`scripts/default-og.html`) is used.

## Security and privacy

- **No raw IPs are stored.** Rate-limit keys are `HMAC(APP_SECRET, scope|network|hour)`
  (network = IPv4 address or IPv6 /64). Rows expire after an hour and are cleaned up on
  each write.
- **Escaping and CSP.** Everything is escaped on output. HTML pages send a strict CSP:
  - `default-src 'none'`
  - scripts and `<style>` only with a per-response nonce
  - images only from self and `avatars.githubusercontent.com`
  - `frame-ancestors 'none'`

  They also send `nosniff`, a referrer policy and a permissions policy. Every Worker
  response sends `Strict-Transport-Security: max-age=31536000; includeSubDomains`. There
  are no third-party scripts or fonts.
- **Static files** (`/demo/`, `/default-og.png`, `/favicon.svg`) get their headers from
  `public/_headers`: `nosniff`, `Referrer-Policy: no-referrer`, HSTS, and a CSP for the demo
  deck (`default-src 'none'`, inline script/style allowed there only, `img-src data: blob:`,
  `connect-src https://wrapped.crossroom.dev`).
- Cloudflare Web Analytics, if turned on for the zone, injects
  `static.cloudflareinsights.com/beacon.min.js`. The CSP blocks it on purpose (one console
  error); turn the zone setting off rather than loosening the CSP.
- **Cards are re-validated when they're read**, not only when they're written.
- **OAuth.** The state is random and the cookie is HMAC-signed, HttpOnly, SameSite=Lax,
  limited to `/auth/github` and valid for 10 minutes. No scope is requested, so the app gets
  only public profile data. The GitHub access token is never stored.
- **Claims need a confirmation click.** Someone could send you their claim link, and if
  you've authorized the app before, GitHub redirects straight back. So the callback doesn't
  claim anything. It stores the pending claim (card, token, GitHub user) in an HMAC-signed
  cookie (HttpOnly, Secure, SameSite=Strict, `/auth/github`, 10 minutes) and shows "Put this
  card on the board as @login?" with a preview. The form's CSRF token is
  `HMAC(APP_SECRET, nonce from that cookie)`, the POST must be same-origin, and each
  confirmation works once.
- **Claims.** A card that's already claimed can't be claimed by a different GitHub account.
  Claiming a new card for the same year unlists the old one in the same transaction, and a
  partial unique index enforces one listed card per user per year.
- **Uploaded images aren't moderated.** They only show on that card's own page and unfurls,
  never on the board. If abuse happens, delete the card's row in D1.

## Deploy

Run all of this from `leaderboard/`, logged in to your own account (`npx wrangler login`).

1. **Create the D1 database** and paste the printed `database_id` into `wrangler.jsonc`, in
   place of the zeros placeholder:
   ```sh
   npx wrangler d1 create workwrapped-leaderboard
   ```
2. **Apply the migrations:**
   ```sh
   npm run db:migrate:remote      # wrangler d1 migrations apply workwrapped-leaderboard --remote
   ```
3. **Set the app secret.** It must be at least 16 characters. Use a long random value, for
   example `openssl rand -base64 32`:
   ```sh
   npx wrangler secret put APP_SECRET
   ```
4. **Deploy once** to get your domain (`https://workwrapped-leaderboard.<you>.workers.dev`),
   or attach a custom domain:
   ```sh
   npm run deploy
   ```
   If the Worker sits behind a proxy and request URLs don't show the public host, set
   `PUBLIC_ORIGIN` in `wrangler.jsonc`.
5. **Optional: enable GitHub claims.**
   1. Create an OAuth App at <https://github.com/settings/developers> → *New OAuth App*:
      - Homepage URL: `https://<your-worker-domain>/`
      - Authorization callback URL: `https://<your-worker-domain>/auth/github/callback`
   2. Store its credentials and redeploy:
      ```sh
      npx wrangler secret put GITHUB_CLIENT_ID
      npx wrangler secret put GITHUB_CLIENT_SECRET
      npm run deploy
      ```
   Without these two secrets the board stays empty, and claim links explain that the public
   board isn't configured.

Never set `ENABLE_TEST_ROUTES` in production. It only exists for `wrangler dev`.

## Pointing the CLI at it

The deck's "Post to leaderboard" button only appears when the CLI knows the URL (see
`src/links.rs`). You can set it at build time:

```sh
WORKWRAPPED_LEADERBOARD_URL=https://workwrapped.crossroom.dev cargo build --release
```

or at runtime with the same variable:

```sh
WORKWRAPPED_LEADERBOARD_URL=http://127.0.0.1:8787 workwrapped demo -o demo.html
```

The deck sends `POST {url}/api/cards` with `{ card: report.share, og_png? }`. It shows the
user `url` to share and three choices: "Post publicly with GitHub" (`claim_url`), "Post
anonymously" (`POST /api/cards/:id/list` with the stored `delete_token`, undo = `/unlist`) and
"Keep unlisted". It keeps `delete_token` so the user can remove the card later. Against a
server without `/list` it shows "Anonymous posting isn't available on this leaderboard".

If you fork the project, change the repo URL and install command in `src/config.js` (`PROJECT`).
