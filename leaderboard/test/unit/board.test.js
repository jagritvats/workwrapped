// Anonymous board listing (POST /api/cards/:id/list + /unlist), the verified-only filter,
// global counters (exact across create / list / unlist / claim / delete; expiry never touches
// them), the 0002 migration backfill and /api/stats. Real Worker handlers, in-memory D1.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import worker from "../../src/index.js";
import { makeD1 } from "./d1-shim.js";

const SECRET = "unit-test-secret-0123456789abcdef";
const ORIGIN = "https://wrapped.example";
const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
const YEAR = sample.year;

const makeEnv = (vars = {}) => ({ DB: makeD1(), APP_SECRET: SECRET, PUBLIC_ORIGIN: ORIGIN, ...vars });
const ctx = { waitUntil: (p) => p, passThroughOnException() {} };
const call = (env, path, init = {}) => worker.fetch(new Request(ORIGIN + path, init), env, ctx);
let ipSeq = 0;
const nextIp = () => `198.51.100.${(ipSeq++ % 250) + 1}`;

async function create(env, card = sample, ip = nextIp()) {
  const r = await call(env, "/api/cards", {
    method: "POST",
    headers: { "content-type": "application/json", "cf-connecting-ip": ip },
    body: JSON.stringify({ card }),
  });
  assert.equal(r.status, 201);
  return r.json();
}
const list = (env, id, token, ip = "192.0.2.99", path = "list") =>
  call(env, `/api/cards/${id}/${path}`, {
    method: "POST",
    headers: { "content-type": "application/json", "cf-connecting-ip": ip },
    body: JSON.stringify({ delete_token: token }),
  });
const unlist = (env, id, token, ip) => list(env, id, token, ip, "unlist");
const del = (env, id, token) => call(env, `/api/cards/${id}`, { method: "DELETE", headers: { authorization: `Bearer ${token}` } });
const testClaim = (env, card, login, ghId) =>
  call(env, "/__test/claim", {
    method: "POST",
    body: JSON.stringify({ card: card.id, token: new URL(card.claim_url).searchParams.get("token"), login, gh_id: ghId, avatar_url: "" }),
  });

/** counters for YEAR as a plain object (missing keys = 0 when read via c()). */
function counters(env, year = YEAR) {
  const out = {};
  for (const r of env.DB.raw.prepare("SELECT key, n FROM counters WHERE year = ?").all(year)) out[r.key] = r.n;
  return out;
}
const c = (env, key, year = YEAR) => counters(env, year)[key] ?? 0;
const row = (env, id) => env.DB.raw.prepare("SELECT listed, listed_anon, listed_at, gh_login FROM cards WHERE id = ?").get(id);
const board = async (env, q = "") => (await call(env, `/api/leaderboard?year=${YEAR}${q}`)).json();
const chaosIds = (j) => j.categories.find((x) => x.id === "chaos").entries.map((e) => e.card);

// ---------------------------------------------------------------------------
// list / unlist auth
// ---------------------------------------------------------------------------

test("list: wrong token or unknown card -> same 404; right token -> 200; idempotent", async () => {
  const env = makeEnv();
  const a = await create(env);
  const b = await create(env);
  for (const [id, tok] of [[a.id, b.delete_token], [a.id, "x".repeat(43)], [a.id, ""], ["zzzzzzzzzzzz", a.delete_token], ["../etc", a.delete_token]]) {
    const r = await list(env, id, tok);
    assert.equal(r.status, 404, `${id} ${tok}`);
    assert.equal(r.headers.get("access-control-allow-origin"), "*");
  }
  assert.equal(row(env, a.id).listed_anon, 0);

  let r = await list(env, a.id, a.delete_token);
  assert.equal(r.status, 200);
  assert.deepEqual(await r.json(), { ok: true, id: a.id, year: YEAR, listed: "anonymous", verified: false });
  assert.equal(row(env, a.id).listed_anon, 1);
  assert.ok(row(env, a.id).listed_at > 0);
  assert.equal(c(env, "listed_anon"), 1);

  r = await list(env, a.id, a.delete_token);
  assert.equal(r.status, 200, "idempotent");
  assert.equal((await r.json()).listed, "anonymous");
  assert.equal(c(env, "listed_anon"), 1, "second list doesn't double count");

  // Bearer header works too (same auth as DELETE).
  r = await call(env, `/api/cards/${b.id}/list`, { method: "POST", headers: { authorization: `Bearer ${b.delete_token}` } });
  assert.equal(r.status, 200);
  assert.equal(c(env, "listed_anon"), 2);
});

