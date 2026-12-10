#!/usr/bin/env node
// End-to-end smoke test: starts `wrangler dev --local` on a throwaway D1 state dir, exercises
// the API + pages, simulates a GitHub claim through the test-only route, then stops wrangler.
//
//   npm run smoke            # run and clean up
//   npm run smoke -- --keep  # leave the server running (prints PID) for manual poking

import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const keep = process.argv.includes("--keep");
const port = Number(process.env.SMOKE_PORT || 8799);
const base = `http://127.0.0.1:${port}`;
const wranglerBin = join(root, "node_modules", "wrangler", "bin", "wrangler.js");
const persist = mkdtempSync(join(tmpdir(), "ww-smoke-"));
const sample = JSON.parse(readFileSync(join(root, "test", "sample-share.json"), "utf8"));
// Daily image budget for this run: room for exactly one stored test PNG (ogPng() is hoisted).
const OG_BUDGET = Math.floor(ogPng().length * 1.5);

let failures = 0;
let passes = 0;
async function check(name, fn) {
  try {
    await fn();
    passes++;
    console.log(`  ok   ${name}`);
  } catch (e) {
    failures++;
    console.log(`  FAIL ${name}\n       ${e.message.split("\n").join("\n       ")}`);
  }
}

// --- start wrangler ---------------------------------------------------------
console.log(`applying migrations to ${persist}`);
const mig = spawnSync(process.execPath, [wranglerBin, "d1", "migrations", "apply", "workwrapped-leaderboard", "--local", "--persist-to", persist], {
  cwd: root,
  encoding: "utf8",
  env: { ...process.env, CI: "1" },
});
if (mig.status !== 0) {
  console.error(mig.stdout, mig.stderr);
  process.exit(1);
}

console.log(`starting wrangler dev on ${base}`);
const dev = spawn(
  process.execPath,
  [wranglerBin, "dev", "--local", "--ip", "127.0.0.1", "--port", String(port), "--persist-to", persist,
    "--var", "ENABLE_TEST_ROUTES:1", "--var", "RATE_LIMIT_CARDS_PER_HOUR:12", "--var", "GITHUB_CLIENT_ID:", "--var", "GITHUB_CLIENT_SECRET:", "--var", "PUBLIC_ORIGIN:", "--var", `GLOBAL_OG_BYTES_PER_DAY:${OG_BUDGET}`, "--local-upstream", `127.0.0.1:${port}`,
    "--show-interactive-dev-session=false"],
  { cwd: root, env: { ...process.env, CI: "1" }, stdio: ["ignore", "pipe", "pipe"] }
);
let devLog = "";
dev.stdout.on("data", (d) => (devLog += d));
dev.stderr.on("data", (d) => (devLog += d));

