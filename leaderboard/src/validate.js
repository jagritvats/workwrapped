// @ts-check
// Strict validation of the SharePayload the deck POSTs (see src/model.rs).
//
// The public board shows stats only: numbers, fixed labels, archetype info, tier names,
// whitelisted badge titles and canonical agent names. Nothing the client typed is ever kept:
// every string in the output comes from the tables in config.js or from the fixed templates
// below, chosen by whitelisted keys/titles and filled with server-formatted numbers. Client
// `hook`, metric `label`/`display` and every emoji are ignored. Core fields that identify the
// card are rejected when wrong; decorative entries that fail checks are dropped.
// Stored cards go through this again on every render, so tightening the rules here also
// cleans cards that were stored under older rules.

import {
  AGENT_BY_LOWER,
  ARCHETYPE_BY_TITLE,
  BADGE_BY_TITLE,
  MAX_YEAR,
  METRICS,
  MIN_YEAR,
  SCHEMA_VERSION,
  TIER_BY_KEY,
  tierKey,
} from "./config.js";

export const LIMITS = {
  metrics: 40, // max entries inspected
  tiers: 6,
  badges: 8,
  agents: 10,
  mix: 6,
};

// Old decks sent badges as "<emoji> <title>"; the emoji prefix is stripped before matching.
const LEADING_EMOJI = /^(?:\p{Extended_Pictographic}|\p{Emoji_Modifier}|\p{Regional_Indicator}|\u200d|\ufe0f|\u20e3)+\s*/u;

