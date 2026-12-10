// @ts-check
// D1 access. All SQL lives here.

import { ARCHETYPE_BY_TITLE, BOARD_LIMIT, CATEGORIES } from "./config.js";
import { boardColumns } from "./validate.js";

/**
 * @typedef {{ DB: D1Database, ASSETS?: { fetch: typeof fetch }, APP_SECRET?: string,
 *   GITHUB_CLIENT_ID?: string, GITHUB_CLIENT_SECRET?: string, PUBLIC_ORIGIN?: string,
 *   RATE_LIMIT_CARDS_PER_HOUR?: string, ENABLE_TEST_ROUTES?: string }} Env
 * @typedef {import("./validate.js").Card} Card
 * @typedef {{ id: string, year: number, archetype_title: string, payload: string, created_at: number,
 *   claim_hash: string, delete_hash: string, has_image: number, gh_id: number | null,
 *   gh_login: string | null, gh_avatar: string | null, claimed_at: number | null, listed: number }} CardRow
 */

const now = () => Math.floor(Date.now() / 1000);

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
 * board keeps one entry per user per year (latest claim wins). Atomic (D1 batch = transaction).
 * @param {Env} env @param {CardRow} card @param {{ id: number, login: string, avatar: string }} gh
 */
export async function claimCard(env, card, gh) {
  const t = now();
  await env.DB.batch([
    env.DB.prepare(`UPDATE cards SET listed = 0 WHERE gh_id = ? AND year = ? AND id != ?`).bind(gh.id, card.year, card.id),
    env.DB.prepare(
      `UPDATE cards SET gh_id = ?, gh_login = ?, gh_avatar = ?, claimed_at = ?, listed = 1 WHERE id = ?`
    ).bind(gh.id, gh.login, gh.avatar, t, card.id),
  ]);
}

/** @param {Env} env @param {string} id */
export async function unlistCard(env, id) {
  await env.DB.prepare(`UPDATE cards SET listed = 0 WHERE id = ?`).bind(id).run();
}

/** @param {Env} env @param {string} id */
export async function deleteCard(env, id) {
  await env.DB.batch([
    env.DB.prepare(`DELETE FROM card_images WHERE card_id = ?`).bind(id),
    env.DB.prepare(`DELETE FROM cards WHERE id = ?`).bind(id),
  ]);
}

/**
 * @typedef {{ id: string, gh_login: string, gh_avatar: string, archetype_title: string, v: number }} BoardRow
 */

/**
 * Everything the home page needs for one year, in one round trip.
 * @param {Env} env @param {number} year
 */
export async function leaderboard(env, year) {
  const stmts = CATEGORIES.map((c) =>
    env.DB.prepare(
      `SELECT id, gh_login, gh_avatar, archetype_title, ${c.column} AS v
         FROM cards
        WHERE listed = 1 AND year = ? AND ${c.column} IS NOT NULL
        ORDER BY ${c.column} DESC, claimed_at ASC
        LIMIT ${BOARD_LIMIT}`
    ).bind(year)
  );
  stmts.push(
    env.DB.prepare(
      `SELECT archetype_title AS title, COUNT(*) AS n FROM cards WHERE listed = 1 AND year = ?
        GROUP BY archetype_title ORDER BY n DESC`
    ).bind(year)
  );
  stmts.push(env.DB.prepare(`SELECT DISTINCT year FROM cards WHERE listed = 1 ORDER BY year DESC LIMIT 20`));
  const res = await env.DB.batch(stmts);
  /** @type {Record<string, BoardRow[]>} */
  const boards = {};
  // Backstop: only whitelisted archetypes and finite values ever leave this function.
  CATEGORIES.forEach(
    (c, i) =>
      (boards[c.id] = /** @type {BoardRow[]} */ (res[i].results).filter(
        (r) => ARCHETYPE_BY_TITLE.has(r.archetype_title) && Number.isFinite(r.v)
      ))
  );
  const dist = /** @type {{ title: string, n: number }[]} */ (res[CATEGORIES.length].results).filter((d) =>
    ARCHETYPE_BY_TITLE.has(d.title)
  );
  const years = /** @type {{ year: number }[]} */ (res[CATEGORIES.length + 1].results).map((r) => r.year);
  return { boards, dist, years };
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
