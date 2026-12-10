import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { buildIntent, cardCaption, linkedinIntent, whatsappIntent, xIntent } from "../../src/share.js";
import { htmlHeaders } from "../../src/html.js";
import { cardPage, homePage, messagePage } from "../../src/pages.js";
import { validateCard } from "../../src/validate.js";

const TRICKY = "I'm The Serial Weekend Founder 🚀 — 12 startups & 3 pivots #WorkWrapped?\n100% local: a+b=c / ok";
const URL_ = "https://ww.example/c/abcdefghijkm";

test("X intent encodes emoji, #, &, newlines and the url separately", () => {
  const u = xIntent(TRICKY, URL_);
  assert.ok(u.startsWith("https://x.com/intent/post?text="));
  const q = new URL(u).searchParams;
  assert.equal(q.get("text"), TRICKY);
  assert.equal(q.get("url"), URL_);
  assert.equal([...q.keys()].join(","), "text,url"); // '&' and '#' inside the caption didn't leak
  assert.ok(!u.includes("#") && !u.includes(" ") && !u.includes("🚀"));
  assert.ok(u.includes("%F0%9F%9A%80")); // 🚀 as UTF-8
  assert.equal(new URL(xIntent("hi", "")).searchParams.has("url"), false);
});

test("LinkedIn takes only the url; WhatsApp appends the link to the text", () => {
  assert.equal(linkedinIntent(URL_), "https://www.linkedin.com/sharing/share-offsite/?url=" + encodeURIComponent(URL_));
  const w = new URL(whatsappIntent(TRICKY, URL_));
  assert.equal(w.origin + w.pathname, "https://wa.me/");
  assert.equal(w.searchParams.get("text"), TRICKY + "\n\n" + URL_);
  assert.equal(new URL(whatsappIntent("", URL_)).searchParams.get("text"), URL_);
  assert.equal(buildIntent("x", "a", "b"), xIntent("a", "b"));
  assert.equal(buildIntent(/** @type {any} */ ("nope"), "a", "b"), "");
});

// The deck carries its own copy of the builders between `ww:intents` markers.
function deckIntents() {
  const tpl = readFileSync(new URL("../../../src/assets/story_template.html", import.meta.url), "utf8");
  const m = tpl.match(/\/\/ <ww:intents>[\s\S]*?\n([\s\S]*?)\/\/ <\/ww:intents>/);
  assert.ok(m, "ww:intents block not found in story_template.html");
  return new Function(m[1] + "\nreturn INTENTS;")();
}

test("deck intent builders match the leaderboard's byte for byte", () => {
  const D = deckIntents();
  const captions = [TRICKY, "", "plain", "émoji 🤬🔋 & <b>tags</b> ? = % +", "line1\n\nline2 #tag&x=1"];
  const urls = [URL_, "https://github.com/jagritvats/workwrapped", ""];
  for (const t of ["x", "linkedin", "whatsapp"]) {
    for (const c of captions) for (const u of urls) assert.equal(D.buildIntent(t, c, u), buildIntent(/** @type {any} */ (t), c, u), `${t} ${c} ${u}`);
  }
});

test("deck socialText swaps the repo URL for the install command (one link per post)", () => {
  const { socialText } = deckIntents();
  const repo = "https://github.com/jagritvats/workwrapped";
  const install = "npx workwrapped";
  // Rust-built caption: repo inline, no install command.
  assert.equal(
    socialText(`I'm The Corporate Phantom 👻 — 3 tabs in 2026. Get your #WorkWrapped: ${repo}`, repo, install),
    "I'm The Corporate Phantom 👻 — 3 tabs in 2026. Get your #WorkWrapped: npx workwrapped"
  );
  // Client fallback caption: install line + repo on its own line.
  assert.equal(socialText(`hook\n\nWrap yours: ${install}\n${repo}\n#WorkWrapped`, repo, install), "hook\n\nWrap yours: npx workwrapped\n#WorkWrapped");
  assert.equal(socialText("no links here", repo, install), "no links here");
});

test("card caption: archetype + emoji + hook + hashtag + install command", () => {
  const c = cardCaption({ archetype_title: "The Corporate Phantom", archetype_emoji: "👻", hook: "3 meetings & 0 commits", year: 2026 });
  assert.equal(c, "I'm The Corporate Phantom 👻 of 2026.\n3 meetings & 0 commits\n#WorkWrapped · wrap yours: npx workwrapped");
  assert.ok(!cardCaption({ archetype_title: "The Corporate Phantom", archetype_emoji: "👻", hook: "", year: 2026 }).includes("\n\n"));
});

test("card page renders the share row with canonical-URL intents and no inline handlers", () => {
  const sample = JSON.parse(readFileSync(new URL("../sample-share.json", import.meta.url), "utf8"));
  const card = validateCard(sample).card;
  const row = { id: "abcdefghijkm", gh_id: null, gh_login: null, gh_avatar: null, listed: 0 };
  const out = cardPage({ row, card, origin: "https://ww.example", nonce: "N", justClaimed: false });
  const unesc = (s) => s.replace(/&#(\d+);/g, (_, n) => String.fromCharCode(Number(n)));
  const hrefs = [...out.matchAll(/data-intent="(\w+)" href="([^"]+)"/g)].map((m) => [m[1], unesc(m[2])]);
  assert.deepEqual(hrefs.map((h) => h[0]), ["x", "linkedin", "whatsapp"]);
  const caption = cardCaption(card);
  for (const [t, href] of hrefs) assert.equal(href, buildIntent(/** @type {any} */ (t), caption, "https://ww.example/c/abcdefghijkm"));
  assert.ok(out.includes('id="ig-share" href="/c/abcdefghijkm/og.png" download='));
  assert.ok(out.includes('data-copy="#card-url"') && out.includes('id="native-share" hidden'));
  assert.ok(!/\son[a-z]+=/i.test(out), "inline event handler found (CSP forbids them)");
  assert.equal((out.match(/<script/g) || []).length, 1);
  assert.ok(out.includes('<script nonce="N">'));
  assert.ok(out.includes("Open source &middot; 100% local &middot; github.com/jagritvats/workwrapped"));
});

test("every page has the open-source footer; CSP stays nonce-only", () => {
  const home = homePage({ year: 2026, years: [], boards: {}, dist: [], origin: "https://x", nonce: "N" });
  const msg = messagePage({ nonce: "N", emoji: "x", title: "Nope", text: "t" });
  for (const p of [home, msg]) {
    assert.ok(p.includes('class="site-foot"'));
    assert.ok(p.includes('class="gh-link" href="https://github.com/jagritvats/workwrapped"'));
  }
  assert.ok(home.includes('class="getstrip"') && home.includes('data-copy="#strip-cmd"') && home.includes('href="/demo/"'));
  const csp = htmlHeaders("N")["content-security-policy"];
  assert.ok(csp.includes("script-src 'nonce-N'") && !csp.includes("unsafe-eval") && !/script-src[^;]*unsafe-inline/.test(csp));
});
