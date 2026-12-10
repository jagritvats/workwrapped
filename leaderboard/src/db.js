// @ts-check
// D1 access. All SQL lives here.

import { ARCHETYPE_BY_TITLE, ARCHETYPES, BOARD_LIMIT, CATEGORIES } from "./config.js";
import { boardColumns } from "./validate.js";

/**
 * @typedef {{ DB: D1Database, ASSETS?: { fetch: typeof fetch }, APP_SECRET?: string,
 *   GITHUB_CLIENT_ID?: string, GITHUB_CLIENT_SECRET?: string, PUBLIC_ORIGIN?: string,
 *   RATE_LIMIT_CARDS_PER_HOUR?: string, GLOBAL_CARDS_PER_DAY?: string, GLOBAL_OG_BYTES_PER_DAY?: string,
 *   ANON_LISTS_PER_DAY?: string, ENABLE_TEST_ROUTES?: string }} Env
 * @typedef {import("./validate.js").Card} Card
 * @typedef {{ id: string, year: number, archetype_title: string, payload: string, created_at: number,
 *   claim_hash: string, delete_hash: string, has_image: number, gh_id: number | null,
 *   gh_login: string | null, gh_avatar: string | null, claimed_at: number | null, listed: number,
 *   listed_anon: number, listed_at: number | null }} CardRow
 */

const now = () => Math.floor(Date.now() / 1000);

// ---------------------------------------------------------------------------
// Counters (table `counters`, see migrations/0002). Every change is a statement inside the same
// D1 batch (= transaction) as the card write it describes, and is computed from the card rows
// in that transaction, so the numbers stay exact under concurrent requests.
// ---------------------------------------------------------------------------

const UPSERT = `ON CONFLICT (year, key) DO UPDATE SET n = n + excluded.n`;

/** Adds `delta` to one counter. @param {Env} env @param {number} year @param {string} key @param {number} delta */
function bump(env, year, key, delta) {
  return env.DB.prepare(`INSERT INTO counters (year, key, n) VALUES (?, ?, ?) ${UPSERT}`).bind(year, key, delta);
}

/**
 * Adds `delta` to `key` (a SQL expression over the card row, e.g. a string literal) for every
 * card matching `where`. Matches nothing -> changes nothing. (`WHERE` is required by SQLite's
 * upsert-after-SELECT grammar.)
 * @param {Env} env @param {string} keyExpr @param {number} delta @param {string} where @param {unknown[]} args
 */
function bumpWhere(env, keyExpr, delta, where, args) {
  return env.DB.prepare(
    `INSERT INTO counters (year, key, n)
       SELECT year, ${keyExpr}, ${delta} * COUNT(*) FROM cards WHERE ${where} GROUP BY year, ${keyExpr}
     ${UPSERT}`
  ).bind(...args);
}

/**
 * @param {Env} env
 * @param {{ id: string, card: Card, claimHash: string, deleteHash: string, png: Uint8Array | null }} p
 */
export async function insertCard(env, p) {
  const cols = boardColumns(p.card);
  const stmts = [
    env.DB.prepare(
      `INSERT INTO cards (id, year, archetype_title, payload, created_at, claim_hash, delete_hash, has_image,
         chaos_score, rage_prompts, spend_usd, abandoned_startups, uptime_days, agent_commit_pct, late_night_commits)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`
    ).bind(
      p.id, p.card.year, p.card.archetype_title, JSON.stringify(p.card), now(), p.claimHash, p.deleteHash,
      p.png ? 1 : 0, cols.chaos_score, cols.rage_prompts, cols.spend_usd, cols.abandoned_startups,
      cols.uptime_days, cols.agent_commit_pct, cols.late_night_commits
    ),
  ];
  if (p.png) stmts.push(env.DB.prepare(`INSERT INTO card_images (card_id, png) VALUES (?, ?)`).bind(p.id, p.png));
  stmts.push(bump(env, p.card.year, "cards_total", 1), bump(env, p.card.year, `archetype:${p.card.archetype_title}`, 1));
  await env.DB.batch(stmts);
}

/** @param {Env} env @param {string} id @returns {Promise<CardRow | null>} */
export async function getCard(env, id) {
  return env.DB.prepare(`SELECT * FROM cards WHERE id = ?`).bind(id).first();
}

/** @param {Env} env @param {string} id @returns {Promise<Uint8Array | null>} */
export async function getImage(env, id) {
  const row = await env.DB.prepare(`SELECT png FROM card_images WHERE card_id = ?`).bind(id).first();
  if (!row || !row.png) return null;
  // D1 returns BLOBs as number[] (or ArrayBuffer in some runtimes); both convert the same way.
  return new Uint8Array(/** @type {any} */ (row.png));
}

