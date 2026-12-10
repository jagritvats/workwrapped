// @ts-check
// Small Web Crypto helpers (work in Workers and Node 20+).

const ALPHABET = "23456789abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ"; // no 0/O/1/l/I

/** Unbiased random string from ALPHABET. 12 chars ~ 70 bits. @param {number} len */
export function randomId(len = 12) {
  let out = "";
  while (out.length < len) {
    const buf = crypto.getRandomValues(new Uint8Array(len * 2));
    for (const b of buf) {
      if (b < 224 && out.length < len) out += ALPHABET[b % 56]; // 224 = 4*56 -> unbiased
    }
  }
  return out;
}

/** 256-bit url-safe token. */
export function randomToken() {
  return b64url(crypto.getRandomValues(new Uint8Array(32)));
}

/** @param {Uint8Array} bytes */
export function b64url(bytes) {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** @param {string} s */
export function b64urlDecode(s) {
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** @param {ArrayBuffer} buf */
function hex(buf) {
  return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

const enc = new TextEncoder();

/** @param {string} s */
export async function sha256Hex(s) {
  return hex(await crypto.subtle.digest("SHA-256", enc.encode(s)));
}

/** @type {Map<string, Promise<CryptoKey>>} */
const keyCache = new Map();

/** @param {string} secret */
function hmacKey(secret) {
  let k = keyCache.get(secret);
  if (!k) {
    k = crypto.subtle.importKey("raw", enc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
    keyCache.set(secret, k);
  }
  return k;
}

/** @param {string} secret @param {string} msg */
export async function hmacHex(secret, msg) {
  return hex(await crypto.subtle.sign("HMAC", await hmacKey(secret), enc.encode(msg)));
}

/** Constant-time string compare (for equal-length hex/base64 strings). @param {string} a @param {string} b */
export function safeEqual(a, b) {
  if (typeof a !== "string" || typeof b !== "string" || a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/** Signs a JSON value: base64url(json).hmac @param {string} secret @param {unknown} value */
export async function sign(secret, value) {
  const body = b64url(enc.encode(JSON.stringify(value)));
  return `${body}.${await hmacHex(secret, "cookie:" + body)}`;
}

/** @param {string} secret @param {string | null | undefined} token @returns {Promise<any>} */
export async function unsign(secret, token) {
  if (!token) return null;
  const dot = token.lastIndexOf(".");
  if (dot < 1) return null;
  const body = token.slice(0, dot);
  const mac = token.slice(dot + 1);
  if (!safeEqual(mac, await hmacHex(secret, "cookie:" + body))) return null;
  try {
    return JSON.parse(new TextDecoder().decode(b64urlDecode(body)));
  } catch {
    return null;
  }
}

let ephemeralSecret = "";
/**
 * APP_SECRET, or a per-isolate random fallback (rate-limit keys and OAuth cookies then only
 * survive as long as the isolate; fine for local dev, set the secret in production).
 * @param {{ APP_SECRET?: string }} env
 */
export function appSecret(env) {
  if (env.APP_SECRET && env.APP_SECRET.length >= 16) return env.APP_SECRET;
  if (!ephemeralSecret) {
    ephemeralSecret = randomToken();
    console.warn("APP_SECRET not set (or < 16 chars): using an ephemeral per-isolate secret");
  }
  return ephemeralSecret;
}
