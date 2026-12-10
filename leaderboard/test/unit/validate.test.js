import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { cleanEmoji, cleanText, parseCreateBody, validateCard, boardColumns, LIMITS } from "../../src/validate.js";
import { ARCHETYPES, SHARE_METRIC_KEYS } from "../../src/config.js";

const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
const clone = () => structuredClone(sample);

test("sample payload validates and round-trips contract fields", () => {
  const r = validateCard(clone());
  assert.equal(r.ok, true);
  assert.equal(r.card.archetype_title, "The Serial Weekend Founder");
  assert.equal(r.card.metrics.length, 16);
  assert.equal(r.card.archetype_mix.length, 6);
  assert.deepEqual(Object.keys(r.card).sort(), Object.keys(sample).sort());
});

test("metric key list matches the Rust SHARE_METRIC_KEYS", () => {
  const rust = readFileSync(new URL("../../../src/model.rs", import.meta.url), "utf8");
  const block = rust.match(/SHARE_METRIC_KEYS: &\[&str\] = &\[([\s\S]*?)\];/);
  assert.ok(block, "SHARE_METRIC_KEYS not found in model.rs");
  const keys = [...block[1].matchAll(/"([a-z_]+)"/g)].map((m) => m[1]);
  assert.deepEqual(SHARE_METRIC_KEYS, keys);
});

test("archetype titles match src/archetype.rs", () => {
  const rust = readFileSync(new URL("../../../src/archetype.rs", import.meta.url), "utf8");
  for (const a of ARCHETYPES) assert.ok(rust.includes(`"${a.title}"`), a.title);
});

test("rejects wrong schema, year, archetype", () => {
  assert.equal(validateCard({ ...clone(), schema: 2 }).ok, false);
  assert.equal(validateCard({ ...clone(), schema: "1" }).ok, false);
  assert.equal(validateCard({ ...clone(), year: 2019 }).ok, false);
  assert.equal(validateCard({ ...clone(), year: 2101 }).ok, false);
  assert.equal(validateCard({ ...clone(), year: 2026.5 }).ok, false);
  assert.equal(validateCard({ ...clone(), archetype_title: "Buy cheap followers" }).ok, false);
  assert.equal(validateCard({ ...clone(), archetype_title: "the serial weekend founder" }).ok, false);
  assert.equal(validateCard(null).ok, false);
  assert.equal(validateCard([]).ok, false);
  assert.equal(validateCard({ ...clone(), chaos_score: "lots" }).ok, false);
});

test("rejects hooks with links or markup, truncates long hooks", () => {
  assert.equal(validateCard({ ...clone(), hook: "visit https://spam.example" }).ok, false);
  assert.equal(validateCard({ ...clone(), hook: "cheap stuff at www.spam" }).ok, false);
  assert.equal(validateCard({ ...clone(), hook: "spam.xyz is great" }).ok, false);
  assert.equal(validateCard({ ...clone(), hook: "<script>alert(1)</script>" }).ok, false);
  assert.equal(validateCard({ ...clone(), hook: "ping @someone" }).ok, false);
  assert.equal(validateCard({ ...clone(), hook: "bell\u0007char" }).ok, false); // control chars
  const long = validateCard({ ...clone(), hook: "9 ".repeat(300) });
  assert.equal(long.ok, true);
  assert.ok(Array.from(long.card.hook).length <= LIMITS.hook);
  assert.equal(validateCard({ ...clone(), hook: "" }).card.hook, "");
});

test("cleanText policy", () => {
  assert.equal(cleanText("  a\n\tb  ", 10), "a b");
  assert.equal(cleanText("x".repeat(11), 10), null);
  assert.equal(cleanText("x".repeat(11), 10, { truncate: true }).length, 10);
  assert.equal(cleanText("null\u0000byte", 50), null);
  assert.equal(cleanText("rtl‮override", 50), null);
  assert.equal(cleanText("zero​width", 50), null);
  assert.equal(cleanText("{{template}}", 50), null);
  assert.equal(cleanText("$8,360 · 10.8 GB · 46.5%", 50), "$8,360 · 10.8 GB · 46.5%");
  assert.equal(cleanText("🤖 AI Couple's Counseling", 50), "🤖 AI Couple's Counseling");
  assert.equal(cleanText(42, 50), null);
});