/**
 * Lists the card under a GitHub user; unlists that user's other card for the same year so the
 * board keeps one entry per user per year (latest claim wins). An anonymously listed card is
 * upgraded (claim wins). Atomic (D1 batch = transaction), counters included.
 * @param {Env} env @param {CardRow} card @param {{ id: number, login: string, avatar: string }} gh
 */
export async function claimCard(env, card, gh) {
  const t = now();
  await env.DB.batch([
    // The user's previous listed card for the year leaves the board.
    bumpWhere(env, "'listed_github'", -1, `gh_id = ? AND year = ? AND id != ? AND listed = 1`, [gh.id, card.year, card.id]),
    env.DB.prepare(`UPDATE cards SET listed = 0 WHERE gh_id = ? AND year = ? AND id != ?`).bind(gh.id, card.year, card.id),
    // This card: anonymous -> verified, or unlisted -> verified (already listed: no change).
    bumpWhere(env, "'listed_anon'", -1, `id = ? AND listed = 0 AND listed_anon = 1`, [card.id]),
    bumpWhere(env, "'listed_github'", 1, `id = ? AND listed = 0`, [card.id]),
    env.DB.prepare(
      `UPDATE cards SET gh_id = ?, gh_login = ?, gh_avatar = ?, claimed_at = ?, listed = 1, listed_anon = 0,
         listed_at = CASE WHEN listed = 1 THEN listed_at ELSE ? END
       WHERE id = ?`
    ).bind(gh.id, gh.login, gh.avatar, t, t, card.id),
  ]);
}

/**
 * Puts an unclaimed card on its year's board anonymously. No-op when it's already listed
 * anonymously or claimed with GitHub (claim wins). Returns true when this call listed it.
 * @param {Env} env @param {string} id
 */
export async function listCardAnon(env, id) {
  const cond = `id = ? AND gh_id IS NULL AND listed = 0 AND listed_anon = 0`;
  const res = await env.DB.batch([
    bumpWhere(env, "'listed_anon'", 1, cond, [id]),
    env.DB.prepare(`UPDATE cards SET listed_anon = 1, listed_at = ? WHERE ${cond}`).bind(now(), id),
  ]);
  return Number(res[1]?.meta?.changes ?? 0) > 0;
}

/** Takes the card off the board (GitHub or anonymous); the link keeps working. @param {Env} env @param {string} id */
export async function unlistCard(env, id) {
  await env.DB.batch([
    bumpWhere(env, "'listed_github'", -1, `id = ? AND listed = 1`, [id]),
    bumpWhere(env, "'listed_anon'", -1, `id = ? AND listed = 0 AND listed_anon = 1`, [id]),
    env.DB.prepare(`UPDATE cards SET listed = 0, listed_anon = 0 WHERE id = ?`).bind(id),
  ]);
}

/** Owner delete (delete token): the only path that takes a card back out of the counters. @param {Env} env @param {string} id */
export async function deleteCard(env, id) {
  await env.DB.batch([
    bumpWhere(env, "'cards_total'", -1, `id = ?`, [id]),
    bumpWhere(env, "'archetype:' || archetype_title", -1, `id = ?`, [id]),
    bumpWhere(env, "'listed_github'", -1, `id = ? AND listed = 1`, [id]),
    bumpWhere(env, "'listed_anon'", -1, `id = ? AND listed = 0 AND listed_anon = 1`, [id]),
    env.DB.prepare(`DELETE FROM card_images WHERE card_id = ?`).bind(id),
    env.DB.prepare(`DELETE FROM cards WHERE id = ?`).bind(id),
  ]);
}

/**
 * The year's counters, shaped for the home page and /api/stats. Archetypes are whitelisted and
 * listed in config order with their share of all cards (not just listed ones).
 * @param {{ key: string, n: number }[]} rows @param {number} year
 */
export function shapeStats(rows, year) {
  /** @type {Map<string, number>} */
  const m = new Map(rows.map((r) => [String(r.key), Math.max(0, Number(r.n) || 0)]));
  const cards = m.get("cards_total") ?? 0;
  const github = m.get("listed_github") ?? 0;
  const anon = m.get("listed_anon") ?? 0;
  const archetypes = ARCHETYPES.map((a) => {
    const n = m.get(`archetype:${a.title}`) ?? 0;
    return { title: a.title, short: a.short, emoji: a.emoji, color: a.color, n, pct: cards ? Math.round((n / cards) * 1000) / 10 : 0 };
  });
  return { year, cards_total: cards, on_board: github + anon, listed_github: github, listed_anon: anon, archetypes };
}

/** @typedef {ReturnType<typeof shapeStats>} Stats */

/** @param {Env} env @param {number} year @returns {Promise<Stats>} */
export async function stats(env, year) {
  const res = await env.DB.prepare(`SELECT key, n FROM counters WHERE year = ?`).bind(year).all();
  return shapeStats(/** @type {any} */ (res.results), year);
}

