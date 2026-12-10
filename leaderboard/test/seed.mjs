#!/usr/bin/env node
// Seeds a running local dev server with fictional claimed cards so the board has something to
// show. Requires the test-only claim route:
//   npx wrangler dev --local --var ENABLE_TEST_ROUTES:1
//   node test/seed.mjs [http://127.0.0.1:8787]

import { readFileSync } from "node:fs";

const base = (process.argv[2] || "http://127.0.0.1:8787").replace(/\/$/, "");
const sample = JSON.parse(readFileSync(new URL("./sample-share.json", import.meta.url), "utf8"));

const ARCH = {
  vibe: ["The 2 AM Vibe-Architect", "🌙"],
  cmd: ["The Polite-Turned-Ferocious Prompt Commander", "🤬"],
  founder: ["The Serial Weekend Founder", "🚀"],
  phantom: ["The Corporate Phantom", "👻"],
  meeting: ["The Meeting Survivor & Tab Hoarder", "📅"],
  silicon: ["The Silicon Taskmaster", "🔋"],
};

// [login, archetype, chaos, rage, spend, abandoned, uptime, agentPct, lateNight]
const people = [
  ["segfault-sam", "founder", 91, 2188, 8360, 14, 41.3, 46.5, 389],
  ["nightowl-nadia", "vibe", 84, 640, 2210, 6, 12.1, 71.2, 1022],
  ["yak-shaver", "founder", 77, 120, 940, 23, 8.4, 12.0, 210],
  ["caps-lock-carl", "cmd", 95, 5310, 12940, 3, 19.7, 88.4, 455],
  ["ghost-in-standup", "phantom", 58, 88, 310, 2, 33.0, 5.5, 40],
  ["uptime-ursula", "silicon", 69, 301, 1200, 4, 97.6, 22.0, 133],
  ["calendar-casualty", "meeting", 46, 54, 150, 1, 6.2, 9.1, 18],
  ["prompt-whisperer", "cmd", 88, 3920, 7020, 5, 15.0, 79.9, 512],
  ["weekend-unicorn", "founder", 81, 712, 3300, 19, 22.8, 51.0, 301],
  ["kill-dash-nine", "silicon", 73, 410, 820, 7, 64.0, 18.3, 266],
];

for (const [i, [login, arch, chaos, rage, spend, dead, uptime, pct, late]] of people.entries()) {
  const card = structuredClone(sample);
  [card.archetype_title, card.archetype_emoji] = ARCH[arch];
  card.chaos_score = chaos;
  const set = { rage_prompts: rage, spend_usd: spend, abandoned_startups: dead, uptime_days: uptime, agent_commit_pct: pct, late_night_commits: late };
  card.metrics = card.metrics.map((m) => (m.key in set ? { ...m, value: set[m.key], display: undefined } : m));
  const r = await fetch(`${base}/api/cards`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ card }) });
  const j = await r.json();
  if (r.status !== 201) throw new Error(`create failed: ${JSON.stringify(j)}`);
  const token = new URL(j.claim_url).searchParams.get("token");
  const c = await fetch(`${base}/__test/claim`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ card: j.id, token, login, gh_id: 1000 + i }),
  });
  if (c.status !== 200) throw new Error(`claim failed (is ENABLE_TEST_ROUTES=1?): ${await c.text()}`);
  console.log(`${login.padEnd(20)} ${j.url}`);
}
