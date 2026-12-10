// @ts-check
// Strict validation/sanitization of the SharePayload the deck POSTs (see src/model.rs).
// Core fields that identify the card are rejected when wrong; decorative entries that fail
// checks are dropped rather than failing the whole card. Output contains ONLY contract fields.

import {
  ARCHETYPE_BY_TITLE,
  MAX_YEAR,
  METRIC_CAPS,
  MIN_YEAR,
  SCHEMA_VERSION,
} from "./config.js";

export const LIMITS = {
  hook: 200,
  metrics: 40, // max entries inspected
  metricLabel: 40,
  metricDisplay: 24,
  tiers: 12,
  tierMetric: 40,
  tierName: 32,
  badges: 12,
  badge: 48,
  agents: 10,
  agent: 32,
  mix: 6,
  emojiUnits: 16, // UTF-16 code units
};

// Letters, marks, numbers, punctuation, symbols, plain spaces, ZWJ / VS16 (for emoji).
const ALLOWED_TEXT = /^[\p{L}\p{M}\p{N}\p{P}\p{S}\p{Zs}‍️]*$/u;
// Characters we never accept even though they're punctuation/symbols.
const FORBIDDEN_CHARS = /[<>{}\\`@]/;
// Links / domains: the card is not a place to advertise.
const URLISH = /(?:[a-z][a-z0-9+.-]*:\/\/|www\.|\b[a-z0-9-]+\.(?:com|net|org|io|xyz|ru|cn|ly|gg|me|co|app|dev|ai|link|click|top|info|biz|sh|to|tk)\b)/i;
const EMOJI_ONLY = /^(?:\p{Extended_Pictographic}|\p{Emoji_Modifier}|\p{Regional_Indicator}|‍|️|⃣)+$/u;

/**
 * Normalizes whitespace and checks the character policy. Returns null when unusable.
 * @param {unknown} v
 * @param {number} max max length in code points
 * @param {{ truncate?: boolean }} [opts]
 * @returns {string | null}
 */
export function cleanText(v, max, opts = {}) {
  if (typeof v !== "string") return null;
  let s = v.normalize("NFC").replace(/\s+/gu, " ").trim();
  if (!s) return null;
  if (!ALLOWED_TEXT.test(s) || FORBIDDEN_CHARS.test(s) || URLISH.test(s)) return null;
  const cps = Array.from(s);
  if (cps.length > max) {
    if (!opts.truncate) return null;
    s = cps.slice(0, max - 1).join("").trimEnd() + "…";
  }
  return s;
}

/**
 * @param {unknown} v
 * @returns {string | null}
 */
export function cleanEmoji(v) {
  if (typeof v !== "string") return null;
  const s = v.trim();
  if (!s || s.length > LIMITS.emojiUnits || !EMOJI_ONLY.test(s)) return null;
  return s;
}

/** @param {unknown} v */
function finite(v) {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

/**
 * Formats a metric value the same way everywhere on the server.
 * @param {string} key
 * @param {number} value
 */
export function formatMetric(key, value) {
  if (key === "spend_usd") return "$" + Math.round(value).toLocaleString("en-US");
  if (key === "agent_commit_pct") return `${round1(value)}%`;
  if (key === "dead_artifact_gb") return `${round1(value)} GB`;
  if (key === "uptime_days") return `${round1(value)} days`;
  if (key === "meeting_hours") return `${round1(value)} h`;
  if (key === "tokens" && value >= 1e6) return compact(value);
  return Math.round(value).toLocaleString("en-US");
}

/** @param {number} v */
function round1(v) {
  return (Math.round(v * 10) / 10).toLocaleString("en-US", { maximumFractionDigits: 1 });
}

/** @param {number} v */
function compact(v) {
  const units = [
    [1e12, "T"],
    [1e9, "B"],
    [1e6, "M"],
  ];
  for (const [n, u] of units) if (v >= n) return `${round1(v / /** @type {number} */ (n))}${u}`;
  return String(Math.round(v));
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
 * Validates a SharePayload. Never throws.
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

  const chaos = finite(c.chaos_score);
  const caffeine = finite(c.caffeine_index);
  if (chaos === null || caffeine === null) return fail("chaos_score and caffeine_index must be numbers");

  const hook = c.hook === undefined || c.hook === "" ? "" : cleanText(c.hook, LIMITS.hook, { truncate: true });
  if (hook === null) return fail("hook contains disallowed characters or links");

  // Archetype mix: known titles only, deduped, pct clamped.
  /** @type {MixEntry[]} */
  const mix = [];
  for (const m of arr(c.archetype_mix, LIMITS.mix * 2)) {
    if (!m || typeof m !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (m);
    const a = typeof e.title === "string" ? ARCHETYPE_BY_TITLE.get(e.title) : undefined;
    const pct = finite(e.pct);
    if (!a || pct === null || mix.some((x) => x.title === a.title)) continue;
    mix.push({ title: a.title, emoji: cleanEmoji(e.emoji) ?? a.emoji, pct: clamp(round2(pct), 0, 100) });
    if (mix.length >= LIMITS.mix) break;
  }
  mix.sort((a, b) => b.pct - a.pct);

  // Metrics: whitelisted keys, finite, within caps, first occurrence wins.
  /** @type {Metric[]} */
  const metrics = [];
  for (const m of arr(c.metrics, LIMITS.metrics)) {
    if (!m || typeof m !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (m);
    if (typeof e.key !== "string" || !Object.hasOwn(METRIC_CAPS, e.key)) continue;
    if (metrics.some((x) => x.key === e.key)) continue;
    const value = finite(e.value);
    const cap = METRIC_CAPS[/** @type {keyof typeof METRIC_CAPS} */ (e.key)];
    if (value === null || value < 0 || value > cap) continue;
    const label = cleanText(e.label, LIMITS.metricLabel) ?? e.key.replace(/_/g, " ");
    const display = cleanText(e.display, LIMITS.metricDisplay) ?? formatMetric(e.key, value);
    metrics.push({ key: e.key, label, value, display });
  }

  /** @type {Tier[]} */
  const tiers = [];
  for (const t of arr(c.tiers, LIMITS.tiers * 2)) {
    if (!t || typeof t !== "object") continue;
    const e = /** @type {Record<string, unknown>} */ (t);
    const metric = cleanText(e.metric, LIMITS.tierMetric);
    const tier = cleanText(e.tier, LIMITS.tierName);
    if (!metric || !tier) continue;
    tiers.push({ metric, tier, emoji: cleanEmoji(e.emoji) ?? "" });
    if (tiers.length >= LIMITS.tiers) break;
  }

  const badges = strings(c.badges, LIMITS.badges, LIMITS.badge);
  const agents = strings(c.agents, LIMITS.agents, LIMITS.agent);

  return {
    ok: true,
    card: {
      schema: SCHEMA_VERSION,
      year,
      archetype_title: arch.title,
      archetype_emoji: cleanEmoji(c.archetype_emoji) ?? arch.emoji,
      archetype_mix: mix,
      chaos_score: clamp(Math.round(chaos), 0, 100),
      caffeine_index: clamp(Math.round(caffeine), 0, 100),
      hook,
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

/** @param {unknown} v @param {number} maxItems @param {number} maxLen */
function strings(v, maxItems, maxLen) {
  /** @type {string[]} */
  const out = [];
  for (const s of arr(v, maxItems * 2)) {
    const t = cleanText(s, maxLen);
    if (t && !out.includes(t)) out.push(t);
    if (out.length >= maxItems) break;
  }
  return out;
}

/** @param {number} v @param {number} lo @param {number} hi */
function clamp(v, lo, hi) {
  return Math.min(hi, Math.max(lo, v));
}

/** @param {number} v */
function round2(v) {
  return Math.round(v * 100) / 100;
}
