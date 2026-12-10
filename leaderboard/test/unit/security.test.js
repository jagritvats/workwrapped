// Security-audit regressions: confirm-before-claim (M3), network rate limits + global daily
// budgets + unclaimed-card expiry (M4), HSTS and static-asset headers (L6).
// Drives the real Worker fetch/scheduled handlers against an in-memory D1 (node:sqlite).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import worker from "../../src/index.js";
import { createPendingClaim, readPendingClaim, checkCsrf, CLAIM_TTL } from "../../src/claim.js";
import { sign } from "../../src/crypto.js";
import { reserveQuota } from "../../src/db.js";
import { rateSubject, utcDay } from "../../src/limits.js";
import { makeD1 } from "./d1-shim.js";

const SECRET = "unit-test-secret-0123456789abcdef";
const ORIGIN = "https://wrapped.example";
const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));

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
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(1200, 0);
ihdr.writeUInt32BE(630, 4);
ihdr[8] = 8;
ihdr[9] = 2;
const PNG = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk("IHDR", ihdr),
  chunk("IDAT", deflateSync(Buffer.alloc((1200 * 3 + 1) * 630))),
  chunk("IEND", Buffer.alloc(0)),
]);
const PNG_URL = "data:image/png;base64," + PNG.toString("base64");

function makeEnv(vars = {}) {
  return { DB: makeD1(), APP_SECRET: SECRET, PUBLIC_ORIGIN: ORIGIN, ...vars };
}
const ctx = { waitUntil: (p) => p, passThroughOnException() {} };
const call = (env, path, init = {}) => worker.fetch(new Request(ORIGIN + path, init), env, ctx);
const createCard = (env, body = { card: sample }, ip = "203.0.113.7") =>
  call(env, "/api/cards", { method: "POST", headers: { "content-type": "application/json", "cf-connecting-ip": ip }, body: JSON.stringify(body) });

// ---------------------------------------------------------------------------
// M4: rate-limit subjects
// ---------------------------------------------------------------------------

test("rateSubject: IPv4 per address, IPv6 per /64, mapped IPv4 as IPv4", () => {
  assert.equal(rateSubject("203.0.113.7"), "v4:203.0.113.7");
  assert.notEqual(rateSubject("203.0.113.7"), rateSubject("203.0.113.8"));
  const a = rateSubject("2001:db8:aa:bb:1:2:3:4");
  assert.equal(a, "v6:2001:db8:aa:bb::/64");
  assert.equal(rateSubject("2001:0DB8:00aa:00bb:ffff:ffff:ffff:ffff"), a);
  assert.equal(rateSubject("2001:db8:aa:bb::1"), a);
  assert.equal(rateSubject("2001:db8:aa:bb::"), a);
  assert.notEqual(rateSubject("2001:db8:aa:bc::1"), a);
  assert.equal(rateSubject("2001:db8::1"), "v6:2001:db8:0:0::/64");
  assert.equal(rateSubject("::1"), "v6:0:0:0:0::/64");
  assert.equal(rateSubject("::ffff:198.51.100.9"), "v4:198.51.100.9");
  assert.equal(rateSubject("fe80::1%eth0"), "v6:fe80:0:0:0::/64");
  assert.equal(rateSubject(null), "unknown");
  for (const bad of ["1:2:3:4:5:6:7:8:9", "1::2::3", "gggg::1", "::ffff:300.1.1.1"]) assert.match(rateSubject(bad), /^other:/, bad);
});

test("cards rate limit is shared across an IPv6 /64 but not across /64s", async () => {
  const env = makeEnv({ RATE_LIMIT_CARDS_PER_HOUR: "2" });
  assert.equal((await createCard(env, undefined, "2001:db8:1:2::a")).status, 201);
  assert.equal((await createCard(env, undefined, "2001:db8:1:2:ffff::b")).status, 201);
  const r = await createCard(env, undefined, "2001:db8:1:2:dead:beef:0:1");
  assert.equal(r.status, 429);
  assert.equal((await createCard(env, undefined, "2001:db8:1:3::a")).status, 201, "next /64 has its own budget");
  assert.equal((await createCard(env, undefined, "198.51.100.1")).status, 201);
});

// ---------------------------------------------------------------------------
// M4: global daily budgets
// ---------------------------------------------------------------------------