/**
 * One board entry. `verified` = claimed with GitHub; anonymous entries carry no login/avatar.
 * @typedef {{ id: string, gh_login: string | null, gh_avatar: string | null, archetype_title: string, v: number,
 *   verified: boolean }} BoardRow
 */

/**
 * Everything the home page needs for one year, in one round trip: the boards (GitHub-claimed
 * and anonymous entries, or only verified ones), the board's archetype split, the years that
 * have entries and the year's counters.
 * @param {Env} env @param {number} year @param {{ verifiedOnly?: boolean }} [o]
 */
export async function leaderboard(env, year, { verifiedOnly = false } = {}) {
  const on = verifiedOnly ? `listed = 1` : `(listed = 1 OR listed_anon = 1)`;
  const stmts = CATEGORIES.map((c) =>
    env.DB.prepare(
      `SELECT id, archetype_title, ${c.column} AS v, listed AS verified,
              CASE WHEN listed = 1 THEN gh_login END AS gh_login, CASE WHEN listed = 1 THEN gh_avatar END AS gh_avatar
         FROM cards
        WHERE ${on} AND year = ? AND ${c.column} IS NOT NULL
        ORDER BY ${c.column} DESC, COALESCE(listed_at, claimed_at, created_at) ASC, id
        LIMIT ${BOARD_LIMIT}`
    ).bind(year)
  );
  stmts.push(
    env.DB.prepare(
      `SELECT archetype_title AS title, COUNT(*) AS n FROM cards WHERE ${on} AND year = ?
        GROUP BY archetype_title ORDER BY n DESC`
    ).bind(year)
  );
  stmts.push(env.DB.prepare(`SELECT DISTINCT year FROM cards WHERE listed = 1 OR listed_anon = 1 ORDER BY year DESC LIMIT 20`));
  stmts.push(env.DB.prepare(`SELECT key, n FROM counters WHERE year = ?`).bind(year));
  const res = await env.DB.batch(stmts);
  /** @type {Record<string, BoardRow[]>} */
  const boards = {};
  // Backstop: only whitelisted archetypes and finite values ever leave this function, and an
  // anonymous entry never carries a login or avatar.
  CATEGORIES.forEach(
    (c, i) =>
      (boards[c.id] = /** @type {any[]} */ (res[i].results)
        .filter((r) => ARCHETYPE_BY_TITLE.has(r.archetype_title) && Number.isFinite(r.v))
        .map((r) => {
          const verified = r.verified === 1 && typeof r.gh_login === "string" && r.gh_login !== "";
          return {
            id: r.id,
            archetype_title: r.archetype_title,
            v: r.v,
            verified,
            gh_login: verified ? r.gh_login : null,
            gh_avatar: verified ? r.gh_avatar : null,
          };
        }))
  );
  const dist = /** @type {{ title: string, n: number }[]} */ (res[CATEGORIES.length].results).filter((d) =>
    ARCHETYPE_BY_TITLE.has(d.title)
  );
  const years = /** @type {{ year: number }[]} */ (res[CATEGORIES.length + 1].results).map((r) => r.year);
  const counts = shapeStats(/** @type {any} */ (res[CATEGORIES.length + 2].results), year);
  return { boards, dist, years, stats: counts };
}

/**
 * Where a card stands (or would stand) on its year's board, for the deck's "You'd be #3" line.
 * Two cheap reads: the card's own board columns, then one aggregate over the year's listed
 * cards (index-only scan of cards_on_board_year, migrations/0003). Per board metric:
 * rank = 1 + listed cards with a strictly higher value (ties share a rank); of = listed cards
 * with that metric, plus this card when it isn't listed. `best` = the metric (value > 0) with the
 * best rank, then best rank/of, then board order. Returns null for an unknown card.
 * @param {Env} env @param {string} id
 */
