// GET /api/cards/:id/rank: the deck's "You'd be #3 of 15" preview. Real Worker handlers,
// in-memory D1 (migrations applied, incl. 0003's partial covering index).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import worker from "../../src/index.js";
import { makeD1 } from "./d1-shim.js";
import { RANK_READS_PER_HOUR } from "../../src/limits.js";

const SECRET = "unit-test-secret-0123456789abcdef";
const ORIGIN = "https://wrapped.example";
const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
const YEAR = sample.year;

const makeEnv = (vars = {}) => ({ DB: makeD1(), APP_SECRET: SECRET, PUBLIC_ORIGIN: ORIGIN, ENABLE_TEST_ROUTES: "1", ...vars });
const ctx = { waitUntil: (p) => p, passThroughOnException() {} };
const call = (env, path, init = {}) => worker.fetch(new Request(ORIGIN + path, init), env, ctx);
let ipSeq = 0;
const nextIp = () => `203.0.113.${(ipSeq++ % 250) + 1}`;

/** A card with the given chaos score and board metrics (others keep the sample's values). */
function cardWith(chaos, set = {}, year = YEAR) {
  const card = structuredClone(sample);
  card.year = year;
  card.chaos_score = chaos;
  card.metrics = card.metrics.map((m) => (m.key in set ? { ...m, value: set[m.key] } : m));
  return card;
}
async function create(env, card) {
  const r = await call(env, "/api/cards", {
    method: "POST",
    headers: { "content-type": "application/json", "cf-connecting-ip": nextIp() },
    body: JSON.stringify({ card }),
  });
  assert.equal(r.status, 201);
  return r.json();
}
async function listAnon(env, c) {
  const r = await call(env, `/api/cards/${c.id}/list`, {
    method: "POST",
    headers: { "content-type": "application/json", "cf-connecting-ip": nextIp() },
    body: JSON.stringify({ delete_token: c.delete_token }),
  });
  assert.equal(r.status, 200);
}
let ghSeq = 5000;
async function claim(env, c) {
  const r = await call(env, "/__test/claim", {
    method: "POST",
    body: JSON.stringify({ card: c.id, token: new URL(c.claim_url).searchParams.get("token"), login: `dev${ghSeq}`, gh_id: ghSeq++, avatar_url: "" }),
  });
  assert.equal(r.status, 200);
}
async function rank(env, id, ip = "198.18.0.1") {
  const r = await call(env, `/api/cards/${id}/rank`, { headers: { "cf-connecting-ip": ip } });
  return { status: r.status, headers: r.headers, body: await r.json() };
}
/** Listed (half GitHub, half anonymous) cards with these chaos scores. */
async function seed(env, scores, set = () => ({})) {
  const out = [];
  for (const [i, s] of scores.entries()) {
    const c = await create(env, cardWith(s, set(i)));
    if (i % 2) await listAnon(env, c);
    else await claim(env, c);
    out.push(c);
  }
  return out;
}

test("rank: empty board -> #1 of 1, unlisted; headers", async () => {
  const env = makeEnv();
  const c = await create(env, cardWith(42));
  const r = await rank(env, c.id);
  assert.equal(r.status, 200);
  assert.equal(r.headers.get("cache-control"), "no-store");
  assert.equal(r.headers.get("access-control-allow-origin"), "*");
  assert.deepEqual(Object.keys(r.body).sort(), ["best", "listed", "metric", "of", "percentile", "rank", "value", "year"]);
  assert.equal(r.body.year, YEAR);
  assert.equal(r.body.metric, "chaos_score");
  assert.equal(r.body.value, 42);
  assert.equal(r.body.rank, 1);
  assert.equal(r.body.of, 1);
  assert.equal(r.body.percentile, 1);
  assert.equal(r.body.listed, false);
  assert.equal(r.body.best.rank, 1);
  assert.equal(r.body.best.of, 1);
});

test("rank: ties share a rank; unlisted cards don't count; unlisted card adds itself to `of`", async () => {
  const env = makeEnv();
  await seed(env, [95, 90, 90, 80, 70]);
  // Unlisted cards (higher scores) never count.
  await create(env, cardWith(99));
  await create(env, cardWith(98));

  const tie = await create(env, cardWith(90));
  let r = (await rank(env, tie.id)).body;
  assert.deepEqual([r.rank, r.of, r.listed], [2, 6, false], "ties with the two 90s -> #2 of 5+1");
  assert.equal(r.percentile, Math.round((2 / 6) * 10000) / 10000);

  const low = await create(env, cardWith(10));
  r = (await rank(env, low.id)).body;
  assert.deepEqual([r.rank, r.of], [6, 6]);

  const top = await create(env, cardWith(100));
  r = (await rank(env, top.id)).body;
  assert.deepEqual([r.rank, r.of], [1, 6]);
});