test("cleanEmoji accepts emoji (incl. ZWJ/VS16/flags/skin tones) and rejects text", () => {
  for (const e of ["🚀", "🕵️", "👩‍💻", "🇮🇳", "👍🏽", "❤️‍🔥"]) assert.equal(cleanEmoji(e), e, e);
  for (const e of ["A", "🚀a", "<b>", "", "🚀🚀🚀🚀🚀🚀🚀🚀🚀", 5]) assert.equal(cleanEmoji(e), null, String(e));
});

test("invalid archetype emoji falls back to the archetype default", () => {
  const r = validateCard({ ...clone(), archetype_emoji: "LOL" });
  assert.equal(r.ok, true);
  assert.equal(r.card.archetype_emoji, "🚀");
});

test("metrics: unknown keys dropped, non-finite / negative / over-cap dropped, dupes dropped", () => {
  const c = clone();
  c.metrics = [
    { key: "rage_prompts", label: "Rage", value: 10, display: "10" },
    { key: "rage_prompts", label: "Rage again", value: 99, display: "99" },
    { key: "evil_key", label: "x", value: 1, display: "1" },
    { key: "__proto__", label: "x", value: 1, display: "1" },
    { key: "spend_usd", label: "Spend", value: Infinity, display: "inf" },
    { key: "commits", label: "Commits", value: -3, display: "-3" },
    { key: "agent_commit_pct", label: "Pct", value: 150, display: "150%" },
    { key: "uptime_days", label: "Uptime", value: 12.5, display: "<b>12</b>" },
    { key: "tokens", label: "Tokens via https://x.co", value: 5, display: "5" },
    "garbage",
    null,
  ];
  const r = validateCard(c);
  assert.equal(r.ok, true);
  assert.deepEqual(
    r.card.metrics.map((m) => [m.key, m.value]),
    [["rage_prompts", 10], ["uptime_days", 12.5], ["tokens", 5]]
  );
  // Bad display regenerated server-side, bad label replaced by the key.
  assert.equal(r.card.metrics[1].display, "12.5 days");
  assert.equal(r.card.metrics[2].label, "tokens");
});

test("lists are length-limited and sanitized", () => {
  const c = clone();
  c.badges = Array.from({ length: 50 }, (_, i) => `Badge ${i}`).concat(["x".repeat(100)]);
  c.agents = ["Claude Code", "Claude Code", "<img src=x>", "a".repeat(40)];
  c.tiers = [{ metric: "Rage", tier: "Feral", emoji: "not-emoji" }, { metric: "", tier: "x" }];
  c.archetype_mix = [
    { title: "The Corporate Phantom", emoji: "👻", pct: 500 },
    { title: "The Corporate Phantom", emoji: "👻", pct: 1 },
    { title: "Made Up", emoji: "👻", pct: 50 },
    { title: "The Silicon Taskmaster", emoji: "x", pct: NaN },
  ];
  const r = validateCard(c);
  assert.equal(r.ok, true);
  assert.equal(r.card.badges.length, LIMITS.badges);
  assert.deepEqual(r.card.agents, ["Claude Code"]);
  assert.deepEqual(r.card.tiers, [{ metric: "Rage", tier: "Feral", emoji: "" }]);
  assert.deepEqual(r.card.archetype_mix, [{ title: "The Corporate Phantom", emoji: "👻", pct: 100 }]);
});

test("scores are clamped to 0..100 and extra fields are stripped", () => {
  const r = validateCard({ ...clone(), chaos_score: 255, caffeine_index: -4, evil: "<script>" });
  assert.equal(r.card.chaos_score, 100);
  assert.equal(r.card.caffeine_index, 0);
  assert.equal("evil" in r.card, false);
});

test("boardColumns picks the leaderboard metrics", () => {
  const cols = boardColumns(validateCard(clone()).card);
  assert.deepEqual(cols, {
    chaos_score: 87,
    rage_prompts: 2188,
    spend_usd: 8360.42,
    abandoned_startups: 14,
    uptime_days: 41.3,
    agent_commit_pct: 46.5,
    late_night_commits: 389,
  });
});

test("parseCreateBody", () => {
  assert.equal(parseCreateBody("not json").ok, false);
  assert.equal(parseCreateBody("[]").ok, false);
  assert.equal(parseCreateBody(JSON.stringify({})).ok, false);
  const ok = parseCreateBody(JSON.stringify({ card: sample, og_png: "data:image/png;base64,AAAA" }));
  assert.equal(ok.ok, true);
  assert.equal(ok.ogPng, "data:image/png;base64,AAAA");
});