test("reserveQuota adds up to the cap atomically and never past it", async () => {
  const env = makeEnv();
  assert.ok(await reserveQuota(env, "q", 60, 100, 60));
  assert.ok(await reserveQuota(env, "q", 40, 100, 60));
  assert.ok(!(await reserveQuota(env, "q", 1, 100, 60)));
  assert.ok(!(await reserveQuota(env, "fresh", 101, 100, 60)));
  const row = env.DB.raw.prepare("SELECT count FROM rate_limits WHERE key = 'q'").get();
  assert.equal(row.count, 100, "a refused reservation adds nothing");
});

test("global daily card cap answers 503 with a friendly message and Retry-After", async () => {
  const env = makeEnv({ GLOBAL_CARDS_PER_DAY: "2" });
  assert.equal((await createCard(env, undefined, "192.0.2.1")).status, 201);
  assert.equal((await createCard(env, undefined, "192.0.2.2")).status, 201);
  const r = await createCard(env, undefined, "192.0.2.3");
  assert.equal(r.status, 503);
  const j = await r.json();
  assert.match(j.error, /today's card limit/);
  const ra = Number(r.headers.get("retry-after"));
  assert.ok(ra > 0 && ra <= 86400);
  assert.equal(r.headers.get("access-control-allow-origin"), "*", "the deck can read the message");
  assert.equal(env.DB.raw.prepare("SELECT COUNT(*) n FROM cards").get().n, 2);
  // Invalid payloads never consume the budget.
  const env2 = makeEnv({ GLOBAL_CARDS_PER_DAY: "1" });
  assert.equal((await createCard(env2, { card: { ...sample, schema: 9 } })).status, 400);
  assert.equal((await createCard(env2)).status, 201);
});

test("global daily image-byte cap: past it cards are accepted with the default image", async () => {
  const env = makeEnv({ GLOBAL_OG_BYTES_PER_DAY: String(Math.floor(PNG.length * 1.5)) });
  let r = await createCard(env, { card: sample, og_png: PNG_URL }, "192.0.2.10");
  let j = await r.json();
  assert.equal(r.status, 201);
  assert.equal(j.og_image, "uploaded");
  r = await createCard(env, { card: sample, og_png: PNG_URL }, "192.0.2.11");
  j = await r.json();
  assert.equal(r.status, 201, "card still created");
  assert.equal(j.og_image, "default");
  assert.equal(env.DB.raw.prepare("SELECT COUNT(*) n FROM card_images").get().n, 1);
  assert.equal(env.DB.raw.prepare("SELECT has_image FROM cards WHERE id = ?").get(j.id).has_image, 0);
  const used = env.DB.raw.prepare("SELECT count FROM rate_limits WHERE key = ?").get(`quota|og_bytes|${utcDay().day}`);
  assert.equal(used.count, PNG.length);
});

// ---------------------------------------------------------------------------
// M4: unclaimed cards expire
// ---------------------------------------------------------------------------

test("scheduled() deletes unclaimed cards older than 30 days (and their images), nothing else", async () => {
  const env = makeEnv();
  const ids = {};
  for (const [name, ip] of [["oldUnclaimed", "192.0.2.20"], ["oldClaimed", "192.0.2.21"], ["newUnclaimed", "192.0.2.22"]]) {
    const r = await createCard(env, { card: sample, og_png: PNG_URL }, ip);
    ids[name] = (await r.json()).id;
  }
  const old = Math.floor(Date.now() / 1000) - 31 * 86400;
  env.DB.raw.prepare("UPDATE cards SET created_at = ? WHERE id IN (?, ?)").run(old, ids.oldUnclaimed, ids.oldClaimed);
  env.DB.raw.prepare("UPDATE cards SET gh_id = 7, gh_login = 'kept', listed = 1 WHERE id = ?").run(ids.oldClaimed);
  await worker.scheduled({ cron: "17 3 * * *", scheduledTime: Date.now() }, env, ctx);
  const left = env.DB.raw.prepare("SELECT id FROM cards ORDER BY id").all().map((r) => r.id).sort();
  assert.deepEqual(left, [ids.oldClaimed, ids.newUnclaimed].sort());
  const imgs = env.DB.raw.prepare("SELECT card_id FROM card_images").all().map((r) => r.card_id).sort();
  assert.deepEqual(imgs, [ids.oldClaimed, ids.newUnclaimed].sort());
});

test("wrangler.jsonc schedules the cleanup cron", () => {
  const cfg = readFileSync(new URL("../../wrangler.jsonc", import.meta.url), "utf8");
  assert.match(cfg, /"triggers":\s*\{\s*"crons":\s*\["[^"]+"\]/);
});

// ---------------------------------------------------------------------------
// M3: confirm before claim
// ---------------------------------------------------------------------------

function mockGithub(user) {
  const real = globalThis.fetch;
  globalThis.fetch = async (input) => {
    const u = String(input instanceof Request ? input.url : input);
    if (u === "https://github.com/login/oauth/access_token") return Response.json({ access_token: "gho_test" });
    if (u === "https://api.github.com/user") return Response.json(user);
    throw new Error("unexpected fetch " + u);
  };
  return () => (globalThis.fetch = real);
}
const cookiesOf = (res) => res.headers.getSetCookie().map((c) => c.split(";")[0]).filter((c) => !c.endsWith("="));
const oauthEnv = () => makeEnv({ GITHUB_CLIENT_ID: "cid", GITHUB_CLIENT_SECRET: "csecret" });
const listed = (env, id) => env.DB.raw.prepare("SELECT listed, gh_login FROM cards WHERE id = ?").get(id);

/** Walks claim link -> GitHub -> callback. Returns the confirmation response + cookie header. */
async function signInAndGetConfirm(env, card, user) {
  const restore = mockGithub(user);
  try {
    const start = await call(env, new URL(card.claim_url).pathname + new URL(card.claim_url).search, { headers: { "cf-connecting-ip": "192.0.2.50" } });
    assert.equal(start.status, 302);
    const state = new URL(start.headers.get("location")).searchParams.get("state");
    const cb = await call(env, `/auth/github/callback?code=abc&state=${state}`, { headers: { cookie: cookiesOf(start).join("; ") } });
    return cb;
  } finally {
    restore();
  }
}
const confirm = (env, cookie, csrf, headers = {}) =>
  call(env, "/auth/github/confirm", {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded", cookie, origin: ORIGIN, "sec-fetch-site": "same-origin", ...headers },
    body: new URLSearchParams(csrf === undefined ? {} : { csrf }).toString(),
  });
const csrfFrom = (html) => html.match(/name="csrf" value="([0-9a-f]{64})"/)?.[1];

test("OAuth callback shows a confirmation page and claims nothing", async () => {
  const env = oauthEnv();
  const card = await (await createCard(env)).json();
  const cb = await signInAndGetConfirm(env, card, { id: 4242, login: "victim", avatar_url: "https://avatars.githubusercontent.com/u/4242?v=4" });
  assert.equal(cb.status, 200);
  const html = await cb.text();
  assert.ok(html.includes("Put this card on the 2026 board as @victim?"));
  assert.ok(html.includes("The Serial Weekend Founder") && html.includes("<b>87</b>"), "archetype + chaos score preview");
  assert.match(html, /<img src="https:\/\/avatars\.githubusercontent\.com\/u\/4242\?v&#61;4&#38;s&#61;96"/, "avatar");
  assert.ok(html.includes('action="/auth/github/confirm"') && html.includes('method="post"'));
  assert.ok(html.includes('href="/auth/github/cancel"'), "cancel link");
  assert.ok(!/\son[a-z]+=/i.test(html), "no inline event handlers");
  const csp = cb.headers.get("content-security-policy");
  assert.match(csp, /script-src 'nonce-[^']+'/);
  assert.ok(!csp.includes("unsafe-inline'") || /style-src-attr 'unsafe-inline'/.test(csp));
  assert.match(csp, /form-action 'self'/);
  assert.match(csp, /frame-ancestors 'none'/);
  assert.equal(cb.headers.get("cache-control"), "no-store");
  assert.equal(cb.headers.get("referrer-policy"), "same-origin", "OAuth code in the URL never leaves as a cross-origin Referer");
  const setCookies = cb.headers.getSetCookie();
  const claimC = setCookies.find((c) => c.startsWith("ww_claim="));
  assert.ok(claimC, "pending claim cookie set");
  for (const attr of ["Path=/auth/github", "HttpOnly", "SameSite=Strict", `Max-Age=${CLAIM_TTL}`, "Secure"]) assert.ok(claimC.includes(attr), attr);
  assert.ok(setCookies.some((c) => c.startsWith("ww_oauth=;") && c.includes("Max-Age=0")), "state cookie cleared");
  assert.deepEqual({ ...listed(env, card.id) }, { listed: 0, gh_login: null }, "not claimed yet");
});

test("confirm POST: needs the cookie, the matching CSRF token and same origin; single use", async () => {
  const env = oauthEnv();
  const card = await (await createCard(env)).json();
  const cb = await signInAndGetConfirm(env, card, { id: 4242, login: "victim", avatar_url: "" });
  const csrf = csrfFrom(await cb.text());
  assert.ok(csrf);
  const cookie = cookiesOf(cb).join("; ");

  assert.equal((await confirm(env, "", csrf)).status, 400, "no cookie (e.g. cross-site POST: SameSite=Strict)");
  assert.equal((await confirm(env, cookie, undefined)).status, 403, "no token");
  assert.equal((await confirm(env, cookie, "0".repeat(64))).status, 403, "wrong token");
  assert.equal((await confirm(env, cookie, csrf, { origin: "https://evil.example" })).status, 403, "foreign Origin");
  assert.equal((await confirm(env, cookie, csrf, { "sec-fetch-site": "cross-site" })).status, 403, "cross-site fetch metadata");
  assert.equal((await confirm(env, cookie, csrf, { "sec-fetch-site": "same-site" })).status, 403, "sibling subdomain");
  assert.equal((await confirm(env, cookie, csrf, { origin: "null", "sec-fetch-site": "" })).status, 403, "opaque origin without fetch metadata");
  // A token from another pending claim doesn't fit this cookie.
  const other = await createPendingClaim(SECRET, { card: card.id, token: "x".repeat(43), gh: { id: 1, login: "x", avatar: "" } });
  assert.equal((await confirm(env, cookie, other.csrf)).status, 403, "token bound to its own cookie");
  assert.equal(listed(env, card.id).listed, 0);

  // Real Edge/Chrome form POST shape (seen in headless Edge): Origin null when the page's
  // referrer policy hides it, Sec-Fetch-Site same-origin. Accepted.
  const ok = await confirm(env, cookie, csrf, { origin: "null", "sec-fetch-site": "same-origin" });
  assert.equal(ok.status, 303);
  assert.equal(ok.headers.get("location"), `/c/${card.id}?claimed=1`);
  assert.ok(ok.headers.getSetCookie().some((c) => c.startsWith("ww_claim=;") && c.includes("Max-Age=0")));
  assert.deepEqual({ ...listed(env, card.id) }, { listed: 1, gh_login: "victim" });

  env.DB.raw.prepare("UPDATE cards SET listed = 0 WHERE id = ?").run(card.id);
  assert.equal((await confirm(env, cookie, csrf)).status, 400, "replayed confirmation refused");
  assert.equal(listed(env, card.id).listed, 0);
});

test("confirmation notes the listed card it would replace; cancel drops the pending claim", async () => {
  const env = oauthEnv();
  const first = await (await createCard(env, undefined, "192.0.2.60")).json();
  const cb1 = await signInAndGetConfirm(env, first, { id: 77, login: "dev", avatar_url: "" });
  const html1 = await cb1.text();
  assert.ok(!html1.includes("This replaces"));
  assert.equal((await confirm(env, cookiesOf(cb1).join("; "), csrfFrom(html1))).status, 303);

  const second = await (await createCard(env, { card: { ...sample, chaos_score: 42 } }, "192.0.2.61")).json();
  const cb2 = await signInAndGetConfirm(env, second, { id: 77, login: "dev", avatar_url: "" });
  const html2 = await cb2.text();
  assert.ok(html2.includes("This replaces your current 2026 card on the board"));
  assert.ok(html2.includes(`href="/c/${first.id}"`));

  const cancel = await call(env, "/auth/github/cancel", { headers: { cookie: cookiesOf(cb2).join("; ") } });
  assert.equal(cancel.status, 303);
  assert.equal(cancel.headers.get("location"), `/c/${second.id}`);
  assert.ok(cancel.headers.getSetCookie().some((c) => c.startsWith("ww_claim=;") && c.includes("Max-Age=0")));
  assert.equal(listed(env, first.id).listed, 1, "earlier card still listed");
  assert.equal(listed(env, second.id).listed, 0);
});

test("callback for a card claimed by someone else stops before the confirmation page", async () => {
  const env = oauthEnv();
  const card = await (await createCard(env)).json();
  const cb1 = await signInAndGetConfirm(env, card, { id: 1, login: "owner", avatar_url: "" });
  assert.equal((await confirm(env, cookiesOf(cb1).join("; "), csrfFrom(await cb1.text()))).status, 303);
  const cb2 = await signInAndGetConfirm(env, card, { id: 2, login: "other", avatar_url: "" });
  assert.equal(cb2.status, 409);
  assert.ok(!cb2.headers.getSetCookie().some((c) => c.startsWith("ww_claim=") && !c.startsWith("ww_claim=;")));
});

test("pending-claim cookie: signed, expiring, and not interchangeable with the OAuth state cookie", async () => {
  const gh = { id: 5, login: "a", avatar: "" };
  const { cookie, csrf, pending } = await createPendingClaim(SECRET, { card: "abcdefghijkm", token: "t".repeat(43), gh }, 1000);
  assert.ok(await readPendingClaim(SECRET, cookie, 1000));
  assert.equal(await readPendingClaim(SECRET, cookie, 1000 + CLAIM_TTL + 1), null, "expired");
  assert.equal(await readPendingClaim("another-secret-0123456789", cookie, 1000), null, "wrong key");
  assert.equal(await readPendingClaim(SECRET, cookie.replace(/.$/, (c) => (c === "a" ? "b" : "a")), 1000), null, "tampered");
  const state = await sign(SECRET, { s: "x", c: "abcdefghijkm", t: "t".repeat(43), e: 99999 });
  assert.equal(await readPendingClaim(SECRET, state, 1000), null, "state cookie is not a pending claim");
  assert.ok(await checkCsrf(SECRET, pending, csrf));
  assert.ok(!(await checkCsrf(SECRET, pending, csrf.toUpperCase())));
});

// ---------------------------------------------------------------------------
// L6: headers
// ---------------------------------------------------------------------------

test("Worker responses carry HSTS (pages, API, errors, images)", async () => {
  const env = makeEnv();
  const card = await createCard(env, { card: sample, og_png: PNG_URL });
  const { id } = await card.clone().json();
  for (const res of [card, await call(env, "/"), await call(env, `/c/${id}`), await call(env, `/c/${id}/og.png`), await call(env, "/nope"), await call(env, "/api/nope")])
    assert.equal(res.headers.get("strict-transport-security"), "max-age=31536000; includeSubDomains", res.url);
});

test("public/_headers: nosniff, no-referrer, HSTS for assets; strict CSP for the demo deck", () => {
  const h = readFileSync(new URL("../../public/_headers", import.meta.url), "utf8");
  const block = (path) => {
    const m = h.match(new RegExp(`^${path.replace(/[/*.]/g, "\\$&")}\\n((?:[ \\t]+.*\\n?)+)`, "m"));
    assert.ok(m, `no block for ${path}`);
    return m[1];
  };
  const all = block("/*");
  assert.match(all, /X-Content-Type-Options: nosniff/);
  assert.match(all, /Referrer-Policy: no-referrer/);
  assert.match(all, /Strict-Transport-Security: max-age=31536000; includeSubDomains\s*$/m);
  assert.ok(!/preload/.test(h));
  const csp = block("/demo/*").match(/Content-Security-Policy: (.*)/)[1];
  const d = Object.fromEntries(csp.split(";").map((p) => p.trim().split(/\s+/)).map(([k, ...v]) => [k, v]));
  assert.deepEqual(d["default-src"], ["'none'"]);
  assert.deepEqual(d["script-src"], ["'unsafe-inline'"]);
  assert.deepEqual(d["connect-src"], ["https://wrapped.crossroom.dev"]);
  assert.deepEqual(d["img-src"], ["data:", "blob:"]);
  assert.deepEqual(d["frame-ancestors"], ["'none'"]);
  // The deck posts to the board origin the CSP allows.
  const deck = readFileSync(new URL("../../public/demo/index.html", import.meta.url), "utf8");
  assert.ok(deck.includes('"leaderboard_url":"https://wrapped.crossroom.dev"'));
});
