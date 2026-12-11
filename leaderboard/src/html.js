// @ts-check
// HTML helpers: escaping, page shell, shared styles and the tiny client script.

import { PROJECT } from "./config.js";
import { b64url } from "./crypto.js";

/** Escapes text for HTML element and attribute contexts. @param {unknown} v */
export function esc(v) {
  return String(v ?? "").replace(/[&<>"'`=]/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** Tagged template that escapes every interpolation unless wrapped with raw(). */
export class Raw {
  /** @param {string} s */
  constructor(s) {
    this.s = s;
  }
  toString() {
    return this.s;
  }
}
/** @param {string} s */
export const raw = (s) => new Raw(s);

/**
 * @param {TemplateStringsArray} strings
 * @param {...unknown} values
 */
export function html(strings, ...values) {
  let out = strings[0];
  for (let i = 0; i < values.length; i++) out += render(values[i]) + strings[i + 1];
  return new Raw(out);
}

/** @param {unknown} v @returns {string} */
function render(v) {
  if (v instanceof Raw) return v.s;
  if (Array.isArray(v)) return v.map(render).join("");
  if (v === null || v === undefined || v === false) return "";
  return esc(v);
}

export function newNonce() {
  return b64url(crypto.getRandomValues(new Uint8Array(16)));
}

/**
 * Security headers for HTML responses. Inline <style>/<script> are nonce'd; style attributes
 * (bar widths) are allowed. Images: self + GitHub avatars only. No third-party scripts.
 * @param {string} nonce
 */
export function htmlHeaders(nonce, extra = {}) {
  return {
    "content-type": "text/html; charset=utf-8",
    "content-security-policy": [
      "default-src 'none'",
      `script-src 'nonce-${nonce}'`,
      `style-src 'nonce-${nonce}'`,
      "style-src-attr 'unsafe-inline'",
      "img-src 'self' data: https://avatars.githubusercontent.com",
      "connect-src 'self'",
      "base-uri 'none'",
      "form-action 'self'",
      "frame-ancestors 'none'",
    ].join("; "),
    "x-content-type-options": "nosniff",
    "referrer-policy": "strict-origin-when-cross-origin",
    "permissions-policy": "camera=(), microphone=(), geolocation=(), interest-cohort=()",
    "cross-origin-opener-policy": "same-origin",
    ...extra,
  };
}

/**
 * @param {{ title: string, nonce: string, head?: Raw, body: Raw, bodyClass?: string }} p
 */
export function page(p) {
  return html`<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="color-scheme" content="dark">
<meta name="theme-color" content="#07080d">
<title>${p.title}</title>
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
${p.head ?? ""}
<style nonce="${p.nonce}">${raw(CSS)}</style>
</head>
<body class="${p.bodyClass ?? ""}">
<a class="skip" href="#main">Skip to content</a>
${p.body}
${siteFooter()}
<script nonce="${p.nonce}">${raw(CLIENT_JS)}</script>
</body>
</html>`.s;
}

export function topbar(right = raw("")) {
  return html`<header class="topbar">
  <a class="brand" href="/" aria-label="${PROJECT.name} leaderboard home"><span class="brand-mark" aria-hidden="true">W</span><span>Work<b>Wrapped</b></span></a>
  <div class="topbar-right">${right}<a class="gh-link" href="${PROJECT.repoUrl}" rel="noopener" aria-label="${PROJECT.name} on GitHub (open source)" title="Open source on GitHub">${raw(GH_ICON)}</a></div>
</header>`;
}

const GH_ICON =
  '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="currentColor"><path d="M12 2a10 10 0 00-3.16 19.49c.5.09.68-.22.68-.48v-1.7c-2.78.6-3.37-1.34-3.37-1.34-.45-1.16-1.11-1.47-1.11-1.47-.91-.62.07-.6.07-.6 1 .07 1.53 1.03 1.53 1.03.9 1.52 2.34 1.08 2.91.83.09-.65.35-1.09.63-1.34-2.22-.25-4.55-1.11-4.55-4.94 0-1.09.39-1.98 1.03-2.68-.1-.25-.45-1.27.1-2.65 0 0 .84-.27 2.75 1.02a9.6 9.6 0 015 0c1.91-1.29 2.75-1.02 2.75-1.02.55 1.38.2 2.4.1 2.65.64.7 1.03 1.59 1.03 2.68 0 3.84-2.34 4.69-4.57 4.93.36.31.68.92.68 1.85v2.75c0 .27.18.58.69.48A10 10 0 0012 2z"/></svg>';

/** Small persistent trust footer on every page. */
export function siteFooter() {
  const host = PROJECT.repoUrl.replace(/^https?:\/\//, "");
  return html`<footer class="site-foot"><a href="${PROJECT.repoUrl}" rel="noopener">${raw(GH_ICON)}<span>Open source &middot; 100% local &middot; ${host}</span></a></footer>`;
}

export function ctaBlock() {
  return html`<section class="cta" aria-labelledby="cta-h">
  <h2 id="cta-h">Get your own ${PROJECT.name}</h2>
  <p class="muted">Your laptop, your coding agents, your dev graveyard. 100% local: nothing leaves your machine unless you hit share.</p>
  <div class="install">
    <code id="install-cmd">${PROJECT.installCmd}</code>
    <button type="button" class="copy" data-copy="#install-cmd">Copy</button>
  </div>
  <p class="install-note dim">Paste it into any terminal: macOS, Linux, Windows or WSL (Node 16+). No Node? <a href="${PROJECT.repoUrl}#install" rel="noopener">One-line installer</a>.</p>
  <div><a class="repo" href="/demo/">See a demo deck &rarr;</a> &nbsp;&middot;&nbsp; <a class="repo" href="${PROJECT.repoUrl}" rel="noopener">View on GitHub &rarr;</a></div>
</section>`;
}

/**
 * Slim "get yours" strip for the top of a page: lead text, install command + Copy, demo link.
 * @param {ReturnType<typeof html>} lead
 */
export function getStrip(lead) {
  return html`<div class="getstrip">
    <span class="gs-lead">${lead}</span>
    <span class="gs-cmd"><code id="strip-cmd">${PROJECT.installCmd}</code><button type="button" class="copy" data-copy="#strip-cmd" aria-label="Copy install command">Copy</button></span>
    <a class="gs-demo" href="/demo/">demo &rarr;</a>
  </div>`;
}

/**
 * Floating install bar. Rendered hidden; the client script shows it once the visitor has scrolled
 * and neither the top strip nor the bottom CTA is on screen. Dismissal lasts for the tab session.
 * @param {ReturnType<typeof html>} lead
 */
export function stickyCta(lead) {
  return html`<aside class="stickycta" id="stickycta" aria-label="Get your own ${PROJECT.name}" hidden>
  <span class="sc-lead">${lead}</span>
  <span class="gs-cmd"><code id="sticky-cmd">${PROJECT.installCmd}</code><button type="button" class="copy" data-copy="#sticky-cmd" aria-label="Copy install command">Copy</button></span>
  <button type="button" class="sc-x" aria-label="Dismiss">&times;</button>
</aside>`;
}

const CSS = String.raw`
:root{--bg:#07080d;--panel:rgba(255,255,255,.055);--panel2:rgba(255,255,255,.1);--border:rgba(255,255,255,.13);
--text:#f8fafc;--muted:rgba(248,250,252,.72);--dim:rgba(248,250,252,.5);--accent:#a3ff12;--accent2:#10b981;--danger:#fb7185;
--sans:ui-sans-serif,-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,"Helvetica Neue",Arial,sans-serif;
--display:"Arial Black","Impact",ui-sans-serif,-apple-system,"Segoe UI",sans-serif;
--mono:ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,"Liberation Mono",monospace}
*{box-sizing:border-box}
html{-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--text);font:16px/1.5 var(--sans);-webkit-font-smoothing:antialiased;min-height:100vh;
background-image:radial-gradient(900px 500px at 85% -10%,rgba(163,255,18,.13),transparent 60%),radial-gradient(700px 500px at -10% 20%,rgba(139,92,246,.14),transparent 60%)}
a{color:var(--accent)}
:focus-visible{outline:3px solid var(--accent);outline-offset:3px;border-radius:6px}
.skip{position:absolute;left:-999px;top:8px;background:var(--accent);color:#000;padding:8px 12px;border-radius:8px;z-index:9}
.skip:focus{left:8px}
.muted{color:var(--muted)}.dim{color:var(--dim)}
.wrap{max-width:980px;margin:0 auto;padding:0 20px 40px}
.topbar{max-width:980px;margin:0 auto;display:flex;align-items:center;justify-content:space-between;gap:12px;padding:18px 20px}
.brand{display:flex;align-items:center;gap:10px;color:var(--text);text-decoration:none;font-weight:600;letter-spacing:.01em}
.brand b{color:var(--accent)}
.brand-mark{display:grid;place-items:center;width:30px;height:30px;border-radius:9px;background:var(--accent);color:#07080d;font:900 17px/1 var(--display)}
.topbar-right{display:flex;align-items:center;gap:10px}
.pill-link{color:var(--text);text-decoration:none;border:1px solid var(--border);padding:7px 14px;border-radius:999px;font-size:14px;background:var(--panel)}
.pill-link:hover{border-color:var(--accent)}
.gh-link{display:inline-grid;place-items:center;width:34px;height:34px;border-radius:50%;border:1px solid var(--border);background:var(--panel);color:var(--muted)}
.gh-link svg{width:18px;height:18px}
.gh-link:hover{color:var(--text);border-color:var(--accent)}
.site-foot{max-width:980px;margin:0 auto;padding:18px 20px calc(22px + env(safe-area-inset-bottom));text-align:center;border-top:1px solid rgba(255,255,255,.06)}
.site-foot a{color:var(--dim);font-size:12.5px;line-height:1.6;text-decoration:none}
.site-foot a:hover{color:var(--text)}
.site-foot svg{width:15px;height:15px;vertical-align:-3px;margin-right:7px}
.kicker{font:700 12px/1 var(--mono);letter-spacing:.18em;text-transform:uppercase;color:var(--accent)}
h1,h2,h3{margin:0}
.display{font-family:var(--display);font-weight:900;letter-spacing:-.02em;line-height:.98}

/* ---------- Home ---------- */
.getstrip{display:flex;align-items:center;flex-wrap:wrap;gap:6px 12px;margin:0 0 4px;padding:4px 5px 4px 14px;border:1px solid var(--border);border-radius:16px;background:var(--panel);font-size:14px;color:var(--muted)}
.gs-lead{white-space:nowrap}
.gs-cmd{display:inline-flex;align-items:center;gap:6px;background:#000;border:1px solid var(--border);border-radius:10px;padding:2px 2px 2px 10px}
.gs-cmd code{font:13px/1 var(--mono);color:var(--accent);white-space:nowrap}
.gs-cmd .copy{padding:5px 10px;font-size:12px;border-radius:8px}
.gs-demo{font-weight:600;text-decoration:none;white-space:nowrap;margin-left:auto;padding-right:8px}
.hero{padding:14px 0 4px}
.hero h1{font-size:clamp(32px,7vw,64px);margin:8px 0 8px}
.hero h1 em{font-style:normal;color:var(--accent)}
.hero p{margin:0;max-width:560px}
.yearform{display:flex;align-items:center;gap:8px}
.yearform label{font-size:13px;color:var(--dim)}
select{appearance:none;background:var(--panel) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='6'%3E%3Cpath d='M0 0l5 6 5-6z' fill='%23a3ff12'/%3E%3C/svg%3E") no-repeat right 12px center;
color:var(--text);border:1px solid var(--border);border-radius:999px;padding:7px 30px 7px 14px;font:600 14px var(--sans)}
.noscript-go{font:600 13px var(--sans);background:var(--accent);color:#000;border:0;border-radius:999px;padding:7px 12px}
.js .noscript-go{display:none}
.vb{display:inline-grid;place-items:center;flex:none;width:16px;height:16px;border-radius:50%;background:var(--accent);color:#07080d;font:900 10px/1 var(--sans);vertical-align:1px;margin-left:5px}
.boardbar{display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px 14px;margin:14px 0 0}
.statline{display:flex;flex-wrap:wrap;align-items:center;gap:2px 8px;margin:0;font-size:14px;color:var(--muted)}
.statline b{color:var(--text);font-weight:800}
.statline .sep{color:var(--dim)}
.statline .vb{margin-left:4px}
.vfilter{display:inline-flex;margin-left:auto;padding:3px;border:1px solid var(--border);border-radius:999px;background:var(--panel);font:600 13px var(--sans)}
.vfilter a{display:inline-flex;align-items:center;gap:6px;padding:5px 12px;border-radius:999px;color:var(--muted);text-decoration:none;white-space:nowrap}
.vfilter a:hover{color:var(--text)}
.vfilter a[aria-current=page]{background:var(--panel2);color:var(--text)}
.vfilter .vb{margin:0}
.whos{margin:26px 0 0;padding:16px 18px;border:1px solid var(--border);border-radius:20px;background:var(--panel)}
.whos-head{display:flex;align-items:baseline;justify-content:space-between;flex-wrap:wrap;gap:2px 12px;margin-bottom:10px}
.whos-head h2{font:900 18px/1.1 var(--display);letter-spacing:-.01em}
.whos-head span{font-size:12.5px;color:var(--dim)}
.whos-list{list-style:none;margin:0;padding:0;display:grid;gap:8px 22px}
.whos-list li{display:grid;grid-template-columns:1fr auto;gap:3px 10px;align-items:center;font-size:13.5px}
.whos-list .t{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--muted)}
.whos-list b{font-weight:800}
.whos-list .bar{grid-column:1/-1;display:block;height:6px;border-radius:999px;background:var(--panel2);overflow:hidden}
.whos-list .bar i{display:block;height:100%;border-radius:999px}
@media (min-width:640px){.whos-list{grid-template-columns:1fr 1fr}}
.tabs{display:flex;gap:8px;overflow-x:auto;padding:12px 0 14px;margin:0 -20px;padding-left:20px;padding-right:20px;scrollbar-width:none}
.tabs::-webkit-scrollbar{display:none}
.tab{flex:none;border:1px solid var(--border);background:var(--panel);color:var(--muted);border-radius:999px;padding:9px 15px;font:600 14px var(--sans);cursor:pointer;white-space:nowrap;text-decoration:none}
.tab:hover{color:var(--text)}
.tab[aria-selected=true]{background:var(--accent);border-color:var(--accent);color:#07080d}
.panel[hidden]{display:none}
.board{list-style:none;margin:0;padding:0;display:grid;gap:8px}
.row{display:grid;grid-template-columns:44px 44px 1fr auto;align-items:center;gap:12px;padding:12px 16px;border:1px solid var(--border);border-radius:18px;background:var(--panel);text-decoration:none;color:var(--text);transition:transform .12s ease,border-color .12s ease}
.row:hover{transform:translateY(-1px);border-color:rgba(163,255,18,.55)}
.rank{font:900 22px/1 var(--display);color:var(--dim);text-align:center}
.row.top1{background:linear-gradient(90deg,rgba(163,255,18,.18),rgba(163,255,18,.03));border-color:rgba(163,255,18,.5)}
.row.top1 .rank{color:var(--accent);font-size:28px}
.row.top2 .rank,.row.top3 .rank{color:var(--text)}
.av{width:44px;height:44px;border-radius:50%;background:var(--panel2);object-fit:cover}
.av.ph{display:grid;place-items:center;font:900 19px/1 var(--display);color:#07080d}
.av.anon{display:grid;place-items:center;font-size:21px;line-height:1;background:rgba(255,255,255,.08);border:1px dashed rgba(255,255,255,.22)}
.who{min-width:0}
.who b{display:block;font-size:16px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.who b.nm{display:flex;align-items:center;min-width:0}
.who b.nm>span{display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:inherit;color:inherit}
.row.is-anon .who b.nm{color:var(--muted)}
.who .vb{display:inline-grid;color:#07080d;font-size:10px;margin-left:6px;overflow:visible}
.who span{display:block;font-size:13px;color:var(--dim);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.val{text-align:right}
.val b{display:block;font:900 clamp(20px,4vw,26px)/1 var(--display);letter-spacing:-.01em}
.val span{font-size:12px;color:var(--dim)}
.empty{padding:36px 20px;text-align:center;border:1px dashed var(--border);border-radius:22px;color:var(--muted)}
.empty .big{font-size:44px;display:block;margin-bottom:6px}

/* ---------- Card ---------- */
.card-page{display:grid;grid-template-columns:minmax(0,1fr);gap:22px;justify-items:center;padding-top:6px}
.toast{width:100%;max-width:560px;border:1px solid rgba(163,255,18,.5);background:rgba(163,255,18,.1);color:var(--text);padding:12px 16px;border-radius:14px;font-weight:600}
.receipt{position:relative;width:100%;max-width:560px;background:#f4f1e8;color:#121212;border-radius:6px 6px 0 0;padding:30px 26px 24px;
box-shadow:0 30px 80px -30px rgba(163,255,18,.45),0 0 0 1px rgba(255,255,255,.08);font-family:var(--mono)}
.receipt::after{content:"";position:absolute;left:0;right:0;bottom:-14px;height:14px;
background:linear-gradient(-45deg,transparent 10px,#f4f1e8 0) 0 0/20px 14px repeat-x,linear-gradient(45deg,transparent 10px,#f4f1e8 0) 0 0/20px 14px repeat-x}
.r-head{text-align:center;border-bottom:2px dashed #121212;padding-bottom:18px}
.r-head .kicker{color:#121212;opacity:.7}
.r-emoji{font-size:112px;line-height:1.05;margin:14px 0 6px;filter:drop-shadow(0 8px 0 rgba(0,0,0,.08))}
.r-title{font:900 clamp(26px,6.4vw,38px)/1.02 var(--display);letter-spacing:-.02em;margin:0 0 12px;font-family:var(--display)}
.r-hook{font:600 16px/1.45 var(--sans);margin:0 auto;max-width:440px;color:#2a2a2a}
.r-owner{display:inline-flex;align-items:center;gap:8px;margin-top:14px;padding:5px 12px 5px 5px;border-radius:999px;background:#121212;color:#f4f1e8;text-decoration:none;font:700 14px var(--sans)}
.r-owner img{width:26px;height:26px;border-radius:50%}
.r-owner .vb{margin-left:6px}
.r-anon{padding:5px 14px 5px 6px}
.r-anon-g{display:grid;place-items:center;width:26px;height:26px;border-radius:50%;background:rgba(255,255,255,.14);font-size:15px}
.soc-sub.upgrade{max-width:460px;margin:0 auto;line-height:1.5}
.soc-sub.upgrade b{color:var(--text)}
.r-big{display:grid;grid-template-columns:1fr 1fr;gap:10px;padding:18px 0;border-bottom:2px dashed #121212}
.r-big div{background:#121212;color:#f4f1e8;border-radius:12px;padding:12px 14px}
.r-big b{display:block;font:900 40px/1 var(--display);color:var(--accent)}
.r-big span{font-size:11px;letter-spacing:.14em;text-transform:uppercase;opacity:.75}
.r-sec{padding:16px 0;border-bottom:2px dashed #121212}
.r-sec h2{font:700 12px/1 var(--mono);letter-spacing:.18em;text-transform:uppercase;margin:0 0 10px;opacity:.7}
.lines{list-style:none;margin:0;padding:0;display:grid;gap:6px;font-size:14px}
.lines li{display:flex;align-items:baseline;gap:8px}
.lines .lbl{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;text-transform:uppercase;letter-spacing:.03em}
.lines .dots{flex:1;border-bottom:2px dotted rgba(18,18,18,.35);transform:translateY(-4px);min-width:12px}
.lines .num{font-weight:800;white-space:nowrap}
.chips{display:flex;flex-wrap:wrap;gap:6px}
.chip{display:inline-flex;align-items:center;gap:6px;border:1.5px solid #121212;border-radius:999px;padding:4px 10px;font:600 13px var(--sans)}
.chip.dark{background:#121212;color:#f4f1e8}
.mix{display:grid;gap:7px;font-size:13px}
.mix-row{display:grid;grid-template-columns:1fr 52px;gap:4px 10px;align-items:center}
.mix-row .t{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.mix-row .p{text-align:right;font-weight:800}
.bar{grid-column:1/-1;height:9px;border-radius:999px;background:rgba(18,18,18,.1);overflow:hidden}
.bar span{display:block;height:100%;border-radius:999px;background:#121212}
.r-foot{padding-top:16px;text-align:center;font-size:12px;letter-spacing:.08em}
.barcode{height:44px;margin:10px auto 6px;max-width:300px;background:repeating-linear-gradient(90deg,#121212 0 2px,transparent 2px 4px,#121212 4px 7px,transparent 7px 9px,#121212 9px 10px,transparent 10px 13px)}
.share-row{display:flex;gap:8px;flex-wrap:wrap;justify-content:center;margin-top:8px}
.soc-wrap{width:100%;max-width:560px;margin-top:8px;text-align:center}
.soc-row{display:flex;gap:10px;justify-content:center;flex-wrap:wrap}
.soc{display:inline-grid;place-items:center;flex:none;width:48px;height:48px;padding:0;border-radius:50%;border:1px solid var(--border);background:var(--panel);color:var(--text);cursor:pointer;text-decoration:none;transition:background .15s ease,border-color .15s ease,transform .12s ease}
.soc svg{width:21px;height:21px}
.soc:hover{transform:translateY(-1px);border-color:rgba(255,255,255,.35)}
.soc[data-soc=x]:hover{background:#000}
.soc[data-soc=linkedin]:hover{background:#0a66c2;border-color:#0a66c2}
.soc[data-soc=whatsapp]:hover{background:#1da851;border-color:#1da851}
.soc[data-soc=instagram]:hover{background:linear-gradient(45deg,#f9a825,#e1306c 45%,#833ab4);border-color:#e1306c}
.soc[data-soc=copy]:hover,.soc[data-soc=more]:hover{background:var(--accent);border-color:var(--accent);color:#07080d}
.soc.done{background:var(--accent);border-color:var(--accent);color:#07080d}
.soc[hidden]{display:none}
.soc-tip{min-height:1.5em;margin:10px auto 0;max-width:420px;font-size:13px;line-height:1.45;color:var(--muted)}
.soc-tip:empty{min-height:0;margin:0}
.soc-sub{margin:8px 0 0;font-size:13px;color:var(--dim)}
.soc-sub a{color:var(--muted)}
.btn{display:inline-flex;align-items:center;gap:8px;border:1px solid var(--border);background:var(--panel);color:var(--text);border-radius:999px;padding:10px 16px;font:600 14px var(--sans);text-decoration:none;cursor:pointer}
.btn.primary{background:var(--accent);color:#07080d;border-color:var(--accent)}
.cta{width:100%;max-width:560px;margin:34px auto 0;padding:24px;border:1px solid var(--border);border-radius:22px;background:var(--panel);text-align:center}
.cta h2{font:900 clamp(24px,5vw,32px)/1.05 var(--display);letter-spacing:-.02em;margin-bottom:8px}
.cta p{margin:0 auto 16px;max-width:440px;font-size:15px}
.install{display:flex;align-items:center;gap:8px;background:#000;border:1px solid var(--border);border-radius:14px;padding:8px 8px 8px 14px;text-align:left}
.install code{flex:1;font:13px/1.45 var(--mono);color:var(--accent);overflow-wrap:anywhere}
.install code::before{content:"$ ";color:var(--dim)}
.cta p.install-note{margin:10px auto 14px;font-size:13px}
.card-page .getstrip{width:100%;max-width:560px;margin:0 auto 14px}
.gs-lead em{font-style:normal;color:var(--accent);font-weight:700}
.gs-m{display:none}
.stickycta{position:fixed;left:50%;bottom:calc(14px + env(safe-area-inset-bottom));transform:translateX(-50%);z-index:8;display:flex;align-items:center;gap:10px;
max-width:calc(100% - 20px);padding:6px 4px 6px 16px;border:1px solid rgba(163,255,18,.4);border-radius:16px;background:rgba(10,12,18,.94);
-webkit-backdrop-filter:blur(10px);backdrop-filter:blur(10px);box-shadow:0 14px 44px rgba(0,0,0,.6),0 0 0 4px rgba(163,255,18,.06);font-size:14px;white-space:nowrap;animation:scIn .25s ease-out}
.stickycta[hidden]{display:none}
.sc-lead{font-weight:600;overflow:hidden;text-overflow:ellipsis;min-width:0}.sc-lead b{color:var(--accent)}
.sc-x{flex:none;border:0;background:none;color:var(--dim);font-size:22px;line-height:1;padding:2px 8px;cursor:pointer}.sc-x:hover{color:var(--text)}
@keyframes scIn{from{opacity:0;transform:translate(-50%,12px)}to{opacity:1;transform:translate(-50%,0)}}
.copy{flex:none;border:0;border-radius:10px;background:var(--panel2);color:var(--text);font:600 13px var(--sans);padding:8px 12px;cursor:pointer}
.copy:hover{background:var(--accent);color:#000}
.repo{display:inline-block;margin-top:14px;font-weight:600;text-decoration:none}
.foot{margin:40px auto 0;text-align:center;font-size:13px;color:var(--dim)}
.foot a{color:var(--muted)}
.msg{max-width:560px;margin:40px auto;text-align:center}
.msg .big{font-size:72px}
.msg h1{font:900 clamp(28px,6vw,44px)/1.05 var(--display);margin:8px 0 12px}
.confirm h1{font-size:clamp(24px,5vw,36px)}
.cf-card{display:grid;gap:12px;justify-items:center;margin:18px auto;padding:20px;max-width:420px;border:1px solid var(--border);border-radius:22px;background:var(--panel)}
.cf-who{display:flex;align-items:center;gap:10px;font-size:17px}
.cf-who img,.cf-who .av{width:48px;height:48px;border-radius:50%}
.cf-arch{display:flex;align-items:center;gap:10px;font:900 20px/1.15 var(--display)}
.cf-emoji{font-size:40px}
.cf-score b{display:block;font:900 40px/1 var(--display);color:var(--accent)}
.cf-score span{font-size:11px;letter-spacing:.14em;text-transform:uppercase;color:var(--muted)}
.cf-link{font-size:14px}
.cf-note{font-size:14px;margin:10px auto;max-width:460px}
.cf-actions{display:flex;gap:10px;justify-content:center;flex-wrap:wrap;margin-top:18px}
.cf-actions .btn{font-size:15px;padding:12px 20px}
@media (max-width:520px){
 .row{grid-template-columns:30px 38px 1fr auto;gap:10px;padding:10px 12px}
 .av{width:38px;height:38px}.rank{font-size:18px}.row.top1 .rank{font-size:22px}
 .receipt{padding:24px 18px 20px}.r-emoji{font-size:92px}.r-big b{font-size:32px}
 .topbar .brand span:last-child{display:none}
 .getstrip{flex-wrap:nowrap;font-size:13px;gap:8px;padding-left:12px}.gs-x{display:none}.gs-demo{padding-right:4px}
 .gs-lead{min-width:0;overflow:hidden;text-overflow:ellipsis}.gs-cmd{flex:none}.gs-cmd code{font-size:12px}
 .gs-m{display:inline}
 .stickycta{font-size:13px;gap:8px;padding-left:12px;width:calc(100% - 20px);justify-content:space-between}
 .soc-row{gap:8px}.soc{width:44px;height:44px}.soc svg{width:19px;height:19px}
 .statline{font-size:13px}.vfilter{font-size:12.5px}.vfilter a{padding:4px 10px}
 .av.anon{font-size:18px}
}
@media (min-width:760px){.tabs{flex-wrap:wrap;overflow:visible}}
@media (prefers-reduced-motion:reduce){*{transition:none!important}}
`;

// Tabs (ARIA, arrow keys, #hash), year select auto-submit, copy buttons, native share.
const CLIENT_JS = String.raw`
document.documentElement.classList.add("js");
(function(){
  var tabs=[].slice.call(document.querySelectorAll('[role=tab]'));
  function show(t,focus){tabs.forEach(function(x){var on=x===t;x.setAttribute('aria-selected',on);x.tabIndex=on?0:-1;
    document.getElementById(x.getAttribute('aria-controls')).hidden=!on;});
    if(focus)t.focus();history.replaceState(null,'','#'+t.dataset.cat);}
  tabs.forEach(function(t,i){t.addEventListener('click',function(e){e.preventDefault();show(t);});
    t.addEventListener('keydown',function(e){var d=e.key==='ArrowRight'?1:e.key==='ArrowLeft'?-1:0;
      if(d){e.preventDefault();show(tabs[(i+d+tabs.length)%tabs.length],true);}});});
  if(tabs.length){var h=location.hash.slice(1);var m=tabs.filter(function(t){return t.dataset.cat===h;})[0];show(m||tabs[0]);if(!m)history.replaceState(null,'',location.pathname+location.search);}
  var sel=document.getElementById('year');if(sel)sel.addEventListener('change',function(){sel.form.submit();});
  [].slice.call(document.querySelectorAll('[data-keep-hash]')).forEach(function(a){a.addEventListener('click',function(){if(location.hash)a.href=a.href.split('#')[0]+location.hash;});});
  var tipEl=document.getElementById('soc-tip'),tipT=0;
  function tip(m){if(!tipEl)return;tipEl.textContent=m;clearTimeout(tipT);tipT=setTimeout(function(){tipEl.textContent='';},6000);}
  function copy(txt){return navigator.clipboard&&navigator.clipboard.writeText?navigator.clipboard.writeText(txt):Promise.reject();}
  [].slice.call(document.querySelectorAll('[data-copy]')).forEach(function(b){b.addEventListener('click',function(){
    var el=document.querySelector(b.dataset.copy);var txt=el?(el.value||el.textContent):b.dataset.copy;
    copy(txt).then(function(){
      if(b.classList.contains('soc')){b.classList.add('done');tip('Link copied');setTimeout(function(){b.classList.remove('done');},1400);return;}
      var o=b.textContent;b.textContent='Copied!';setTimeout(function(){b.textContent=o;},1400);
    },function(){if(b.classList.contains('soc'))tip('Copy failed. Long-press the address bar to copy the link.');});});});
  // Floating install bar: only after a scroll, and never while the strip or the bottom CTA is visible.
  var sc=document.getElementById('stickycta');
  if(sc&&window.IntersectionObserver){
    var inView=[],past=false,off=false;try{off=sessionStorage.getItem('ww-sc')==='off';}catch(_){}
    var upd=function(){sc.hidden=off||!past||inView.length>0;};
    var io=new IntersectionObserver(function(es){es.forEach(function(e){var i=inView.indexOf(e.target);
      if(e.isIntersecting&&i<0)inView.push(e.target);else if(!e.isIntersecting&&i>=0)inView.splice(i,1);});upd();});
    [].slice.call(document.querySelectorAll('.getstrip,.cta')).forEach(function(el){io.observe(el);});
    var watchScroll=function(){var p=(window.scrollY||0)>320;if(p!==past){past=p;upd();}};
    window.addEventListener('scroll',watchScroll,{passive:true});watchScroll();
    sc.querySelector('.sc-x').addEventListener('click',function(){off=true;try{sessionStorage.setItem('ww-sc','off');}catch(_){}upd();});
  }
  var shareUrl=location.origin+location.pathname;
  var sh=document.getElementById('native-share');
  if(sh&&navigator.share){sh.hidden=false;sh.addEventListener('click',function(){navigator.share({title:document.title,url:shareUrl}).catch(function(){});});}
  // Social row: phones open the app via a same-tab navigation (universal links); desktops get a popup.
  var wrap=document.querySelector('.soc-wrap');
  var caption=wrap?wrap.getAttribute('data-caption')||'':'';
  var touch=!!(window.matchMedia&&matchMedia('(hover: none) and (pointer: coarse)').matches);
  [].slice.call(document.querySelectorAll('[data-intent]')).forEach(function(a){a.addEventListener('click',function(e){
    if(a.dataset.intent==='linkedin'){copy(caption).then(function(){tip('Caption copied: paste it into your post');},function(){});}
    e.preventDefault();
    if(touch){location.href=a.href;return;}
    window.open(a.href,'_blank','noopener,width=640,height=720');
  });});
  var ig=document.getElementById('ig-share');
  if(ig){
    var probe=null;try{probe=new File([''],'x.png',{type:'image/png'});}catch(_){}
    var canFiles=!!(touch&&probe&&navigator.canShare&&navigator.share&&navigator.canShare({files:[probe]}));
    var pending=null;
    function load(){if(!pending)pending=fetch(ig.getAttribute('href'),{credentials:'same-origin'}).then(function(r){if(!r.ok)throw new Error('http');return r.blob();}).then(function(b){return new File([b],ig.getAttribute('download')||'workwrapped.png',{type:'image/png'});});pending.catch(function(){pending=null;});return pending;}
    if(canFiles){ig.addEventListener('pointerdown',load);ig.addEventListener('focus',load);}
    ig.addEventListener('click',function(e){
      if(!canFiles){tip('Image saved. Post it to your Story from your phone: open this page there and tap the Instagram button.');return;}
      e.preventDefault();
      load().then(function(f){return navigator.share({files:[f],text:caption+'\n'+shareUrl});})
        .then(function(){tip('Pick Instagram (Stories) in the share sheet.');},function(err){
          if(err&&err.name==='AbortError')return;
          tip('Sharing the image didn\u2019t work here, so it was downloaded instead.');var a=document.createElement('a');a.href=ig.getAttribute('href');a.download=ig.getAttribute('download')||'';document.body.appendChild(a);a.click();a.remove();});
    });
  }
})();
`;