function stop() {
  if (keep) {
    console.log(`\nwrangler dev left running: PID ${dev.pid} at ${base} (state: ${persist})`);
    return;
  }
  if (process.platform === "win32") spawnSync("taskkill", ["/PID", String(dev.pid), "/T", "/F"], { stdio: "ignore" });
  else dev.kill("SIGTERM");
  try {
    rmSync(persist, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  } catch {}
}

async function waitReady() {
  const deadline = Date.now() + 90_000;
  while (Date.now() < deadline) {
    if (dev.exitCode !== null) throw new Error("wrangler exited early:\n" + devLog);
    try {
      const r = await fetch(base + "/");
      if (r.status === 200) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error("wrangler dev did not become ready:\n" + devLog);
}

// --- helpers ----------------------------------------------------------------
function crc32(buf) {
  let crc = 0xffffffff;
  for (const b of buf) {
    let c = (crc ^ b) & 0xff;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crc = (crc >>> 8) ^ c;
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}
function ogPng() {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(1200, 0);
  ihdr.writeUInt32BE(630, 4);
  ihdr[8] = 8; ihdr[9] = 2;
  const rows = Buffer.alloc((1200 * 3 + 1) * 630, 0x22);
  for (let y = 0; y < 630; y++) rows[y * (1200 * 3 + 1)] = 0;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("tEXt", Buffer.from("Comment\0C:/Users/someone/secret")),
    chunk("IDAT", deflateSync(rows)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const post = (path, body, headers = {}) =>
  fetch(base + path, { method: "POST", headers: { "content-type": "application/json", ...headers }, body: typeof body === "string" ? body : JSON.stringify(body) });
const text = async (path) => {
  const r = await fetch(base + path);
  return { r, t: await r.text() };
};
const testClaim = (card, token, login, gh_id) => post("/__test/claim", { card, token, login, gh_id, avatar_url: "" });
const tokenOf = (claimUrl) => new URL(claimUrl).searchParams.get("token");

// --- run --------------------------------------------------------------------
try {
  await waitReady();
  console.log("server ready\n");

  const png = ogPng();
  let A; // card with uploaded image
  let B; // card without image (same user/year as A later)

  await check("CORS preflight allows Origin: null", async () => {
    const r = await fetch(base + "/api/cards", {
      method: "OPTIONS",
      headers: { origin: "null", "access-control-request-method": "POST", "access-control-request-headers": "content-type" },
    });
    assert.equal(r.status, 204);
    assert.equal(r.headers.get("access-control-allow-origin"), "*");
    assert.equal(r.headers.get("access-control-allow-credentials"), null);
  });

  await check("POST /api/cards creates a card (with og_png)", async () => {
    const r = await post("/api/cards", { card: sample, og_png: "data:image/png;base64," + png.toString("base64") }, { origin: "null" });
    const j = await r.json();
    assert.equal(r.status, 201, JSON.stringify(j));
    assert.match(j.id, /^[2-9a-km-np-zA-HJ-NP-Z]{12}$/);
    assert.equal(j.url, `${base}/c/${j.id}`);
    assert.ok(j.claim_url.startsWith(`${base}/auth/github?card=${j.id}&token=`));
    assert.match(j.delete_token, /^[A-Za-z0-9_-]{43}$/);
    assert.equal(j.og_image, "uploaded");
    assert.equal(r.headers.get("access-control-allow-origin"), "*");
    assert.equal(r.headers.get("set-cookie"), null);
    A = j;
  });

  await check("POST /api/cards rejects bad payloads (400) and huge bodies (413)", async () => {
    let r = await post("/api/cards", { card: { ...sample, archetype_title: "Buy followers now" } });
    assert.equal(r.status, 400);
    r = await post("/api/cards", { card: { ...sample, schema: 9 } });
    assert.equal(r.status, 400);
    r = await post("/api/cards", "{nope");
    assert.equal(r.status, 400);
    r = await post("/api/cards", { card: sample, og_png: "x".repeat(700 * 1024) });
    assert.equal(r.status, 413);
  });

  await check("bad og_png is ignored, card still created with default image", async () => {
    const r = await post("/api/cards", { card: { ...sample, chaos_score: 42, archetype_title: "The Corporate Phantom", archetype_emoji: "👻" }, og_png: "data:image/png;base64,iVBORw0KGgo=" });
    const j = await r.json();
    assert.equal(r.status, 201);
    assert.equal(j.og_image, "default");
    B = j;
  });

  await check("GET /c/:id renders the card with OG/Twitter meta and CSP", async () => {
    const { r, t } = await text(`/c/${A.id}`);
    assert.equal(r.status, 200);
    assert.match(r.headers.get("content-security-policy") ?? "", /default-src 'none'/);
    assert.ok(t.includes("The Serial Weekend Founder"));
    assert.ok(t.includes(`<meta property="og:image" content="${base}/c/${A.id}/og.png">`));
    assert.ok(t.includes('name="twitter:card" content="summary_large_image"'));
    assert.ok(t.includes("Agent apologies") && t.includes("311 apologies"), "server-rendered metric label/display");
    assert.ok(t.includes('<meta property="og:description" content="7,676 prompts to coding agents. 2,188 of them in rage. Chaos score 87/100.">'));
    assert.ok(t.includes('name="robots" content="noindex"'), "unclaimed card is noindex");
    assert.ok(t.includes(`<code id="install-cmd">npx workwrapped</code>`));
  });

  await check("GET /c/:id/og.png serves the uploaded PNG (metadata stripped)", async () => {
    const r = await fetch(`${base}/c/${A.id}/og.png`);
    assert.equal(r.status, 200);
    assert.equal(r.headers.get("content-type"), "image/png");
    const buf = Buffer.from(await r.arrayBuffer());
    assert.equal(buf.readUInt32BE(16), 1200);
    assert.equal(buf.readUInt32BE(20), 630);
    assert.ok(!buf.toString("latin1").includes("secret"));
    assert.equal(buf.length, png.length - (12 + "Comment\0C:/Users/someone/secret".length));
  });

  await check("daily image byte budget: next image is dropped, card still created", async () => {
    const r = await post("/api/cards", { card: sample, og_png: "data:image/png;base64," + png.toString("base64") });
    const j = await r.json();
    assert.equal(r.status, 201, JSON.stringify(j));
    assert.equal(j.og_image, "default");
    const del = await fetch(`${base}/api/cards/${j.id}`, { method: "DELETE", headers: { authorization: `Bearer ${j.delete_token}` } });
    assert.equal(del.status, 200);
  });

  await check("HSTS on Worker responses; static headers from public/_headers", async () => {
    for (const p of ["/", `/c/${A.id}`, "/api/leaderboard", "/nope"])
      assert.equal((await fetch(base + p)).headers.get("strict-transport-security"), "max-age=31536000; includeSubDomains", p);
    const demo = await fetch(base + "/demo/");
    assert.equal(demo.status, 200);
    assert.equal(demo.headers.get("x-content-type-options"), "nosniff");
    assert.equal(demo.headers.get("referrer-policy"), "no-referrer");
    assert.equal(demo.headers.get("strict-transport-security"), "max-age=31536000; includeSubDomains");
    assert.match(demo.headers.get("content-security-policy") ?? "", /^default-src 'none'; script-src 'unsafe-inline';.*connect-src https:\/\/wrapped\.crossroom\.dev;/);
    const fav = await fetch(base + "/favicon.svg");
    assert.equal(fav.headers.get("x-content-type-options"), "nosniff");
    assert.match(fav.headers.get("content-security-policy") ?? "", /default-src 'none'/);
  });

  await check("GET /c/:id/og.png falls back to the default PNG", async () => {
    const r = await fetch(`${base}/c/${B.id}/og.png`);
    assert.equal(r.status, 200);
    assert.equal(r.headers.get("content-type"), "image/png");
    const buf = Buffer.from(await r.arrayBuffer());
    assert.equal(buf.length, readFileSync(join(root, "public", "default-og.png")).length);
  });

  await check("unknown card -> 404", async () => {
    assert.equal((await fetch(`${base}/c/zzzzzzzzzzzz`)).status, 404);
    assert.equal((await fetch(`${base}/c/zzzzzzzzzzzz/og.png`)).status, 404);
  });

  await check("leaderboard excludes unclaimed cards", async () => {
    const { r, t } = await text("/?year=2026");
    assert.equal(r.status, 200);
    assert.ok(!t.includes(A.id) && !t.includes(B.id));
    const j = await (await fetch(`${base}/api/leaderboard?year=2026`)).json();
    assert.ok(j.categories.every((c) => c.entries.length === 0));
  });

  await check("claim link without OAuth secrets shows 'not configured' page", async () => {
    const { r, t } = await text(`/auth/github?card=${A.id}&token=${tokenOf(A.claim_url)}`);
    assert.equal(r.status, 503);
    assert.ok(t.includes("Public board not configured"));
  });

  await check("claim with wrong token is rejected", async () => {
    const r = await testClaim(A.id, "x".repeat(43), "octocat", 583231);
    assert.equal(r.status, 400);
  });

  await check("simulated GitHub claim lists the card on the board", async () => {
    const r = await testClaim(A.id, tokenOf(A.claim_url), "octocat", 583231);
    assert.equal(r.status, 200, await r.text());
    const { t } = await text("/?year=2026");
    assert.ok(t.includes(`/c/${A.id}`) && t.includes("@octocat"));
    assert.ok(t.includes("100%") && t.includes("Serial Weekend Founders"), "archetype strip");
    const card = await text(`/c/${A.id}`);
    assert.ok(card.t.includes("https://github.com/octocat") && !card.t.includes('name="robots"'));
  });

  await check("claim needs an explicit confirm POST with the CSRF token (single use)", async () => {
    const r0 = await post("/api/cards", { card: { ...sample, year: 2023 } });
    const C = await r0.json();
    assert.equal(r0.status, 201, JSON.stringify(C));
    const q = new URLSearchParams({ card: C.id, token: tokenOf(C.claim_url), login: "smoke-user", gh_id: "31337" });
    const pend = await fetch(`${base}/__test/pending?${q}`);
    const html = await pend.text();
    assert.equal(pend.status, 200, html.slice(0, 300));
    assert.ok(html.includes("Put this card on the 2023 board as @smoke-user?"));
    const sc = pend.headers.getSetCookie().find((c) => c.startsWith("ww_claim="));
    assert.ok(sc && sc.includes("SameSite=Strict") && sc.includes("HttpOnly") && sc.includes("Path=/auth/github"), sc);
    const cookie = sc.split(";")[0];
    const csrf = html.match(/name="csrf" value="([0-9a-f]{64})"/)[1];
    let j = await (await fetch(`${base}/api/leaderboard?year=2023`)).json();
    assert.ok(j.categories.every((c) => c.entries.length === 0), "nothing listed before confirm");
    const send = (body, headers = {}) =>
      fetch(`${base}/auth/github/confirm`, { method: "POST", redirect: "manual", headers: { "content-type": "application/x-www-form-urlencoded", cookie, ...headers }, body });
    assert.equal((await send("csrf=" + "0".repeat(64))).status, 403);
    assert.equal((await send("csrf=" + csrf, { origin: "https://evil.example" })).status, 403);
    const ok = await send("csrf=" + csrf, { origin: base });
    assert.equal(ok.status, 303);
    assert.equal(ok.headers.get("location"), `/c/${C.id}?claimed=1`);
    j = await (await fetch(`${base}/api/leaderboard?year=2023`)).json();
    assert.ok(j.categories.find((c) => c.id === "chaos").entries.some((e) => e.card === C.id && e.login === "smoke-user"));
    assert.equal((await send("csrf=" + csrf)).status, 400, "replay refused");
    assert.equal((await fetch(`${base}/api/cards/${C.id}`, { method: "DELETE", headers: { authorization: `Bearer ${C.delete_token}` } })).status, 200);
  });

  await check("a card can't be claimed by a second GitHub account", async () => {
    const r = await testClaim(A.id, tokenOf(A.claim_url), "mallory", 999);
    assert.equal(r.status, 400);
    assert.equal((await r.json()).result, "taken");
  });

  await check("one entry per GitHub user per year: latest claim wins", async () => {
    const r = await testClaim(B.id, tokenOf(B.claim_url), "octocat", 583231);
    assert.equal(r.status, 200);
    const j = await (await fetch(`${base}/api/leaderboard?year=2026`)).json();
    const chaos = j.categories.find((c) => c.id === "chaos").entries;
    assert.equal(chaos.length, 1);
    assert.equal(chaos[0].card, B.id);
    assert.equal(chaos[0].value, 42);
  });

  await check("unlist requires the delete token and removes the card from the board", async () => {
    let r = await post(`/api/cards/${B.id}/unlist`, { delete_token: A.delete_token });
    assert.equal(r.status, 404);
    r = await post(`/api/cards/${B.id}/unlist`, {}, { authorization: `Bearer ${B.delete_token}` });
    assert.equal(r.status, 200);
    const { t } = await text("/?year=2026");
    assert.ok(!t.includes(`/c/${B.id}`));
  });

  await check("DELETE removes the card and its image", async () => {
    let r = await fetch(`${base}/api/cards/${A.id}`, { method: "DELETE", headers: { authorization: "Bearer " + "y".repeat(43) } });
    assert.equal(r.status, 404);
    r = await fetch(`${base}/api/cards/${A.id}`, { method: "DELETE", headers: { authorization: `Bearer ${A.delete_token}` } });
    assert.equal(r.status, 200);
    assert.equal((await fetch(`${base}/c/${A.id}`)).status, 404);
    assert.equal((await fetch(`${base}/c/${A.id}/og.png`)).status, 404);
  });

  // The audit's adversarial payload: accepted (201) but none of its free text may surface on
  // the card page, OG/Twitter meta, /api/leaderboard JSON or the board.
  const BAD = ["ACME", "acme", "Jane Doe", "Globex", "/home/jagri", "03:47", "2026-03-04", "Employer"];
  const noBad = (where, t) => {
    const plain = t.replace(/&#(\d+);/g, (_, n) => String.fromCharCode(Number(n)));
    for (const b of BAD) assert.ok(!plain.includes(b), `${where} contains ${JSON.stringify(b)}`);
  };
  let ADV;
  await check("adversarial payload: free text dropped from page, meta, API and board", async () => {
    const c = structuredClone(sample);
    c.year = 2025;
    c.hook = "see /home/jagri/acme-payroll 2026-03-04 03:47";
    c.metrics[0] = { key: "prompts", label: "Prompts at ACME payroll", value: 7676, display: "Jane Doe" };
    c.badges = ["Interviewing at Globex", ...c.badges];
    c.agents = ["acme-internal-bot", ...c.agents];
    c.tiers = [{ metric: "Employer", tier: "ACME", emoji: "🏢" }, ...c.tiers];
    const r = await post("/api/cards", { card: c });
    ADV = await r.json();
    assert.equal(r.status, 201, JSON.stringify(ADV));
    assert.equal((await testClaim(ADV.id, tokenOf(ADV.claim_url), "adv-user", 4242)).status, 200);
    const page = await text(`/c/${ADV.id}`);
    assert.equal(page.r.status, 200);
    noBad("card page", page.t);
    assert.ok(page.t.includes("Prompts sent") && page.t.includes("7,676 prompts"));
    assert.ok(page.t.includes('name="twitter:description" content="7,676 prompts to coding agents. 2,188 of them in rage. Chaos score 87/100."'));
    const api = await fetch(`${base}/api/leaderboard?year=2025`);
    const apiText = await api.text();
    noBad("/api/leaderboard", apiText);
    assert.ok(JSON.parse(apiText).categories.find((x) => x.id === "rage").entries.some((e) => e.card === ADV.id));
    const board = await text("/?year=2025");
    noBad("board", board.t);
    assert.ok(board.t.includes(`/c/${ADV.id}`));
  });

  await check("legacy stored card (old free-text rules) is re-sanitized on render", async () => {
    const id = "LegacyCard22";
    const token = "L".repeat(43);
    const old = structuredClone(sample);
    old.year = 2024;
    old.archetype_emoji = "🇺🇸";
    old.hook = "see /home/jagri/acme-payroll 2026-03-04 03:47";
    old.metrics[0] = { key: "prompts", label: "Prompts at ACME payroll", value: 7676, display: "Jane Doe" };
    old.metrics.push({ key: "meeting_hours", label: "Meetings with Jane Doe", value: 3, display: "3 h" });
    old.badges = ["Interviewing at Globex", "🤖 AI Couple's Counseling"];
    old.agents = ["acme-internal-bot", "Claude Code"];
    old.tiers = [{ metric: "Employer", tier: "ACME", emoji: "🏢" }];
    const q = (s) => "'" + String(s).replace(/'/g, "''") + "'";
    const hash = createHash("sha256").update(token).digest("hex");
    const sql = `INSERT INTO cards (id, year, archetype_title, payload, created_at, claim_hash, delete_hash, has_image, chaos_score, rage_prompts)
      VALUES (${q(id)}, 2024, ${q(old.archetype_title)}, ${q(JSON.stringify(old))}, 0, ${q(hash)}, ${q(hash)}, 0, 87, 2188);`;
    const file = join(persist, "legacy.sql");
    writeFileSync(file, sql);
    const ex = spawnSync(process.execPath, [wranglerBin, "d1", "execute", "workwrapped-leaderboard", "--local", "--persist-to", persist, "--file", file], {
      cwd: root,
      encoding: "utf8",
      env: { ...process.env, CI: "1" },
    });
    assert.equal(ex.status, 0, ex.stdout + ex.stderr);
    assert.equal((await testClaim(id, token, "legacy-user", 4343)).status, 200);
    const page = await text(`/c/${id}`);
    assert.equal(page.r.status, 200);
    noBad("legacy card page", page.t);
    assert.ok(!page.t.includes("🇺🇸") && page.t.includes("🪦"), "canonical archetype emoji");
    assert.ok(page.t.includes("AI Couple&#39;s Counseling") && page.t.includes("Claude Code"));
    const board = await text("/?year=2024");
    noBad("legacy board", board.t);
    assert.ok(board.t.includes(`/c/${id}`) && !board.t.includes("🇺🇸"));
    noBad("legacy /api/leaderboard", await (await fetch(`${base}/api/leaderboard?year=2024`)).text());
  });

  await check("anonymous listing: /list + /unlist with the delete token, board + verified filter, counters", async () => {
    const stats0 = await (await fetch(`${base}/api/stats?year=2022`)).json();
    assert.equal(stats0.cards_total, 0);
    const r0 = await post("/api/cards", { card: { ...sample, year: 2022, chaos_score: 66 } });
    const D = await r0.json();
    assert.equal(r0.status, 201, JSON.stringify(D));
    const s1 = await (await fetch(`${base}/api/stats?year=2022`)).json();
    assert.equal(s1.cards_total, 1);
    assert.equal(s1.on_board, 0);
    assert.equal((await post(`/api/cards/${D.id}/list`, { delete_token: "z".repeat(43) })).status, 404, "bad token");
    let r = await post(`/api/cards/${D.id}/list`, { delete_token: D.delete_token });
    assert.equal(r.status, 200);
    assert.equal((await r.json()).listed, "anonymous");
    assert.equal((await post(`/api/cards/${D.id}/list`, { delete_token: D.delete_token })).status, 200, "idempotent");
    const s2 = await (await fetch(`${base}/api/stats?year=2022`)).json();
    assert.deepEqual([s2.on_board, s2.listed_anon, s2.listed_github], [1, 1, 0]);
    let j = await (await fetch(`${base}/api/leaderboard?year=2022`)).json();
    const e = j.categories.find((c) => c.id === "chaos").entries;
    assert.deepEqual(e, [{ card: D.id, login: null, avatar: null, verified: false, archetype: sample.archetype_title, value: 66 }]);
    j = await (await fetch(`${base}/api/leaderboard?year=2022&verified=1`)).json();
    assert.ok(j.categories.every((c) => c.entries.length === 0), "verified-only hides it");
    const home = await text("/?year=2022");
    assert.ok(home.t.includes(`/c/${D.id}`) && home.t.includes("<span>Anonymous</span>"));
    assert.ok(home.t.includes("<b>1</b> dev wrapped in 2022") && home.t.includes("Who&rsquo;s who"));
    assert.ok(!(await text("/?year=2022&verified=1")).t.includes(`/c/${D.id}`));
    const card = await text(`/c/${D.id}`);
    assert.ok(card.t.includes("On the 2022 board anonymously"));
    r = await post(`/api/cards/${D.id}/unlist`, { delete_token: D.delete_token });
    assert.equal(r.status, 200);
    assert.ok(!(await text("/?year=2022")).t.includes(`/c/${D.id}`));
    const s3 = await (await fetch(`${base}/api/stats?year=2022`)).json();
    assert.deepEqual([s3.cards_total, s3.on_board], [1, 0], "unlist keeps the card counted");
    const del = await fetch(`${base}/api/cards/${D.id}`, { method: "DELETE", headers: { authorization: `Bearer ${D.delete_token}` } });
    assert.equal(del.status, 200);
    const s4 = await (await fetch(`${base}/api/stats?year=2022`)).json();
    assert.deepEqual([s4.cards_total, s4.on_board], [0, 0], "owner delete takes it back out");
    assert.equal(s4.archetypes.find((a) => a.title === sample.archetype_title).n, 0);
  });

  await check("per-IP rate limit kicks in (429)", async () => {
    let last = 0;
    for (let i = 0; i < 15 && last !== 429; i++) last = (await post("/api/cards", { card: sample })).status;
    assert.equal(last, 429);
  });
} catch (e) {
  failures++;
  console.error(e);
} finally {
  stop();
}

console.log(`\n${passes} passed, ${failures} failed`);
process.exit(failures ? 1 : 0);
