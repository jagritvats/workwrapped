// @ts-check
// WorkWrapped leaderboard Worker: share cards, OG images, GitHub-claimed public board.

import { CATEGORIES, MAX_BODY_BYTES, MAX_YEAR, MIN_YEAR } from "./config.js";
import { appSecret, hmacHex, randomId, randomToken, safeEqual, sha256Hex, sign, unsign } from "./crypto.js";
import { claimCard, deleteCard, getCard, getImage, hitRateLimit, insertCard, leaderboard, unlistCard } from "./db.js";
import { authorizeUrl, fetchGithubUser, oauthConfigured, parseGithubUser } from "./github.js";
import { htmlHeaders, newNonce } from "./html.js";
import { cardPage, homePage, messagePage } from "./pages.js";
import { decodeOgPng } from "./png.js";
import { parseCreateBody, validateCard } from "./validate.js";

/** @typedef {import("./db.js").Env} Env */

const ID_RE = /^[2-9a-km-np-zA-HJ-NP-Z]{12}$/;
const TOKEN_RE = /^[A-Za-z0-9_-]{43}$/;
const STATE_COOKIE = "ww_oauth";
const STATE_TTL = 600;

const CORS = {
  "access-control-allow-origin": "*", // includes `Origin: null` (deck opened from file://); no credentials
  "access-control-allow-methods": "GET, POST, DELETE, OPTIONS",
  "access-control-allow-headers": "content-type, authorization",
  "access-control-max-age": "86400",
};

export default {
  /** @param {Request} request @param {Env} env @param {ExecutionContext} ctx */
  async fetch(request, env, ctx) {
    try {
      return await route(request, env, ctx);
    } catch (err) {
      console.error("unhandled", err instanceof Error ? err.stack : err);
      const url = new URL(request.url);
      if (url.pathname.startsWith("/api/")) return json({ error: "internal error" }, 500);
      return htmlMessage(500, "💥", "Something broke", "Try again in a moment.");
    }
  },
};

/** @param {Request} req @param {Env} env @param {ExecutionContext} ctx */
async function route(req, env, ctx) {
  const url = new URL(req.url);
  const path = url.pathname.replace(/\/+$/, "") || "/";
  const method = req.method;
  let m;

  if (path.startsWith("/api/") && method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });

  if (path === "/api/cards" && method === "POST") return createCard(req, env, url);
  if ((m = path.match(/^\/api\/cards\/([^/]+)\/unlist$/)) && method === "POST") return unlist(req, env, m[1]);
  if ((m = path.match(/^\/api\/cards\/([^/]+)$/)) && method === "DELETE") return remove(req, env, m[1]);
  if (path === "/api/leaderboard" && method === "GET") return apiLeaderboard(env, url);

  if (method === "GET" || method === "HEAD") {
    if (path === "/") return home(env, url);
    if ((m = path.match(/^\/c\/([^/]+)$/))) return showCard(env, url, m[1]);
    if ((m = path.match(/^\/c\/([^/]+)\/og\.png$/))) return ogImage(env, url, m[1]);
    if (path === "/auth/github") return authStart(req, env, url);
    if (path === "/auth/github/callback") return authCallback(req, env, url);
  }

  if (path === "/__test/claim" && method === "POST" && env.ENABLE_TEST_ROUTES === "1") return testClaim(req, env);

  if (path.startsWith("/api/")) return json({ error: "not found" }, 404);
  return htmlMessage(404, "🫥", "Nothing here", "That page wandered off. Maybe it was a weekend side project.", "/", "To the leaderboard");
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