test("unlist: wrong token 404; right token takes an anonymous card off the board; idempotent", async () => {
  const env = makeEnv();
  const a = await create(env);
  const b = await create(env);
  assert.equal((await list(env, a.id, a.delete_token)).status, 200);
  assert.equal((await unlist(env, a.id, b.delete_token)).status, 404);
  assert.equal(row(env, a.id).listed_anon, 1);
  assert.equal((await unlist(env, a.id, a.delete_token)).status, 200);
  assert.equal(row(env, a.id).listed_anon, 0);
  assert.equal(c(env, "listed_anon"), 0);
  assert.equal((await unlist(env, a.id, a.delete_token)).status, 200, "idempotent");
  assert.equal(c(env, "listed_anon"), 0, "never goes negative from repeats");
  assert.deepEqual(chaosIds(await board(env)), []);
});

test("list on a GitHub-claimed card: claim wins", async () => {
  const env = makeEnv({ ENABLE_TEST_ROUTES: "1" });
  const a = await create(env);
  assert.equal((await testClaim(env, a, "octo", 1)).status, 200);
  let r = await list(env, a.id, a.delete_token);
  assert.equal(r.status, 200);
  assert.deepEqual(await r.json(), { ok: true, id: a.id, year: YEAR, listed: "github", verified: true });
  assert.deepEqual({ ...row(env, a.id), listed_at: 0 }, { listed: 1, listed_anon: 0, listed_at: 0, gh_login: "octo" });
  // Claimed but unlisted: anonymous listing is refused (it would show a claimed card as Anonymous).
  assert.equal((await unlist(env, a.id, a.delete_token)).status, 200);
  r = await list(env, a.id, a.delete_token);
  assert.equal(r.status, 409);
  assert.equal(row(env, a.id).listed_anon, 0);
  assert.equal(c(env, "listed_anon"), 0);
});

test("per-network daily cap on new anonymous listings (default 5); re-listing the same card is free", async () => {
  const env = makeEnv();
  const cards = [];
  for (let i = 0; i < 7; i++) cards.push(await create(env));
  for (let i = 0; i < 5; i++) assert.equal((await list(env, cards[i].id, cards[i].delete_token, "203.0.113.5")).status, 200, `listing ${i}`);
  assert.equal((await list(env, cards[0].id, cards[0].delete_token, "203.0.113.5")).status, 200, "already listed: no new listing");
  const over = await list(env, cards[5].id, cards[5].delete_token, "203.0.113.5");
  assert.equal(over.status, 429);
  assert.match((await over.json()).error, /anonymous board posts/);
  assert.ok(Number(over.headers.get("retry-after")) > 0);
  assert.equal(row(env, cards[5].id).listed_anon, 0);
  assert.equal((await list(env, cards[5].id, cards[5].delete_token, "203.0.113.6")).status, 200, "another network has its own cap");
  const env2 = makeEnv({ ANON_LISTS_PER_DAY: "1" });
  const x = await create(env2);
  const y = await create(env2);
  assert.equal((await list(env2, x.id, x.delete_token, "203.0.113.7")).status, 200);
  assert.equal((await list(env2, y.id, y.delete_token, "203.0.113.7")).status, 429, "ANON_LISTS_PER_DAY var");
  assert.equal(c(env2, "listed_anon"), 1);
});

// ---------------------------------------------------------------------------
// board rendering: anonymous vs verified rows, verified-only filter
// ---------------------------------------------------------------------------

