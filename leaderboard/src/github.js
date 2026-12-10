// @ts-check
// GitHub OAuth (web flow) with no scopes (scope param omitted): only the public login, id and avatar.

import { GITHUB_AVATAR_PREFIX } from "./config.js";

/** @param {{ GITHUB_CLIENT_ID?: string, GITHUB_CLIENT_SECRET?: string }} env */
export function oauthConfigured(env) {
  return !!(env.GITHUB_CLIENT_ID && env.GITHUB_CLIENT_SECRET);
}

/** @param {string} clientId @param {string} redirectUri @param {string} state */
export function authorizeUrl(clientId, redirectUri, state) {
  const u = new URL("https://github.com/login/oauth/authorize");
  u.searchParams.set("client_id", clientId);
  u.searchParams.set("redirect_uri", redirectUri);
  u.searchParams.set("state", state);
  u.searchParams.set("allow_signup", "false");
  return u.toString();
}

/**
 * Exchanges the code and fetches the user. Throws on any failure.
 * @param {{ GITHUB_CLIENT_ID?: string, GITHUB_CLIENT_SECRET?: string }} env
 * @param {string} code @param {string} redirectUri
 * @returns {Promise<{ id: number, login: string, avatar: string }>}
 */
export async function fetchGithubUser(env, code, redirectUri) {
  const tokRes = await fetch("https://github.com/login/oauth/access_token", {
    method: "POST",
    headers: { accept: "application/json", "content-type": "application/json", "user-agent": "workwrapped-leaderboard" },
    body: JSON.stringify({
      client_id: env.GITHUB_CLIENT_ID,
      client_secret: env.GITHUB_CLIENT_SECRET,
      code,
      redirect_uri: redirectUri,
    }),
  });
  const tok = /** @type {any} */ (await tokRes.json().catch(() => ({})));
  if (!tokRes.ok || typeof tok.access_token !== "string") throw new Error("token exchange failed");

  const userRes = await fetch("https://api.github.com/user", {
    headers: {
      authorization: `Bearer ${tok.access_token}`,
      accept: "application/vnd.github+json",
      "user-agent": "workwrapped-leaderboard",
      "x-github-api-version": "2022-11-28",
    },
  });
  const u = /** @type {any} */ (await userRes.json().catch(() => ({})));
  if (!userRes.ok) throw new Error("user fetch failed");
  return parseGithubUser(u);
}

/**
 * @param {any} u
 * @returns {{ id: number, login: string, avatar: string }}
 */
export function parseGithubUser(u) {
  if (!u || !Number.isSafeInteger(u.id) || u.id <= 0) throw new Error("bad user id");
  if (typeof u.login !== "string" || !/^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$/.test(u.login)) throw new Error("bad login");
  const avatar = typeof u.avatar_url === "string" && u.avatar_url.startsWith(GITHUB_AVATAR_PREFIX) ? u.avatar_url : "";
  return { id: u.id, login: u.login, avatar };
}