/** @param {unknown} v */
function finite(v) {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

/** 1234567 -> "1,234,567" (rounds first). @param {number} v */
export function group(v) {
  return Math.round(v).toLocaleString("en-US");
}

/** One decimal, grouped: 41.25 -> "41.3", 7 -> "7.0". @param {number} v */
function dec1(v) {
  const tenths = Math.round(v * 10);
  return `${group(Math.floor(tenths / 10))}.${tenths % 10}`;
}

/** 18_500_000_000 -> "18.5B" (same steps as `compact` in src/archetype.rs). @param {number} v */
function compact(v) {
  const steps = /** @type {const} */ ([[1e9, "B"], [1e6, "M"], [1e4, "K"]]);
  for (const [n, u] of steps) if (v >= n) return (v / n).toFixed(1).replace(/\.0$/, "") + u;
  return group(v);
}

/**
 * Display string for a whitelisted metric, always built here (never the client's).
 * @param {string} key one of SHARE_METRIC_KEYS
 * @param {number} value
 */
export function formatMetric(key, value) {
  const m = METRICS[key];
  if (!m) return group(value);
  const noun = Math.round(value) === 1 ? m.one : m.many;
  switch (m.fmt) {
    case "usd":
      return value >= 100 ? "$" + group(value) : "$" + value.toFixed(2);
    case "pct":
      return value > 0 && value < 0.5 ? "<1%" : `${Math.round(value)}%`;
    case "gb":
      return `${dec1(value)} GB`;
    case "days":
      return `${dec1(value)} days`;
    case "compact":
      return `${compact(value)} ${m.many}`;
    default:
      return `${group(value)} ${noun}`;
  }
}

/**
 * @typedef {{ key: string, label: string, value: number, display: string }} Metric
 * @typedef {{ title: string, emoji: string, pct: number }} MixEntry
 * @typedef {{ metric: string, tier: string, emoji: string }} Tier
 * @typedef {{
 *   schema: number, year: number, archetype_title: string, archetype_emoji: string,
 *   archetype_mix: MixEntry[], chaos_score: number, caffeine_index: number, hook: string,
 *   metrics: Metric[], tiers: Tier[], badges: string[], agents: string[]
 * }} Card
 */

/**
 * Server-side headline (`hook`) for a card: the first fixed template whose metrics are present.
 * Built only from whitelisted numbers; the client's hook is never used.
 * @param {Metric[]} metrics
 * @param {number} chaos
 */
export function headline(metrics, chaos) {
  /** @param {string} k */
  const v = (k) => {
    const x = metrics.find((m) => m.key === k)?.value;
    return x !== undefined && x > 0 ? x : null;
  };
  const prompts = v("prompts");
  const rage = v("rage_prompts");
  const pct = v("agent_commit_pct");
  const spend = v("spend_usd");
  const dead = v("abandoned_startups");
  const uptime = v("uptime_days");
  const late = v("late_night_commits");
  if (prompts !== null && rage !== null)
    return `${formatMetric("prompts", prompts)} to coding agents. ${group(rage)} of them in rage.`;
  if (prompts !== null) return `${formatMetric("prompts", prompts)} to coding agents.`;
  if (pct !== null) return `${formatMetric("agent_commit_pct", pct)} of commits co-written by agents.`;
  if (spend !== null) return `${formatMetric("spend_usd", spend)} of estimated token spend.`;
  if (dead !== null) return `${group(dead)} side ${dead === 1 ? "project" : "projects"} abandoned.`;
  if (late !== null) return `${formatMetric("late_night_commits", late)} after midnight.`;
  if (uptime !== null) return `${formatMetric("uptime_days", uptime)} of uptime without a reboot.`;
  return `Chaos score ${chaos}/100.`;
}

/**
 * Validates a SharePayload. Never throws. The output holds only whitelisted values and
 * server-generated text.
 * @param {unknown} raw
 * @returns {{ ok: true, card: Card } | { ok: false, error: string }}
 */
export function validateCard(raw) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return fail("card must be an object");
  const c = /** @type {Record<string, unknown>} */ (raw);

  if (c.schema !== SCHEMA_VERSION) return fail(`unsupported schema (expected ${SCHEMA_VERSION})`);

  if (!Number.isInteger(c.year) || /** @type {number} */ (c.year) < MIN_YEAR || /** @type {number} */ (c.year) > MAX_YEAR)
    return fail(`year must be an integer in ${MIN_YEAR}..${MAX_YEAR}`);
  const year = /** @type {number} */ (c.year);

  const arch = typeof c.archetype_title === "string" ? ARCHETYPE_BY_TITLE.get(c.archetype_title) : undefined;
  if (!arch) return fail("unknown archetype_title");

  const chaosRaw = finite(c.chaos_score);
  const caffeineRaw = finite(c.caffeine_index);
  if (chaosRaw === null || caffeineRaw === null) return fail("chaos_score and caffeine_index must be numbers");
  const chaos = clamp(Math.round(chaosRaw), 0, 100);
  const caffeine = clamp(Math.round(caffeineRaw), 0, 100);

  // Archetype mix: known titles only, deduped, pct clamped, canonical emoji.
  /** @type {MixEntry[]} */
  const mix = [];
  for (const m of arr(c.archetype_mix, LIMITS.mix * 2)) {
    if (!m || typeof m !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (m);
    const a = typeof e.title === "string" ? ARCHETYPE_BY_TITLE.get(e.title) : undefined;
    const pct = finite(e.pct);
    if (!a || pct === null || mix.some((x) => x.title === a.title)) continue;
    mix.push({ title: a.title, emoji: a.emoji, pct: clamp(round2(pct), 0, 100) });
    if (mix.length >= LIMITS.mix) break;
  }
  mix.sort((a, b) => b.pct - a.pct);

  // Metrics: whitelisted keys, finite, within caps, first occurrence wins. Only `key` and
  // `value` are read; label and display come from config.js / formatMetric.
  /** @type {Metric[]} */
  const metrics = [];
  for (const m of arr(c.metrics, LIMITS.metrics)) {
    if (!m || typeof m !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (m);
    if (typeof e.key !== "string" || !Object.hasOwn(METRICS, e.key)) continue;
    if (metrics.some((x) => x.key === e.key)) continue;
    const spec = METRICS[e.key];
    const raw = finite(e.value);
    if (raw === null || raw < 0 || raw > spec.cap) continue;
    const value = spec.fmt === "count" ? Math.round(raw) : round2(raw);
    metrics.push({ key: e.key, label: spec.label, value, display: formatMetric(e.key, value) });
  }
  // Contract order, regardless of the order the client sent.
  const order = Object.keys(METRICS);
  metrics.sort((a, b) => order.indexOf(a.key) - order.indexOf(b.key));

  // Tiers: exact (metric, tier) pairs from the whitelist, one per metric, canonical emoji.
  /** @type {Tier[]} */
  const tiers = [];
  for (const t of arr(c.tiers, LIMITS.tiers * 4)) {
    if (!t || typeof t !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (t);
    if (typeof e.metric !== "string" || typeof e.tier !== "string") continue;
    const known = TIER_BY_KEY.get(tierKey(e.metric.trim(), e.tier.trim()));
    if (!known || tiers.some((x) => x.metric === known.metric)) continue;
    tiers.push({ metric: known.metric, tier: known.tier, emoji: known.emoji });
    if (tiers.length >= LIMITS.tiers) break;
  }

  // Badges: exact whitelisted titles (an old-style leading emoji is tolerated and dropped).
  /** @type {string[]} */
  const badges = [];
  for (const b of arr(c.badges, LIMITS.badges * 4)) {
    if (typeof b !== "string") continue;
    const known = BADGE_BY_TITLE.get(b.normalize("NFC").trim().replace(LEADING_EMOJI, ""));
    if (!known || badges.includes(known.title)) continue;
    badges.push(known.title);
    if (badges.length >= LIMITS.badges) break;
  }

  // Agents: canonical product names only (case-insensitive match, canonical spelling out).
  /** @type {string[]} */
  const agents = [];
  for (const a of arr(c.agents, LIMITS.agents * 4)) {
    if (typeof a !== "string") continue;
    const known = AGENT_BY_LOWER.get(a.trim().toLowerCase());
    if (!known || agents.includes(known)) continue;
    agents.push(known);
    if (agents.length >= LIMITS.agents) break;
  }

  return {
    ok: true,
    card: {
      schema: SCHEMA_VERSION,
      year,
      archetype_title: arch.title,
      archetype_emoji: arch.emoji,
      archetype_mix: mix,
      chaos_score: chaos,
      caffeine_index: caffeine,
      hook: headline(metrics, chaos),
      metrics,
      tiers,
      badges,
      agents,
    },
  };
}

/**
 * Pulls the denormalized leaderboard columns out of a validated card.
 * @param {Card} card
 */
export function boardColumns(card) {
  /** @param {string} k */
  const m = (k) => card.metrics.find((x) => x.key === k)?.value ?? null;
  return {
    chaos_score: card.chaos_score,
    rage_prompts: m("rage_prompts"),
    spend_usd: m("spend_usd"),
    abandoned_startups: m("abandoned_startups"),
    uptime_days: m("uptime_days"),
    agent_commit_pct: m("agent_commit_pct"),
    late_night_commits: m("late_night_commits"),
  };
}

/**
 * Parses the POST /api/cards body text.
 * @param {string} text
 * @returns {{ ok: true, card: Card, ogPng: string | null } | { ok: false, error: string }}
 */
export function parseCreateBody(text) {
  /** @type {unknown} */
  let body;
  try {
    body = JSON.parse(text);
  } catch {
    return fail("body must be JSON");
  }
  if (!body || typeof body !== "object" || Array.isArray(body)) return fail("body must be an object");
  const b = /** @type {Record<string, unknown>} */ (body);
  const v = validateCard(b.card);
  if (!v.ok) return v;
  return { ok: true, card: v.card, ogPng: typeof b.og_png === "string" ? b.og_png : null };
}

/** @param {string} error @returns {{ ok: false, error: string }} */
function fail(error) {
  return { ok: false, error };
}

/** @param {unknown} v @param {number} max @returns {unknown[]} */
function arr(v, max) {
  return Array.isArray(v) ? v.slice(0, max) : [];
}

/** @param {number} v @param {number} lo @param {number} hi */
function clamp(v, lo, hi) {
  return Math.min(hi, Math.max(lo, v));
}

/** @param {number} v */
function round2(v) {
  return Math.round(v * 100) / 100;
}