test("board shows anonymous and verified entries; ?verified=1 keeps only verified", async () => {
  const env = makeEnv({ ENABLE_TEST_ROUTES: "1" });
  const anon = await create(env, { ...sample, chaos_score: 99, archetype_title: "The Corporate Phantom", archetype_emoji: "x" });
  const ver = await create(env, { ...sample, chaos_score: 50 });
  const hidden = await create(env, { ...sample, chaos_score: 70 });
  assert.equal((await list(env, anon.id, anon.delete_token)).status, 200);
  assert.equal((await testClaim(env, ver, "octo-cat", 77)).status, 200);

  const j = await board(env);
  assert.equal(j.verified_only, false);
  const chaos = j.categories.find((x) => x.id === "chaos").entries;
  assert.deepEqual(chaos.map((e) => e.card), [anon.id, ver.id], "ordered by value; unlisted card absent");
  assert.deepEqual(chaos[0], { card: anon.id, login: null, avatar: null, verified: false, archetype: "The Corporate Phantom", value: 99 });
  assert.equal(chaos[1].verified, true);
  assert.equal(chaos[1].login, "octo-cat");
  assert.ok(!chaosIds(j).includes(hidden.id));

  const jv = await board(env, "&verified=1");
  assert.equal(jv.verified_only, true);
  assert.deepEqual(chaosIds(jv), [ver.id]);
  assert.deepEqual(jv.archetypes, [{ title: sample.archetype_title, n: 1 }]);

  const home = await (await call(env, `/?year=${YEAR}`)).text();
  const anonRow = home.slice(home.indexOf(`href="/c/${anon.id}"`), home.indexOf("</a>", home.indexOf(`href="/c/${anon.id}"`)));
  assert.match(anonRow, /class="av anon" aria-hidden="true">👻</, "neutral glyph = canonical archetype emoji");
  assert.ok(anonRow.includes("<span>Anonymous</span>"));
  assert.ok(!anonRow.includes("<img") && !anonRow.includes('class="vb"'), "no avatar, no badge");
  const verRow = home.slice(home.indexOf(`href="/c/${ver.id}"`), home.indexOf("</a>", home.indexOf(`href="/c/${ver.id}"`)));
  assert.ok(verRow.includes("@octo-cat") && verRow.includes('class="vb" title="Verified with GitHub"'));
  // Filter: server-rendered links, current one marked; the year form keeps the filter.
  assert.ok(home.includes(`<a href="/?year=${YEAR}" data-keep-hash aria-current="page">All</a>`));
  assert.ok(home.includes(`<a href="/?year=${YEAR}&amp;verified=1" data-keep-hash>`));
  const vhome = await (await call(env, `/?year=${YEAR}&verified=1`)).text();
  assert.ok(!vhome.includes(`/c/${anon.id}`) && vhome.includes(`/c/${ver.id}`));
  assert.ok(vhome.includes('data-keep-hash aria-current="page"><span class="vb"'));
  assert.ok(vhome.includes('<input type="hidden" name="verified" value="1">'));
  assert.ok(!/\son[a-z]+=/i.test(home), "no inline handlers");
});

test("card page: anonymously listed card says so and points to the GitHub upgrade", async () => {
  const env = makeEnv({ ENABLE_TEST_ROUTES: "1" });
  const a = await create(env);
  let t = await (await call(env, `/c/${a.id}`)).text();
  assert.ok(!t.includes("anonymously"));
  assert.ok(t.includes("removed 30 days after"));
  await list(env, a.id, a.delete_token);
  t = await (await call(env, `/c/${a.id}`)).text();
  assert.ok(t.includes(`On the ${YEAR} board anonymously`));
  assert.ok(t.includes("Claim with GitHub"));
  assert.ok(!t.includes("removed 30 days after"), "anon-listed cards don't expire");
  assert.ok(t.includes('name="robots" content="noindex"'));
  await testClaim(env, a, "octo", 5);
  t = await (await call(env, `/c/${a.id}`)).text();
  assert.ok(!t.includes("anonymously") && t.includes("@octo") && t.includes('class="vb"'));
});

// ---------------------------------------------------------------------------
// counters
// ---------------------------------------------------------------------------

