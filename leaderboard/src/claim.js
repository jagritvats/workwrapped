// @ts-check
// Pending GitHub claim: after OAuth the card is NOT claimed yet. The callback stores
// { card, claim token, GitHub user } in a signed, short-lived cookie and shows a confirmation
// page whose POST must carry a CSRF token derived from that cookie's nonce. Stops forced
// claims / login CSRF (someone getting their card listed under your GitHub account by making
// your browser walk the OAuth flow).

import { hmacHex, randomToken, safeEqual, sign, unsign } from "./crypto.js";

export const CLAIM_COOKIE = "ww_claim";
export const CLAIM_TTL = 600; // seconds

/**
 * @typedef {{ k: "claim", c: string, t: string, n: string, e: number,
 *   gh: { id: number, login: string, avatar: string } }} PendingClaim
 */

/**
 * @param {string} secret
 * @param {{ card: string, token: string, gh: { id: number, login: string, avatar: string } }} p
 * @param {number} [nowSec]
 * @returns {Promise<{ cookie: string, csrf: string, pending: PendingClaim }>}
 */
export async function createPendingClaim(secret, p, nowSec = Math.floor(Date.now() / 1000)) {
  /** @type {PendingClaim} */
  const pending = { k: "claim", c: p.card, t: p.token, n: randomToken(), e: nowSec + CLAIM_TTL, gh: p.gh };
  return { cookie: await sign(secret, pending), csrf: await csrfToken(secret, pending), pending };
}

/**
 * Verified, unexpired pending claim from the cookie value, else null.
 * @param {string} secret @param {string | null | undefined} cookie @param {number} [nowSec]
 * @returns {Promise<PendingClaim | null>}
 */
export async function readPendingClaim(secret, cookie, nowSec = Math.floor(Date.now() / 1000)) {
  const p = await unsign(secret, cookie);
  if (!p || p.k !== "claim" || typeof p.e !== "number" || p.e < nowSec) return null;
  if (typeof p.c !== "string" || typeof p.t !== "string" || typeof p.n !== "string" || p.n.length < 32) return null;
  const gh = p.gh;
  if (!gh || !Number.isSafeInteger(gh.id) || typeof gh.login !== "string" || typeof gh.avatar !== "string") return null;
  return p;
}

/** @param {string} secret @param {PendingClaim} pending */
export function csrfToken(secret, pending) {
  return hmacHex(secret, `csrf|claim|${pending.n}|${pending.c}|${pending.gh.id}`);
}

/** @param {string} secret @param {PendingClaim} pending @param {unknown} token */
export async function checkCsrf(secret, pending, token) {
  return typeof token === "string" && token.length === 64 && safeEqual(token, await csrfToken(secret, pending));
}

/**
 * Same-origin check for the confirm POST using Origin / Sec-Fetch-Site when the browser sends
 * them (all current ones do). Missing headers fall through to the cookie + CSRF token checks.
 * @param {Request} req @param {string[]} origins accepted origins
 */
export function sameOriginPost(req, origins) {
  const site = req.headers.get("sec-fetch-site");
  if (site && site !== "same-origin") return false;
  const origin = req.headers.get("origin");
  if (origin === null) return true;
  // Chromium sends `Origin: null` on form POSTs from no-referrer pages; Sec-Fetch-Site is
  // browser-set, so trust it in that case.
  if (origin === "null") return site === "same-origin";
  return origins.includes(origin);
}