test("rank: listed card counts once (itself included in `of`); GitHub vs anonymous", async () => {
  const env = makeEnv();
  await seed(env, [95, 90, 80]);
  const c = await create(env, cardWith(85));
  let r = (await rank(env, c.id)).body;
  assert.deepEqual([r.rank, r.of, r.listed], [3, 4, false]);

  await listAnon(env, c);
  r = (await rank(env, c.id)).body;
  assert.deepEqual([r.rank, r.of, r.listed], [3, 4, "anonymous"], "same numbers once listed");

  await claim(env, c);
  r = (await rank(env, c.id)).body;
  assert.deepEqual([r.rank, r.of, r.listed], [3, 4, "github"]);
});

test("rank: other years never count", async () => {
  const env = makeEnv();
  const other = await create(env, cardWith(99, {}, YEAR - 1));
  await listAnon(env, other);
  const c = await create(env, cardWith(50));
  const r = (await rank(env, c.id)).body;
  assert.deepEqual([r.rank, r.of], [1, 1]);
});

test("rank: best = board metric with the best rank (value > 0), else null", async () => {
  const env = makeEnv();
  // Everyone out-chaoses and out-spends the probe card, but it has the most rage prompts.
  await seed(env, [95, 90, 85, 80], () => ({ rage_prompts: 100, spend_usd: 99999, abandoned_startups: 50, uptime_days: 300, agent_commit_pct: 99, late_night_commits: 9999 }));
  const c = await create(env, cardWith(10, { rage_prompts: 5000 }));
  let r = (await rank(env, c.id)).body;
  assert.equal(r.rank, 5);
  assert.deepEqual(r.best, { metric: "rage_prompts", label: "Rage prompts", rank: 1, of: 5 });

  // Zero values never make "best" (a 0 tying with other 0s is no achievement).
  const env2 = makeEnv();
  const zero = await create(env2, cardWith(0, { rage_prompts: 0, spend_usd: 0, abandoned_startups: 0, uptime_days: 0, agent_commit_pct: 0, late_night_commits: 0 }));
  r = (await rank(env2, zero.id)).body;
  assert.equal(r.rank, 1);
  assert.equal(r.best, null);

  // Chaos can be the best metric too (ties on rank: better rank/of wins, then board order).
  const env3 = makeEnv();
  const champ = await create(env3, cardWith(100));
  r = (await rank(env3, champ.id)).body;
  assert.equal(r.best.metric, "chaos_score");
});

test("rank: unknown or malformed id -> 404 (no store)", async () => {
  const env = makeEnv();
  for (const id of ["zzzzzzzzzzzz", "abc", "..%2Fetc"]) {
    const r = await rank(env, id);
    assert.equal(r.status, 404, id);
    assert.equal(r.headers.get("cache-control"), "no-store");
  }
  // A deleted card is gone from /rank too.
  const c = await create(env, cardWith(50));
  await call(env, `/api/cards/${c.id}`, { method: "DELETE", headers: { authorization: `Bearer ${c.delete_token}` } });
  assert.equal((await rank(env, c.id)).status, 404);
});

test("rank: per-network rate limit", async () => {
  const env = makeEnv();
  const c = await create(env, cardWith(50));
  for (let i = 0; i < RANK_READS_PER_HOUR; i++) assert.equal((await rank(env, c.id, "198.18.9.9")).status, 200);
  const r = await rank(env, c.id, "198.18.9.9");
  assert.equal(r.status, 429);
  assert.equal((await rank(env, c.id, "198.18.9.10")).status, 200, "other networks unaffected");
});

test("rank: the aggregate is an index-only scan of listed rows (0003)", () => {
  const env = makeEnv();
  const plan = env.DB.raw
    .prepare(
      `EXPLAIN QUERY PLAN SELECT COUNT(chaos_score), SUM(chaos_score > ?) FROM cards WHERE (listed = 1 OR listed_anon = 1) AND year = ?`
    )
    .all(1, YEAR)
    .map((r) => r.detail)
    .join(" | ");
  assert.match(plan, /COVERING INDEX cards_on_board_year/);
});