/** @param {Request} req @param {Env} env @param {URL} url */
async function createCard(req, env, url) {
  const ip = req.headers.get("cf-connecting-ip") ?? "unknown";
  const limit = Number(env.RATE_LIMIT_CARDS_PER_HOUR) || 20;
  const window = Math.floor(Date.now() / 3_600_000);
  const rlKey = await hmacHex(appSecret(env), `rl|cards|${ip}|${window}`);
  if (!(await hitRateLimit(env, rlKey, limit, 3600)))
    return json({ error: "rate limited: too many cards from this network, try again later" }, 429, { "retry-after": "3600" });

  const text = await readLimited(req, MAX_BODY_BYTES);
  if (text === null) return json({ error: `body too large (max ${MAX_BODY_BYTES} bytes)` }, 413);

  const parsed = parseCreateBody(text);
  if (!parsed.ok) return json({ error: parsed.error }, 400);

  const png = decodeOgPng(parsed.ogPng); // invalid -> null -> default image
  const id = randomId();
  const claimToken = randomToken();
  const deleteToken = randomToken();
  await insertCard(env, {
    id,
    card: parsed.card,
    claimHash: await sha256Hex(claimToken),
    deleteHash: await sha256Hex(deleteToken),
    png,
  });

  const origin = publicOrigin(env, url);
  return json(
    {
      id,
      url: `${origin}/c/${id}`,
      claim_url: `${origin}/auth/github?card=${id}&token=${claimToken}`,
      delete_token: deleteToken,
      og_image: png ? "uploaded" : "default",
    },
    201
  );
}

/** @param {Request} req @param {Env} env @param {string} id */
async function unlist(req, env, id) {
  const row = await authorizeDelete(req, env, id);
  if (row instanceof Response) return row;
  await unlistCard(env, id);
  return json({ ok: true, id, listed: false });
}

/** @param {Request} req @param {Env} env @param {string} id */
async function remove(req, env, id) {
  const row = await authorizeDelete(req, env, id);
  if (row instanceof Response) return row;
  await deleteCard(env, id);
  return json({ ok: true, id, deleted: true });
}

/** Delete token via `Authorization: Bearer <token>` or JSON body `{ "delete_token": "..." }`. */
async function authorizeDelete(/** @type {Request} */ req, /** @type {Env} */ env, /** @type {string} */ id) {
  if (!ID_RE.test(id)) return json({ error: "not found" }, 404);
  let token = (req.headers.get("authorization") ?? "").replace(/^Bearer\s+/i, "").trim();
  if (!token) {
    const text = await readLimited(req, 4096);
    try {
      const b = JSON.parse(text ?? "");
      token = typeof b?.delete_token === "string" ? b.delete_token : "";
    } catch {
      /* no body */
    }
  }
  const row = await getCard(env, id);
  // Same response for unknown card and bad token.
  if (!row || !TOKEN_RE.test(token) || !safeEqual(await sha256Hex(token), row.delete_hash))
    return json({ error: "not found or bad token" }, 404);
  return row;
}