test("counters: create / list / unlist / claim (incl. replacing a previous claim) / delete are exact", async () => {
  const env = makeEnv({ ENABLE_TEST_ROUTES: "1" });
  const arch = `archetype:${sample.archetype_title}`;
  const a = await create(env);
  const b = await create(env, { ...sample, archetype_title: "The Corporate Phantom" });
  const z = await create(env, { ...sample, year: 2025 });
  assert.deepEqual(counters(env), { cards_total: 2, [arch]: 1, "archetype:The Corporate Phantom": 1 });
  assert.deepEqual(counters(env, 2025), { cards_total: 1, [arch]: 1 });

  await list(env, a.id, a.delete_token);
  assert.equal(c(env, "listed_anon"), 1);
  // Claiming an anonymous card upgrades it: anon -1, github +1.
  assert.equal((await testClaim(env, a, "dev", 9)).status, 200);
  assert.equal(c(env, "listed_anon"), 0);
  assert.equal(c(env, "listed_github"), 1);
  assert.equal(row(env, a.id).listed_anon, 0);
  // Re-claiming the same card by the same user changes nothing.
  assert.equal((await testClaim(env, a, "dev", 9)).status, 200);
  assert.equal(c(env, "listed_github"), 1);
  // Claiming another card for the same year replaces the first: still 1 on the board.
  assert.equal((await testClaim(env, b, "dev", 9)).status, 200);
  assert.equal(c(env, "listed_github"), 1);
  assert.equal(row(env, a.id).listed, 0);
  // Unlist the GitHub card.
  await unlist(env, b.id, b.delete_token);
  assert.equal(c(env, "listed_github"), 0);
  // Delete a listed anonymous card: everything about it comes back out.
  const d = await create(env);
  await list(env, d.id, d.delete_token);
  assert.equal(c(env, "cards_total"), 3);
  assert.equal((await del(env, d.id, d.delete_token)).status, 200);
  assert.deepEqual(counters(env), { cards_total: 2, [arch]: 1, "archetype:The Corporate Phantom": 1, listed_anon: 0, listed_github: 0 });
  // Delete a GitHub-listed card.
  await testClaim(env, a, "dev", 9);
  assert.equal(c(env, "listed_github"), 1);
  await del(env, a.id, a.delete_token);
  assert.deepEqual(counters(env), { cards_total: 1, [arch]: 0, "archetype:The Corporate Phantom": 1, listed_anon: 0, listed_github: 0 });
  // A bad-token delete changes nothing.
  assert.equal((await del(env, b.id, z.delete_token)).status, 404);
  assert.equal(c(env, "cards_total"), 1);
  assert.deepEqual(counters(env, 2025), { cards_total: 1, [arch]: 1 }, "other year untouched");
});

test("expiry cron deletes old unclaimed unlisted cards, keeps anon-listed ones, never decrements counters", async () => {
  const env = makeEnv();
  const old = await create(env);
  const oldAnon = await create(env);
  const fresh = await create(env);
  await list(env, oldAnon.id, oldAnon.delete_token);
  const t = Math.floor(Date.now() / 1000) - 31 * 86400;
  env.DB.raw.prepare("UPDATE cards SET created_at = ? WHERE id IN (?, ?)").run(t, old.id, oldAnon.id);
  const before = counters(env);
  await worker.scheduled({ cron: "17 3 * * *", scheduledTime: Date.now() }, env, ctx);
  const left = env.DB.raw.prepare("SELECT id FROM cards").all().map((r) => r.id).sort();
  assert.deepEqual(left, [oldAnon.id, fresh.id].sort());
  assert.deepEqual(counters(env), before, "expiry leaves counters alone");
  assert.equal(c(env, "cards_total"), 3);
  // Once unlisted, the old card is back under the 30-day rule.
  await unlist(env, oldAnon.id, oldAnon.delete_token);
  await worker.scheduled({ cron: "17 3 * * *", scheduledTime: Date.now() }, env, ctx);
  assert.deepEqual(env.DB.raw.prepare("SELECT id FROM cards").all().map((r) => r.id), [fresh.id]);
  assert.equal(c(env, "cards_total"), 3);
});

