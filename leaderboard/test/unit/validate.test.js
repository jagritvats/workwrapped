import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseCreateBody, validateCard, boardColumns, formatMetric, headline, LIMITS } from "../../src/validate.js";
import { ARCHETYPES, BADGES, KNOWN_AGENTS, SHARE_METRIC_KEYS, TIERS } from "../../src/config.js";

const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
const clone = () => structuredClone(sample);
const modelRs = () => readFileSync(new URL("../../../src/model.rs", import.meta.url), "utf8");

/** Body of `pub const NAME: <type> = &[ ... ];` in model.rs. */
function rustConst(name) {
  const m = modelRs().match(new RegExp(`const ${name}: &\\[[^\\]]*\\] = &\\[([\\s\\S]*?)\\n\\];`));
  assert.ok(m, `${name} not found in model.rs`);
  return m[1];
}
const rustStrings = (body) => [...body.matchAll(/^\s*"([^"]+)",\s*$/gm)].map((m) => m[1]);
const rustTuples = (body) =>
  [...body.matchAll(/^\s*\(([^)]*)\),\s*$/gm)].map((m) => [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]));

test("sample payload validates and round-trips contract fields", () => {
  const r = validateCard(clone());
  assert.equal(r.ok, true);
  assert.equal(r.card.archetype_title, "The Serial Weekend Founder");
  assert.equal(r.card.metrics.length, 15);
  assert.equal(r.card.archetype_mix.length, 6);
  assert.deepEqual(Object.keys(r.card).sort(), Object.keys(sample).sort());
});

// --- whitelists mirror src/model.rs -----------------------------------------

test("metric key list matches the Rust SHARE_METRIC_KEYS", () => {
  assert.deepEqual(SHARE_METRIC_KEYS, rustStrings(rustConst("SHARE_METRIC_KEYS")));
  assert.ok(!SHARE_METRIC_KEYS.includes("meeting_hours"));
});

