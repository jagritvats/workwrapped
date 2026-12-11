import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { decodeOgPng, sanitizePng } from "../../src/png.js";
import { esc } from "../../src/html.js";
import { cardPage, homePage } from "../../src/pages.js";
import { validateCard } from "../../src/validate.js";
import { randomId, sign, unsign } from "../../src/crypto.js";

function crc32(buf) {
  let c, crc = 0xffffffff;
  for (const b of buf) {
    c = (crc ^ b) & 0xff;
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
function makePng(w, h, extra = []) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; ihdr[9] = 2; // 8-bit RGB
  const raw = Buffer.alloc((w * 3 + 1) * h); // all black
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    ...extra,
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const dataUrl = (buf) => "data:image/png;base64," + buf.toString("base64");

test("accepts a 1200x630 PNG and strips text metadata chunks", () => {
  const png = makePng(1200, 630, [chunk("tEXt", Buffer.from("Comment\0/home/secret/path")), chunk("pHYs", Buffer.alloc(9))]);
  const out = decodeOgPng(dataUrl(png));
  assert.ok(out);
  const s = Buffer.from(out).toString("latin1");
  assert.ok(!s.includes("tEXt") && !s.includes("secret"));
  assert.ok(s.includes("pHYs") && s.includes("IDAT") && s.includes("IEND"));
});

test("the shipped default OG image is a valid 1200x630 PNG", () => {
  const buf = readFileSync(new URL("../../public/default-og.png", import.meta.url));
  assert.ok(sanitizePng(new Uint8Array(buf)));
});

test("rejects wrong size, non-PNG, truncated, oversized, bad prefix", () => {
  assert.equal(decodeOgPng(dataUrl(makePng(1200, 631))), null);
  assert.equal(decodeOgPng(dataUrl(makePng(630, 1200))), null);
  assert.equal(decodeOgPng(dataUrl(Buffer.from("GIF89a" + "x".repeat(100)))), null);
  const good = makePng(1200, 630);
  assert.equal(decodeOgPng(dataUrl(good.subarray(0, good.length - 12))), null); // no IEND
  assert.equal(decodeOgPng("data:image/jpeg;base64," + good.toString("base64")), null);
  assert.equal(decodeOgPng("data:image/png;base64,@@@"), null);
  assert.equal(decodeOgPng(null), null);
  // > 400 KB: pad with an ancillary chunk
  const big = makePng(1200, 630, [chunk("zzZz", Buffer.alloc(410 * 1024))]);
  assert.equal(decodeOgPng(dataUrl(big)), null);
});

test("esc escapes HTML-significant characters", () => {
  assert.equal(esc(`<a href="x" onclick='y'>&\``), "&#60;a href&#61;&#34;x&#34; onclick&#61;&#39;y&#39;&#62;&#38;&#96;");
});

test("card page escapes payload text and renders contract fields", () => {
  const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
  const card = validateCard(sample).card;
  const row = { id: "abcdefghijkm", gh_id: 1, gh_login: "octocat", gh_avatar: "https://avatars.githubusercontent.com/u/1?v=4", listed: 1 };
  const html = cardPage({ row, card, origin: "https://ww.example", nonce: "N", justClaimed: true });
  assert.ok(html.includes("Agent apologies") && html.includes("311 apologies"));
  assert.ok(html.includes("7,676 prompts to coding agents. 2,188 of them in rage. Chaos score 87/100."));
  assert.ok(html.includes("AI Couple&#39;s Counseling") && html.includes("Feral"));
  assert.ok(html.includes('content="https://ww.example/c/abcdefghijkm/og.png"'));
  assert.ok(html.includes("summary_large_image"));
  assert.ok(html.includes("@octocat"));
  assert.ok(html.includes("npx workwrapped"));
  assert.ok(!html.includes('name="robots"'));
});

test("card page leads with an install strip and carries a hidden sticky install bar", () => {
  const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
  const card = validateCard(sample).card;
  const row = { id: "abcdefghijkm", gh_id: null, gh_login: null, gh_avatar: null, listed: 0 };
  const out = cardPage({ row, card, origin: "https://ww.example", nonce: "N", justClaimed: false });
  const strip = out.indexOf('class="getstrip"');
  assert.ok(strip > 0 && strip < out.indexOf('class="receipt"'), "strip sits above the receipt");
  assert.ok(out.includes('data-copy="#strip-cmd"') && out.includes('href="/demo/"'));
  assert.match(out, /<aside class="stickycta" id="stickycta"[^>]*hidden>/);
  assert.ok(out.includes("Beat chaos <b>87</b>?") && out.includes('data-copy="#sticky-cmd"'));
  assert.ok(out.includes("No Node?") && out.includes("github.com/jagritvats/workwrapped#install"));
  assert.ok(out.includes("getElementById('stickycta')") && out.includes("IntersectionObserver"));
});

// The audit's adversarial payload, both as a fresh POST body and as a card stored under the
// old (free-text) rules: nothing of it may reach the HTML, OG/Twitter meta or share caption.
const ADVERSARIAL = ["ACME", "acme", "Jane Doe", "Globex", "/home/jagri", "acme-payroll", "03:47", "2026-03-04", "Employer", "🇺🇸"];
function adversarialCard() {
  const c = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
  c.hook = "see /home/jagri/acme-payroll 2026-03-04 03:47";
  c.archetype_emoji = "🇺🇸";
  c.metrics[0] = { key: "prompts", label: "Prompts at ACME payroll", value: 7676, display: "Jane Doe" };
  c.metrics.push({ key: "meeting_hours", label: "Meetings with Jane Doe", value: 3, display: "3 h at ACME" });
  c.badges = ["Interviewing at Globex", "🤖 AI Couple's Counseling"];
  c.agents = ["acme-internal-bot", "Claude Code"];
  c.tiers = [{ metric: "Employer", tier: "ACME", emoji: "🏢" }, { metric: "Rage", tier: "Feral", emoji: "🤬" }];
  return c;
}

test("adversarial payload never reaches the card page, OG/Twitter meta or caption", () => {
  const card = validateCard(adversarialCard()).card;
  const row = { id: "abcdefghijkm", gh_id: 1, gh_login: "octocat", gh_avatar: null, listed: 1 };
  const out = cardPage({ row, card, origin: "https://ww.example", nonce: "N", justClaimed: false });
  const unesc = (s) => s.replace(/&#(\d+);/g, (_, n) => String.fromCharCode(Number(n)));
  const plain = decodeURIComponent(unesc(out).replace(/%(?![0-9A-F]{2})/gi, "%25"));
  for (const bad of ADVERSARIAL) assert.ok(!plain.includes(bad), bad);
  const meta = (name) => unesc(out.match(new RegExp(`(?:property|name)="${name}" content="([^"]*)"`))[1]);
  const expected = "7,676 prompts to coding agents. 2,188 of them in rage. Chaos score 87/100.";
  assert.equal(meta("description"), expected);
  assert.equal(meta("og:description"), expected);
  assert.equal(meta("twitter:description"), expected);
  assert.ok(plain.includes("Prompts sent") && plain.includes("7,676 prompts"));
  assert.ok(plain.includes(`<span aria-hidden="true">🤖</span> AI Couple's Counseling`));
  assert.ok(plain.includes(`<span aria-hidden="true">🐺</span>Rage: Feral`));
  assert.ok(plain.includes(`<div class="r-emoji" aria-hidden="true">🪦</div>`));
  assert.ok(plain.includes("Agents on payroll: Claude Code"));
});

test("home page renders empty state and populated board", () => {
  const empty = homePage({ year: 2026, years: [], boards: {}, origin: "https://x", nonce: "N" });
  assert.ok(empty.includes("No 2026 cards with chaos score on the board yet"));
  assert.ok(!empty.includes('class="statline"') && !empty.includes('class="whos"'), "no counters, no stat line");
  const full = homePage({
    year: 2026,
    years: [2026, 2025],
    boards: { rage: [{ id: "abcdefghijkm", gh_login: "o<b>", gh_avatar: "javascript:alert(1)", archetype_title: "The Corporate Phantom", v: 1234, verified: true }] },
    stats: {
      year: 2026, cards_total: 100, on_board: 3, listed_github: 1, listed_anon: 2,
      archetypes: [
        { title: "The Serial Weekend Founder", short: "Serial Weekend Founders", emoji: "🪦", color: "#a3ff12", n: 31, pct: 31 },
        { title: "The Corporate Phantom", short: "Corporate Phantoms", emoji: "👻", color: "#38bdf8", n: 69, pct: 69 },
      ],
    },
    origin: "https://x",
    nonce: "N",
  });
  assert.ok(full.includes("69%"));
  assert.ok(full.includes("1,234"));
  assert.ok(!full.includes("javascript:"));
  assert.ok(!full.includes("o<b>"));
});

test("ids and signed cookies", async () => {
  const ids = new Set(Array.from({ length: 2000 }, () => randomId()));
  assert.equal(ids.size, 2000);
  for (const id of ids) assert.match(id, /^[2-9a-km-np-zA-HJ-NP-Z]{12}$/);
  const tok = await sign("secret-secret-secret", { s: "abc", e: 1 });
  assert.deepEqual(await unsign("secret-secret-secret", tok), { s: "abc", e: 1 });
  assert.equal(await unsign("other-secret-secret!", tok), null);
  assert.equal(await unsign("secret-secret-secret", tok.slice(0, -1) + (tok.endsWith("0") ? "1" : "0")), null);
});