/** @param {Env} env @param {URL} url */
async function apiLeaderboard(env, url) {
  const year = parseYear(url.searchParams.get("year"));
  const { boards, dist } = await leaderboard(env, year);
  const out = {
    year,
    archetypes: dist,
    categories: CATEGORIES.map((c) => ({
      id: c.id,
      label: c.label,
      entries: (boards[c.id] ?? []).map((r) => ({
        card: r.id,
        login: r.gh_login,
        avatar: r.gh_avatar,
        archetype: r.archetype_title,
        value: r.v,
      })),
    })),
  };
  return json(out, 200, { "cache-control": "public, max-age=30" });
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

/** @param {Env} env @param {URL} url */
async function home(env, url) {
  const year = parseYear(url.searchParams.get("year"));
  const { boards, dist, years } = await leaderboard(env, year);
  const nonce = newNonce();
  const body = homePage({ year, years, boards, dist, origin: publicOrigin(env, url), nonce });
  return new Response(body, { headers: htmlHeaders(nonce, { "cache-control": "public, max-age=30" }) });
}

/** @param {Env} env @param {URL} url @param {string} id */
async function showCard(env, url, id) {
  const row = ID_RE.test(id) ? await getCard(env, id) : null;
  if (!row) return htmlMessage(404, "🫥", "Card not found", "It may have been deleted by its owner.", "/", "To the leaderboard");
  // Re-validate on read with the current whitelists: cards stored under older, looser rules
  // render only whitelisted values and server-generated text.
  const v = validateCard(JSON.parse(row.payload));
  if (!v.ok) return htmlMessage(410, "🧹", "Card retired", "This card no longer passes validation.", "/", "To the leaderboard");
  const nonce = newNonce();
  const justClaimed = url.searchParams.get("claimed") === "1";
  const body = cardPage({ row, card: v.card, origin: publicOrigin(env, url), nonce, justClaimed });
  return new Response(body, {
    headers: htmlHeaders(nonce, { "cache-control": justClaimed ? "no-store" : "public, max-age=60" }),
  });
}

/** @param {Env} env @param {URL} url @param {string} id */
async function ogImage(env, url, id) {
  const row = ID_RE.test(id) ? await getCard(env, id) : null;
  if (!row) return new Response("not found", { status: 404 });
  const png = row.has_image ? await getImage(env, id) : null;
  if (png) {
    return new Response(png, {
      headers: {
        "content-type": "image/png",
        "content-length": String(png.byteLength),
        "cache-control": "public, max-age=86400",
        "x-content-type-options": "nosniff",
        "content-security-policy": "default-src 'none'",
      },
    });
  }
  return defaultOg(env, url);
}

/** @param {Env} env @param {URL} url */
async function defaultOg(env, url) {
  if (!env.ASSETS) return new Response("not found", { status: 404 });
  const res = await env.ASSETS.fetch(new URL("/default-og.png", url.origin));
  const headers = new Headers(res.headers);
  headers.set("cache-control", "public, max-age=3600");
  return new Response(res.body, { status: res.status, headers });
}

// ---------------------------------------------------------------------------
// GitHub claim flow
// ---------------------------------------------------------------------------

/** @param {Request} req @param {Env} env @param {URL} url */
async function authStart(req, env, url) {
  if (!oauthConfigured(env))
    return htmlMessage(
      503,
      "🛠️",
      "Public board not configured",
      "This server doesn't have GitHub sign-in set up yet, so cards can't be claimed here. Your card link still works and is shareable.",
      cardLink(url.searchParams.get("card")),
      "Back to your card"
    );

  const cardId = url.searchParams.get("card") ?? "";
  const token = url.searchParams.get("token") ?? "";
  const ip = req.headers.get("cf-connecting-ip") ?? "unknown";
  const window = Math.floor(Date.now() / 3_600_000);
  if (!(await hitRateLimit(env, await hmacHex(appSecret(env), `rl|claim|${ip}|${window}`), 30, 3600)))
    return htmlMessage(429, "🐢", "Slow down", "Too many claim attempts. Try again in an hour.");

  const row = ID_RE.test(cardId) && TOKEN_RE.test(token) ? await getCard(env, cardId) : null;
  if (!row || !safeEqual(await sha256Hex(token), row.claim_hash))
    return htmlMessage(400, "🔗", "Claim link not valid", "This link doesn't match a card. Use the claim link from your deck's share screen.", "/", "To the leaderboard");

  const state = randomToken();
  const cookie = await sign(appSecret(env), { s: state, c: cardId, t: token, e: Math.floor(Date.now() / 1000) + STATE_TTL });
  const redirectUri = `${publicOrigin(env, url)}/auth/github/callback`;
  return new Response(null, {
    status: 302,
    headers: {
      location: authorizeUrl(/** @type {string} */ (env.GITHUB_CLIENT_ID), redirectUri, state),
      "set-cookie": stateCookie(url, cookie, STATE_TTL),
      "cache-control": "no-store",
      "referrer-policy": "no-referrer", // the claim token is in this URL
    },
  });
}

/** @param {Request} req @param {Env} env @param {URL} url */
async function authCallback(req, env, url) {
  if (!oauthConfigured(env)) return htmlMessage(503, "🛠️", "Public board not configured", "GitHub sign-in isn't set up on this server.");
  const st = await unsign(appSecret(env), readCookie(req, STATE_COOKIE));
  const clear = { "set-cookie": stateCookie(url, "", 0), "cache-control": "no-store" };
  const now = Math.floor(Date.now() / 1000);
  const state = url.searchParams.get("state") ?? "";
  if (!st || typeof st.s !== "string" || st.e < now || !safeEqual(state, st.s))
    return htmlMessage(400, "⏱️", "Sign-in expired", "The GitHub sign-in took too long or came from another tab. Open the claim link again.", "/", "To the leaderboard", clear);

  const cardId = String(st.c);
  if (url.searchParams.get("error") || !url.searchParams.get("code"))
    return htmlMessage(200, "👋", "No worries", "You skipped GitHub sign-in. Your card is still shareable, it just won't appear on the public board.", cardLink(cardId), "Back to your card", clear);

  let gh;
  try {
    gh = await fetchGithubUser(env, /** @type {string} */ (url.searchParams.get("code")), `${publicOrigin(env, url)}/auth/github/callback`);
  } catch (e) {
    console.warn("github oauth failed", e instanceof Error ? e.message : e);
    return htmlMessage(502, "🙈", "GitHub didn't answer", "We couldn't confirm your GitHub account. Try the claim link again.", cardLink(cardId), "Back to your card", clear);
  }

  const result = await doClaim(env, cardId, String(st.t), gh);
  if (result !== "ok") return htmlMessage(result === "taken" ? 409 : 400, "🔒", result === "taken" ? "Already claimed" : "Claim link not valid", result === "taken" ? "This card is already claimed by another GitHub account." : "This link doesn't match a card.", cardLink(cardId), "View card", clear);
  return new Response(null, { status: 302, headers: { location: `/c/${cardId}?claimed=1`, ...clear } });
}

/**
 * Shared by the OAuth callback and the test-only route.
 * @param {Env} env @param {string} cardId @param {string} token @param {{ id: number, login: string, avatar: string }} gh
 * @returns {Promise<"ok" | "invalid" | "taken">}
 */
async function doClaim(env, cardId, token, gh) {
  const row = ID_RE.test(cardId) && TOKEN_RE.test(token) ? await getCard(env, cardId) : null;
  if (!row || !safeEqual(await sha256Hex(token), row.claim_hash)) return "invalid";
  if (row.gh_id && row.gh_id !== gh.id) return "taken";
  await claimCard(env, row, gh);
  return "ok";
}

/** Test-only (ENABLE_TEST_ROUTES=1): claim without GitHub. Never enable in production. */
async function testClaim(/** @type {Request} */ req, /** @type {Env} */ env) {
  const b = /** @type {any} */ (JSON.parse((await readLimited(req, 4096)) ?? "{}"));
  const gh = parseGithubUser({ id: b.gh_id, login: b.login, avatar_url: b.avatar_url ?? "" });
  const r = await doClaim(env, String(b.card), String(b.token), gh);
  return json({ result: r }, r === "ok" ? 200 : 400);
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/** @param {unknown} body @param {number} status @param {Record<string, string>} [extra] */
function json(body, status = 200, extra = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "x-content-type-options": "nosniff", ...CORS, ...extra },
  });
}