test("migration 0002 backfills counters from existing cards", () => {
  const db = new DatabaseSync(":memory:");
  const mig = (f) => readFileSync(new URL(`../../migrations/${f}`, import.meta.url), "utf8");
  db.exec(mig("0001_init.sql"));
  const ins = db.prepare(
    `INSERT INTO cards (id, year, archetype_title, payload, created_at, claim_hash, delete_hash, gh_id, listed) VALUES (?, ?, ?, '{}', 0, 'h', 'h', ?, ?)`
  );
  ins.run("a1", 2026, "The Corporate Phantom", null, 0);
  ins.run("a2", 2026, "The Corporate Phantom", 1, 1);
  ins.run("a3", 2026, "The Silicon Taskmaster", 2, 0);
  ins.run("a4", 2025, "The Silicon Taskmaster", 3, 1);
  db.exec(mig("0002_anon_listing_counters.sql"));
  const get = (y) => Object.fromEntries(db.prepare("SELECT key, n FROM counters WHERE year = ?").all(y).map((r) => [r.key, r.n]));
  assert.deepEqual(get(2026), {
    cards_total: 3,
    "archetype:The Corporate Phantom": 2,
    "archetype:The Silicon Taskmaster": 1,
    listed_github: 1,
  });
  assert.deepEqual(get(2025), { cards_total: 1, "archetype:The Silicon Taskmaster": 1, listed_github: 1 });
  const cols = db.prepare("PRAGMA table_info(cards)").all().map((r) => r.name);
  assert.ok(cols.includes("listed_anon") && cols.includes("listed_at"));
  assert.equal(db.prepare("SELECT listed_anon FROM cards WHERE id = 'a2'").get().listed_anon, 0);
});

// ---------------------------------------------------------------------------
// /api/stats and the home page stat line / Who's who
// ---------------------------------------------------------------------------

test("/api/stats returns the year's counters (all cards, listed or not), cached 60s", async () => {
  const env = makeEnv({ ENABLE_TEST_ROUTES: "1" });
  const a = await create(env);
  const b = await create(env, { ...sample, archetype_title: "The Corporate Phantom" });
  await create(env, { ...sample, archetype_title: "The Corporate Phantom" });
  await create(env);
  await list(env, a.id, a.delete_token);
  await testClaim(env, b, "octo", 3);
  const r = await call(env, `/api/stats?year=${YEAR}`);
  assert.equal(r.status, 200);
  assert.equal(r.headers.get("cache-control"), "public, max-age=60");
  assert.equal(r.headers.get("access-control-allow-origin"), "*");
  const j = await r.json();
  assert.equal(j.year, YEAR);
  assert.equal(j.cards_total, 4);
  assert.equal(j.on_board, 2);
  assert.equal(j.listed_github, 1);
  assert.equal(j.listed_anon, 1);
  assert.equal(j.archetypes.length, 6, "all six, in config order");
  assert.deepEqual(j.archetypes.find((x) => x.title === "The Corporate Phantom"), { title: "The Corporate Phantom", emoji: "👻", n: 2, pct: 50 });
  assert.equal(j.archetypes.find((x) => x.title === "The Silicon Taskmaster").n, 0);
  // Stray keys (e.g. a retired archetype) never leave the server.
  env.DB.raw.prepare("INSERT INTO counters (year, key, n) VALUES (?, 'archetype:<script>', 5)").run(YEAR);
  const j2 = await (await call(env, `/api/stats?year=${YEAR}`)).json();
  assert.ok(!JSON.stringify(j2).includes("script"));
  const empty = await (await call(env, "/api/stats?year=2031")).json();
  assert.equal(empty.cards_total, 0);
  assert.equal(empty.on_board, 0);

  const home = await (await call(env, `/?year=${YEAR}`)).text();
  assert.ok(home.includes(`<b>4</b> devs wrapped in ${YEAR}`));
  assert.ok(home.includes("<b>2</b> on the board"));
  assert.ok(home.includes("Who&rsquo;s who"));
  assert.match(home, /👻<\/span> Corporate Phantoms<\/span><b>50%<\/b>/);
  // Order: stat line, then the board, then Who's who below it.
  assert.ok(home.indexOf('class="statline"') < home.indexOf('role="tablist"'));
  assert.ok(home.indexOf('role="tablist"') < home.indexOf('class="whos"'));
});

test("stat line formats big numbers", async () => {
  const env = makeEnv();
  env.DB.raw.prepare("INSERT INTO counters (year, key, n) VALUES (?, 'cards_total', 12345), (?, 'listed_github', 1000), (?, 'listed_anon', 234)").run(YEAR, YEAR, YEAR);
  const home = await (await call(env, `/?year=${YEAR}`)).text();
  assert.ok(home.includes("<b>12,345</b> devs wrapped"));
  assert.ok(home.includes("<b>1,234</b> on the board"));
  assert.ok(home.includes("(1,000 verified<span class=\"vb\""));
});
