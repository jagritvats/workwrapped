// @ts-check
// Abuse limits: per-network rate-limit subjects and global daily quotas.

/** Defaults; each can be overridden by the matching wrangler var. */
export const DEFAULT_CARDS_PER_HOUR = 20; // per IPv4 /32 or IPv6 /64
export const DEFAULT_GLOBAL_CARDS_PER_DAY = 20_000;
export const DEFAULT_GLOBAL_OG_BYTES_PER_DAY = 300 * 1024 * 1024;
/** New anonymous board listings per network per UTC day (wrangler var ANON_LISTS_PER_DAY). */
export const DEFAULT_ANON_LISTS_PER_DAY = 5;
/** list / unlist calls per network per hour. */
export const LIST_WRITES_PER_HOUR = 60;
/** GET /api/cards/:id/rank calls per network per hour (the deck asks once per card per visit). */
export const RANK_READS_PER_HOUR = 120;
/** Unclaimed cards are deleted by the daily cron after this many days (not anonymously listed ones). */
export const UNCLAIMED_TTL_DAYS = 30;

/**
 * Positive integer from a wrangler var, else the default.
 * @param {string | undefined} v @param {number} dflt
 */
export function intVar(v, dflt) {
  const n = Number(v);
  return Number.isSafeInteger(n) && n > 0 ? n : dflt;
}

/**
 * The unit a client is rate-limited as: the full IPv4 address, or the /64 of an IPv6 address
 * (one subscriber usually holds a whole /64, so per-address limits are trivially bypassed).
 * IPv4-mapped IPv6 (::ffff:a.b.c.d) counts as the IPv4 address. Unparseable -> "other:<raw>".
 * @param {string | null | undefined} ip
 */
export function rateSubject(ip) {
  const s = String(ip ?? "").trim().toLowerCase();
  if (!s) return "unknown";
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(s)) return `v4:${s}`;
  const groups = expandIpv6(s);
  if (!groups) return `other:${s.slice(0, 64)}`;
  if (groups.slice(0, 5).every((g) => g === 0) && groups[5] === 0xffff)
    return `v4:${groups[6] >> 8}.${groups[6] & 255}.${groups[7] >> 8}.${groups[7] & 255}`;
  return `v6:${groups.slice(0, 4).map((g) => g.toString(16)).join(":")}::/64`;
}

/**
 * Eight 16-bit groups of an IPv6 address, or null. Handles `::`, a trailing dotted IPv4 and a
 * `%zone` suffix.
 * @param {string} s
 * @returns {number[] | null}
 */
function expandIpv6(s) {
  s = s.replace(/%.*$/, "");
  if (!s.includes(":") || !/^[0-9a-f:.]+$/.test(s)) return null;
  // Trailing dotted IPv4 -> two hex groups, so the rest is plain IPv6 parsing.
  const v4 = s.match(/:(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (v4) {
    const o = v4.slice(1).map(Number);
    if (o.some((x) => x > 255)) return null;
    s = s.slice(0, v4.index) + `:${((o[0] << 8) | o[1]).toString(16)}:${((o[2] << 8) | o[3]).toString(16)}`;
  }
  if (s.includes(".")) return null;
  const halves = s.split("::");
  if (halves.length > 2) return null;
  const parse = (/** @type {string} */ h) => (h ? h.split(":") : []);
  const head = parse(halves[0]);
  const rest = halves.length === 2 ? parse(halves[1]) : [];
  let groups = head;
  if (halves.length === 2) {
    const fill = 8 - head.length - rest.length;
    if (fill < 1) return null;
    groups = [...head, ...Array(fill).fill("0"), ...rest];
  }
  if (groups.length !== 8) return null;
  const out = [];
  for (const g of groups) {
    if (!/^[0-9a-f]{1,4}$/.test(g)) return null;
    out.push(parseInt(g, 16));
  }
  return out;
}

/** UTC day number and seconds until it ends. @param {number} [nowMs] */
export function utcDay(nowMs = Date.now()) {
  const day = Math.floor(nowMs / 86_400_000);
  return { day, secondsLeft: Math.max(1, Math.ceil(((day + 1) * 86_400_000 - nowMs) / 1000)) };
}