/**
 * @param {number} status @param {string} emoji @param {string} title @param {string} text
 * @param {string} [linkHref] @param {string} [linkText] @param {Record<string, string>} [extra]
 */
function htmlMessage(status, emoji, title, text, linkHref, linkText, extra = {}) {
  const nonce = newNonce();
  return new Response(messagePage({ nonce, emoji, title, text, linkHref, linkText }), {
    status,
    headers: htmlHeaders(nonce, { "cache-control": "no-store", ...extra }),
  });
}

/** @param {string | null} id */
function cardLink(id) {
  return id && ID_RE.test(id) ? `/c/${id}` : "/";
}

/** @param {string | null} v */
function parseYear(v) {
  const y = Number(v);
  return Number.isInteger(y) && y >= MIN_YEAR && y <= MAX_YEAR ? y : new Date().getUTCFullYear();
}

/** @param {Env} env @param {URL} url */
function publicOrigin(env, url) {
  return (env.PUBLIC_ORIGIN || url.origin).replace(/\/+$/, "");
}

/** Reads the body, giving up (null) past `max` bytes. @param {Request} req @param {number} max */
async function readLimited(req, max) {
  const len = Number(req.headers.get("content-length"));
  if (len > max) return null;
  if (!req.body) return "";
  const reader = req.body.getReader();
  const chunks = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > max) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
  const buf = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) {
    buf.set(c, off);
    off += c.byteLength;
  }
  return new TextDecoder().decode(buf);
}

/** @param {Request} req @param {string} name */
function readCookie(req, name) {
  const h = req.headers.get("cookie") ?? "";
  for (const part of h.split(/;\s*/)) {
    const i = part.indexOf("=");
    if (i > 0 && part.slice(0, i) === name) return part.slice(i + 1);
  }
  return null;
}

/** @param {URL} url @param {string} value @param {number} maxAge */
function stateCookie(url, value, maxAge) {
  const secure = url.protocol === "https:" ? "; Secure" : "";
  return `${STATE_COOKIE}=${value}; Path=/auth/github; HttpOnly; SameSite=Lax; Max-Age=${maxAge}${secure}`;
}