test("badge titles match the Rust BADGE_TITLES; icons match build_badges", () => {
  assert.deepEqual(BADGES.map((b) => b.title), rustStrings(rustConst("BADGE_TITLES")));
  const arch = readFileSync(new URL("../../../src/archetype.rs", import.meta.url), "utf8");
  const icons = new Map([...arch.matchAll(/badge\(\s*"([^"]+)",\s*"([^"]+)"/g)].map((m) => [m[2], m[1]]));
  for (const b of BADGES) assert.equal(icons.get(b.title), b.icon, b.title);
});

test("agent names match the Rust KNOWN_AGENTS", () => {
  assert.deepEqual(KNOWN_AGENTS, rustStrings(rustConst("KNOWN_AGENTS")));
});

test("tiers match the Rust TIER_NAMES", () => {
  assert.deepEqual(TIERS.map((t) => [t.metric, t.tier, t.emoji]), rustTuples(rustConst("TIER_NAMES")));
});

test("archetypes (title, emoji) match the Rust ARCHETYPES", () => {
  assert.deepEqual(ARCHETYPES.map((a) => [a.title, a.emoji]), rustTuples(rustConst("ARCHETYPES")));
  const rust = readFileSync(new URL("../../../src/archetype.rs", import.meta.url), "utf8");
  for (const a of ARCHETYPES) assert.ok(rust.includes(`"${a.title}"`) || modelRs().includes(`"${a.title}"`), a.title);
});

// --- core fields --------------------------------------------------------------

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

test("archetype emoji and mix emoji are always canonical", () => {
  const c = clone();
  c.archetype_emoji = "🇺🇸";
  c.archetype_mix = c.archetype_mix.map((m) => ({ ...m, emoji: "💩" }));
  const r = validateCard(c);
  assert.equal(r.card.archetype_emoji, "🪦");
  for (const m of r.card.archetype_mix) assert.equal(m.emoji, ARCHETYPES.find((a) => a.title === m.title).emoji);
  assert.equal(validateCard({ ...clone(), archetype_emoji: "LOL" }).card.archetype_emoji, "🪦");
});

// --- hook ----------------------------------------------------------------------

test("client hook is ignored; headline is generated from metrics", () => {
  for (const hook of ["see /home/jagri/acme-payroll 2026-03-04 03:47", "visit https://spam.example", "<script>", "", undefined, 42]) {
    const r = validateCard({ ...clone(), hook });
    assert.equal(r.ok, true);
    assert.equal(r.card.hook, "7,676 prompts to coding agents. 2,188 of them in rage.");
  }
});

test("headline templates: first one whose metrics exist", () => {
  const M = (o) => Object.entries(o).map(([key, value]) => ({ key, value }));
  assert.equal(headline(M({ prompts: 1, rage_prompts: 0 }), 5), "1 prompt to coding agents.");
  assert.equal(headline(M({ agent_commit_pct: 52.4, spend_usd: 10 }), 5), "52% of commits co-written by agents.");
  assert.equal(headline(M({ spend_usd: 8360.4 }), 5), "$8,360 of estimated token spend.");
  assert.equal(headline(M({ abandoned_startups: 1 }), 5), "1 side project abandoned.");
  assert.equal(headline(M({ late_night_commits: 389 }), 5), "389 commits after midnight.");
  assert.equal(headline(M({ uptime_days: 7.94 }), 5), "7.9 days of uptime without a reboot.");
  assert.equal(headline([], 42), "Chaos score 42/100.");
});

// --- metrics ---------------------------------------------------------------------

test("metric labels and displays are server-generated (client strings ignored)", () => {
  const c = clone();
  c.metrics = [
    { key: "prompts", label: "Prompts at ACME payroll", value: 7676, display: "Jane Doe" },
    { key: "spend_usd", label: "<b>x</b>", value: 8360.42, display: "$1" },
    { key: "tokens", label: "Tokens via https://x.co", value: 18.5e9, display: "lots" },
    { key: "dead_artifact_gb", value: 10.8 },
    { key: "uptime_days", value: 7.94 },
    { key: "agent_commit_pct", value: 52.4 },
  ];
  const r = validateCard(c);
  assert.deepEqual(
    r.card.metrics.map((m) => [m.key, m.label, m.display]),
    [
      ["prompts", "Prompts sent", "7,676 prompts"],
      ["spend_usd", "Est. token spend", "$8,360"],
      ["tokens", "Tokens", "18.5B tokens"],
      ["agent_commit_pct", "Agent co-written commits", "52%"],
      ["dead_artifact_gb", "Dead build artifacts", "10.8 GB"],
      ["uptime_days", "Longest uptime", "7.9 days"],
    ]
  );
});

test("formatMetric edge cases", () => {
  assert.equal(formatMetric("prompts", 1), "1 prompt");
  assert.equal(formatMetric("sycophancy", 2), "2 apologies");
  assert.equal(formatMetric("spend_usd", 42.755), "$42.76");
  assert.equal(formatMetric("agent_commit_pct", 0.2), "<1%");
  assert.equal(formatMetric("tokens", 148_920_400), "148.9M tokens");
  assert.equal(formatMetric("tokens", 9_000), "9,000 tokens");
  assert.equal(formatMetric("uptime_days", 1234.56), "1,234.6 days");
});

test("metrics: unknown keys dropped, non-finite / negative / over-cap dropped, dupes dropped", () => {
  const c = clone();
  c.metrics = [
    { key: "rage_prompts", value: 10 },
    { key: "rage_prompts", value: 99 },
    { key: "evil_key", value: 1 },
    { key: "__proto__", value: 1 },
    { key: "meeting_hours", label: "Meeting hours", value: 312.5, display: "312.5 h" },
    { key: "spend_usd", value: Infinity },
    { key: "commits", value: -3 },
    { key: "agent_commit_pct", value: 150 },
    { key: "uptime_days", value: 12.5 },
    { key: "tokens", value: "5" },
    "garbage",
    null,
  ];
  const r = validateCard(c);
  assert.deepEqual(r.card.metrics.map((m) => [m.key, m.value]), [["rage_prompts", 10], ["uptime_days", 12.5]]);
});

// --- tiers / badges / agents ----------------------------------------------------------

test("tiers: only whitelisted (metric, tier) pairs, canonical emoji, one per metric", () => {
  const c = clone();
  c.tiers = [
    { metric: "Rage", tier: "Feral", emoji: "🤬" },
    { metric: "Rage", tier: "Zen", emoji: "🧘" },
    { metric: "Salary", tier: "Underpaid", emoji: "💸" },
    { metric: "Spend", tier: "Whale at ACME", emoji: "🐋" },
    { metric: "rage", tier: "feral" },
    { metric: "Uptime", tier: "Undead", emoji: "<b>" },
    "x",
  ];
  assert.deepEqual(validateCard(c).card.tiers, [
    { metric: "Rage", tier: "Feral", emoji: "🐺" },
    { metric: "Uptime", tier: "Undead", emoji: "🧟" },
  ]);
});

test("badges: exact whitelisted titles only (old emoji-prefixed form tolerated)", () => {
  const c = clone();
  c.badges = [
    "Interviewing at Globex",
    "🤖 AI Couple's Counseling",
    "AI Couple's Counseling",
    "ai couple's counseling",
    "Graveyard Curator at ACME",
    "Calendar Gladiator",
    "On-The-Clock Strategist",
    "🦉 Nocturnal Committer",
    42,
  ];
  assert.deepEqual(validateCard(c).card.badges, ["AI Couple's Counseling", "Nocturnal Committer"]);
  const many = clone();
  many.badges = BADGES.map((b) => b.title);
  assert.equal(validateCard(many).card.badges.length, LIMITS.badges);
});

test("agents: canonical names only", () => {
  const c = clone();
  c.agents = ["claude code", "Claude Code", "acme-internal-bot", "<img src=x>", " Cursor ", "GitHub Copilot", 7];
  assert.deepEqual(validateCard(c).card.agents, ["Claude Code", "Cursor", "GitHub Copilot"]);
});

test("adversarial payload: no client string survives anywhere in the card", () => {
  const c = clone();
  c.hook = "see /home/jagri/acme-payroll 2026-03-04 03:47";
  c.metrics[0] = { key: "prompts", label: "Prompts at ACME payroll", value: 7676, display: "Jane Doe" };
  c.badges = ["Interviewing at Globex", ...c.badges];
  c.agents = ["acme-internal-bot", ...c.agents];
  c.tiers = [{ metric: "Employer", tier: "ACME", emoji: "🏢" }, ...c.tiers];
  const out = JSON.stringify(validateCard(c).card);
  for (const bad of ["ACME", "acme", "Jane", "Globex", "/home/jagri", "acme-payroll", "03:47", "Employer"]) assert.ok(!out.includes(bad), bad);
});

test("scores are clamped to 0..100 and extra fields are stripped", () => {
  const r = validateCard({ ...clone(), chaos_score: 255, caffeine_index: -4, evil: "<script>" });
  assert.equal(r.card.chaos_score, 100);
  assert.equal(r.card.caffeine_index, 0);
  assert.equal("evil" in r.card, false);
});

test("archetype mix: known titles, deduped, clamped", () => {
  const c = clone();
  c.archetype_mix = [
    { title: "The Corporate Phantom", emoji: "👻", pct: 500 },
    { title: "The Corporate Phantom", emoji: "👻", pct: 1 },
    { title: "Made Up", emoji: "👻", pct: 50 },
    { title: "The Silicon Taskmaster", emoji: "x", pct: NaN },
  ];
  assert.deepEqual(validateCard(c).card.archetype_mix, [{ title: "The Corporate Phantom", emoji: "👻", pct: 100 }]);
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