export async function cardRank(env, id) {
  const cols = CATEGORIES.map((c) => c.column);
  const card = /** @type {Record<string, any> | null} */ (
    await env.DB.prepare(`SELECT year, listed, listed_anon, ${cols.join(", ")} FROM cards WHERE id = ?`).bind(id).first()
  );
  if (!card) return null;
  const sel = cols.map((c, i) => `COUNT(${c}) AS n${i}, COALESCE(SUM(${c} > ?), 0) AS hi${i}`).join(", ");
  const agg = /** @type {Record<string, any>} */ (
    (await env.DB.prepare(`SELECT ${sel} FROM cards WHERE (listed = 1 OR listed_anon = 1) AND year = ?`)
      .bind(...cols.map((c) => (Number.isFinite(card[c]) ? card[c] : null)), card.year)
      .first()) ?? {}
  );
  /** @type {false | "github" | "anonymous"} */
  const listed = card.listed === 1 ? "github" : card.listed_anon === 1 ? "anonymous" : false;
  const self = listed ? 0 : 1;
  const per = CATEGORIES.map((c, i) => {
    const value = card[c.column];
    if (!Number.isFinite(value)) return null;
    const rank = 1 + Math.max(0, Number(agg[`hi${i}`]) || 0);
    const of = Math.max(rank, (Number(agg[`n${i}`]) || 0) + self);
    return { metric: c.column, label: c.label, value: /** @type {number} */ (value), rank, of };
  });
  let best = null;
  for (const m of per) {
    if (!m || !(m.value > 0)) continue;
    if (!best || m.rank < best.rank || (m.rank === best.rank && m.rank / m.of < best.rank / best.of)) best = m;
  }
  const chaos = per[CATEGORIES.findIndex((c) => c.column === "chaos_score")];
  return {
    year: Number(card.year),
    metric: "chaos_score",
    value: chaos ? chaos.value : null,
    rank: chaos ? chaos.rank : null,
    of: chaos ? chaos.of : null,
    percentile: chaos ? Math.round((chaos.rank / chaos.of) * 10000) / 10000 : null,
    listed,
    best: best ? { metric: best.metric, label: best.label, rank: best.rank, of: best.of } : null,
  };
}

/**
 * Fixed-window counter. `key` must already be an HMAC (never a raw IP).
 * @param {Env} env @param {string} key @param {number} limit @param {number} windowSec
 * @returns {Promise<boolean>} true when allowed
 */
export async function hitRateLimit(env, key, limit, windowSec) {
  const t = now();
  const res = await env.DB.batch([
    env.DB.prepare(`DELETE FROM rate_limits WHERE expires_at < ?`).bind(t),
    env.DB.prepare(
      `INSERT INTO rate_limits (key, count, expires_at) VALUES (?, 1, ?)
       ON CONFLICT(key) DO UPDATE SET count = count + 1 RETURNING count`
    ).bind(key, t + windowSec),
  ]);
  const count = /** @type {any} */ (res[1].results?.[0])?.count ?? 1;
  return count <= limit;
}

/**
 * Atomically adds `amount` to a counter unless that would take it past `cap`. Shares the
 * rate_limits table (keys here carry no client data). Returns true when the amount was added.
 * @param {Env} env @param {string} key @param {number} amount @param {number} cap @param {number} windowSec
 */
export async function reserveQuota(env, key, amount, cap, windowSec) {
  if (amount > cap) return false;
  const row = await env.DB.prepare(
    `INSERT INTO rate_limits (key, count, expires_at) VALUES (?, ?, ?)
     ON CONFLICT(key) DO UPDATE SET count = count + excluded.count WHERE count + excluded.count <= ?
     RETURNING count`
  )
    .bind(key, amount, now() + windowSec, cap)
    .first();
  return !!row;
}

/**
 * The user's currently listed card for `year`, other than `exceptId` (the one a new claim replaces).
 * @param {Env} env @param {number} ghId @param {number} year @param {string} exceptId
 * @returns {Promise<{ id: string, archetype_title: string } | null>}
 */
export async function listedCardOf(env, ghId, year, exceptId) {
  return env.DB.prepare(`SELECT id, archetype_title FROM cards WHERE gh_id = ? AND year = ? AND listed = 1 AND id != ? LIMIT 1`)
    .bind(ghId, year, exceptId)
    .first();
}

/**
 * Deletes cards never claimed with GitHub and not listed anonymously that are older than
 * `cutoff` (unix seconds), plus expired rate-limit rows. Works in chunks to stay inside D1
 * per-query limits. Counters are left alone on purpose: they count every card ever wrapped.
 * @param {Env} env @param {number} cutoff @param {{ chunk?: number, maxChunks?: number }} [o]
 * @returns {Promise<number>} cards deleted
 */
export async function purgeUnclaimed(env, cutoff, { chunk = 500, maxChunks = 40 } = {}) {
  // Same deterministic subquery in both statements of one batch (a transaction) -> same rows.
  const pick = `SELECT id FROM cards WHERE gh_id IS NULL AND listed_anon = 0 AND created_at < ? ORDER BY created_at, id LIMIT ?`;
  let total = 0;
  for (let i = 0; i < maxChunks; i++) {
    const res = await env.DB.batch([
      env.DB.prepare(`DELETE FROM card_images WHERE card_id IN (${pick})`).bind(cutoff, chunk),
      env.DB.prepare(`DELETE FROM cards WHERE id IN (${pick})`).bind(cutoff, chunk),
    ]);
    const n = Number(res[1]?.meta?.changes ?? 0);
    total += n;
    if (n < chunk) break;
  }
  await env.DB.prepare(`DELETE FROM rate_limits WHERE expires_at < ?`).bind(now()).run();
  return total;
}
