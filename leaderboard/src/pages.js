// @ts-check
// Server-rendered pages. Every dynamic value goes through html`` (auto-escaped).

import { ARCHETYPE_BY_TITLE, ARCHETYPES, BADGE_BY_TITLE, CATEGORIES, GITHUB_AVATAR_PREFIX, PROJECT } from "./config.js";
import { ctaBlock, html, page, raw, topbar } from "./html.js";
import { UNCLAIMED_TTL_DAYS } from "./limits.js";
import { ICONS, buildIntent, cardCaption } from "./share.js";

/** @typedef {import("./validate.js").Card} Card */
/** @typedef {import("./db.js").CardRow} CardRow */
/** @typedef {import("./db.js").BoardRow} BoardRow */

/** @param {string | null | undefined} url */
export function avatarSrc(url, size = 96) {
  if (!url || !url.startsWith(GITHUB_AVATAR_PREFIX)) return null;
  return url + (url.includes("?") ? "&" : "?") + `s=${size}`;
}

/**
 * Page/OG/Twitter description: only server-generated text (the headline is built from
 * whitelisted numbers in validate.js; nothing the client typed).
 * @param {Card} card
 */
export function cardDescription(card) {
  const tail = `Chaos score ${card.chaos_score}/100.`;
  return card.hook.endsWith(tail) ? card.hook : `${card.hook} ${tail}`;
}

/**
 * `card` must come from validateCard (stored payloads are re-validated before rendering), so
 * every string here is from the config.js whitelists or server formatting.
 * @param {{ row: CardRow, card: Card, origin: string, nonce: string, justClaimed: boolean }} p
 */
export function cardPage({ row, card, origin, nonce, justClaimed }) {
  const url = `${origin}/c/${row.id}`;
  const ogImage = `${origin}/c/${row.id}/og.png`;
  const title = `${card.archetype_emoji} ${card.archetype_title} · ${PROJECT.name} ${card.year}`;
  const desc = cardDescription(card);
  const claimed = !!(row.gh_login && row.gh_id);
  const avatar = avatarSrc(row.gh_avatar, 64);

  const head = html`<meta name="description" content="${desc}">
${claimed && row.listed ? "" : raw('<meta name="robots" content="noindex">')}
<link rel="canonical" href="${url}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="${PROJECT.name}">
<meta property="og:title" content="${title}">
<meta property="og:description" content="${desc}">
<meta property="og:url" content="${url}">
<meta property="og:image" content="${ogImage}">
<meta property="og:image:type" content="image/png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="${card.archetype_title}: ${PROJECT.name} ${card.year} card">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="${title}">
<meta name="twitter:description" content="${desc}">
<meta name="twitter:image" content="${ogImage}">`;

  const metrics = card.metrics.map(
    (m) => html`<li><span class="lbl">${m.label}</span><span class="dots" aria-hidden="true"></span><span class="num">${m.display}</span></li>`
  );
  const tiers = card.tiers.map(
    (t) => html`<span class="chip dark">${t.emoji ? html`<span aria-hidden="true">${t.emoji}</span>` : ""}${t.metric}: ${t.tier}</span>`
  );
  const mix = card.archetype_mix.map((m) => {
    const a = ARCHETYPE_BY_TITLE.get(m.title);
    return html`<div class="mix-row"><span class="t"><span aria-hidden="true">${m.emoji}</span> ${m.title}</span><span class="p">${fmtPct(m.pct)}</span>
<div class="bar" role="presentation"><span style="width:${Math.max(1.5, m.pct).toFixed(1)}%;background:${a?.color ?? "#121212"}"></span></div></div>`;
  });
  const badges = card.badges.map((b) => {
    const known = BADGE_BY_TITLE.get(b);
    return known ? html`<span class="chip"><span aria-hidden="true">${known.icon}</span> ${known.title}</span>` : "";
  });

  const body = html`${topbar(html`<a class="pill-link" href="/?year=${card.year}">Leaderboard &rarr;</a>`)}
<main id="main" class="wrap card-page">
  ${justClaimed && claimed ? html`<p class="toast" role="status">You're on the ${card.year} board, @${row.gh_login}. 🎉</p>` : ""}
  <article class="receipt" aria-labelledby="arch-title">
    <header class="r-head">
      <p class="kicker">${PROJECT.name} &middot; ${card.year} &middot; Archetype</p>
      <div class="r-emoji" aria-hidden="true">${card.archetype_emoji}</div>
      <h1 id="arch-title" class="r-title">${card.archetype_title}</h1>
      ${card.hook ? html`<p class="r-hook">${card.hook}</p>` : ""}
      ${
        claimed
          ? html`<a class="r-owner" href="https://github.com/${row.gh_login}" rel="noopener">${avatar ? html`<img src="${avatar}" alt="" width="26" height="26">` : ""}@${row.gh_login}</a>`
          : ""
      }
    </header>
    <div class="r-big">
      <div><b>${card.chaos_score}</b><span>Chaos score /100</span></div>
      <div><b>${card.caffeine_index}</b><span>Caffeine index /100</span></div>
    </div>
    ${metrics.length ? html`<section class="r-sec" aria-labelledby="h-m"><h2 id="h-m">The receipt</h2><ul class="lines">${metrics}</ul></section>` : ""}
    ${tiers.length ? html`<section class="r-sec" aria-labelledby="h-t"><h2 id="h-t">Tiers</h2><div class="chips">${tiers}</div></section>` : ""}
    ${mix.length ? html`<section class="r-sec" aria-labelledby="h-x"><h2 id="h-x">Archetype mix</h2><div class="mix">${mix}</div></section>` : ""}
    ${badges.length ? html`<section class="r-sec" aria-labelledby="h-b"><h2 id="h-b">Badges unlocked</h2><div class="chips">${badges}</div></section>` : ""}
    <footer class="r-foot">
      ${card.agents.length ? html`<div>Agents on payroll: ${card.agents.join(" · ")}</div>` : ""}
      <div class="barcode" aria-hidden="true"></div>
      <div>#${row.id} &middot; Thank you for shipping</div>
    </footer>
  </article>
  ${shareRow({ url, caption: cardCaption(card), ogPath: `/c/${row.id}/og.png`, fileName: `workwrapped-${card.year}-${row.id}.png` })}
  ${claimed ? "" : html`<p class="soc-sub">Cards not claimed with GitHub are removed ${UNCLAIMED_TTL_DAYS} days after they're shared.</p>`}
  ${ctaBlock()}
</main>`;

  return page({ title, nonce, head, body });
}

/**
 * One row of round share buttons. X / LinkedIn / WhatsApp are plain links (they work without JS);
 * the client script upgrades them to popups on desktop and same-tab app opens on phones, copies the
 * caption for LinkedIn, and turns Instagram into a Web Share of og.png where the OS supports it.
 * @param {{ url: string, caption: string, ogPath: string, fileName: string }} p
 */
export function shareRow({ url, caption, ogPath, fileName }) {
  /** @param {"x" | "linkedin" | "whatsapp"} t @param {string} label */
  const intent = (t, label) =>
    html`<a class="soc" data-soc="${t}" data-intent="${t}" href="${buildIntent(t, caption, url)}" target="_blank" rel="noopener noreferrer" aria-label="${label}" title="${label}">${raw(ICONS[t])}</a>`;
  return html`<section class="soc-wrap" aria-label="Share this card" data-caption="${caption}">
  <input type="hidden" id="card-url" value="${url}">
  <div class="soc-row">
    ${intent("x", "Share on X")}
    ${intent("linkedin", "Share on LinkedIn")}
    ${intent("whatsapp", "Share on WhatsApp")}
    <a class="soc" data-soc="instagram" id="ig-share" href="${ogPath}" download="${fileName}" aria-label="Instagram: save the image to post" title="Instagram">${raw(ICONS.instagram)}</a>
    <button type="button" class="soc" data-soc="copy" data-copy="#card-url" aria-label="Copy link" title="Copy link">${raw(ICONS.copy)}</button>
    <button type="button" class="soc" data-soc="more" id="native-share" hidden aria-label="More share options" title="More">${raw(ICONS.more)}</button>
  </div>
  <p class="soc-tip" id="soc-tip" role="status" aria-live="polite"></p>
  <p class="soc-sub"><a href="${ogPath}" download="${fileName}">Download image</a> &middot; 1200&times;630</p>
</section>`;
}

const FMT = {
  /** @param {number} v */ int: (v) => Math.round(v).toLocaleString("en-US"),
  /** @param {number} v */ usd: (v) => "$" + Math.round(v).toLocaleString("en-US"),
  /** @param {number} v */ dec1: (v) => (Math.round(v * 10) / 10).toLocaleString("en-US"),
  /** @param {number} v */ pct: (v) => fmtPct(v),
};

/** @param {number} v */
function fmtPct(v) {
  return `${Math.round(v)}%`;
}

/**
 * @param {{ year: number, years: number[], boards: Record<string, BoardRow[]>,
 *   dist: { title: string, n: number }[], origin: string, nonce: string }} p
 */
export function homePage({ year, years, boards, dist, origin, nonce }) {
  const total = dist.reduce((n, d) => n + d.n, 0);
  const yearOpts = [...new Set([year, new Date().getUTCFullYear(), ...years])].sort((a, b) => b - a);
  const title = `${PROJECT.name} ${year} Leaderboard`;
  const desc = `Who had the most chaotic ${year}? Rage prompts, token spend, abandoned side projects, uptime streaks. Claimed ${PROJECT.name} cards only.`;

  const head = html`<meta name="description" content="${desc}">
<link rel="canonical" href="${origin}/?year=${year}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="${PROJECT.name}">
<meta property="og:title" content="${title}">
<meta property="og:description" content="${desc}">
<meta property="og:url" content="${origin}/?year=${year}">
<meta property="og:image" content="${origin}/default-og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image">`;

  const yearForm = html`<form class="yearform" method="get" action="/">
  <label for="year">Year</label>
  <select id="year" name="year">${yearOpts.map((y) => html`<option value="${y}"${y === year ? raw(" selected") : ""}>${y}</option>`)}</select>
  <noscript><button class="noscript-go" type="submit">Go</button></noscript>
</form>`;

  let strip = html``;
  if (total > 0) {
    const top = dist[0];
    const ta = ARCHETYPE_BY_TITLE.get(top.title);
    const pct = Math.round((top.n / total) * 100);
    const ordered = ARCHETYPES.map((a) => ({ a, n: dist.find((d) => d.title === a.title)?.n ?? 0 })).filter((x) => x.n > 0);
    strip = html`<section class="strip" aria-labelledby="strip-h">
  <p class="kicker">The ${year} census &middot; ${total.toLocaleString("en-US")} dev${total === 1 ? "" : "s"}</p>
  <h2 id="strip-h" class="strip-h"><b>${pct}%</b> of devs are ${ta?.short ?? ""} <span aria-hidden="true">${ta?.emoji ?? ""}</span></h2>
  <div class="stack" role="img" aria-label="${ordered.map((x) => `${x.a.short}: ${Math.round((x.n / total) * 100)}%`).join(", ")}">
    ${ordered.map((x) => html`<span style="width:${((x.n / total) * 100).toFixed(2)}%;background:${x.a.color}" title="${x.a.short}"></span>`)}
  </div>
  <ul class="legend">${ordered.map(
    (x) => html`<li><i style="background:${x.a.color}"></i>${x.a.emoji} ${x.a.short} <b>${Math.round((x.n / total) * 100)}%</b></li>`
  )}</ul>
</section>`;
  }

  const tabs = html`<div class="tabs" role="tablist" aria-label="Leaderboard category">${CATEGORIES.map(
    (c, i) =>
      html`<a class="tab" role="tab" id="tab-${c.id}" href="#${c.id}" data-cat="${c.id}" aria-controls="panel-${c.id}" aria-selected="${i === 0}" tabindex="${i === 0 ? 0 : -1}"><span aria-hidden="true">${c.emoji}</span> ${c.label}</a>`
  )}</div>`;

  const panels = CATEGORIES.map((c, i) => {
    const rows = boards[c.id] ?? [];
    const fmt = FMT[/** @type {keyof typeof FMT} */ (c.format)];
    const list = rows.length
      ? html`<ol class="board">${rows.map((r, idx) => {
          const a = ARCHETYPE_BY_TITLE.get(r.archetype_title);
          const av = avatarSrc(r.gh_avatar, 88);
          return html`<li><a class="row${idx < 3 ? ` top${idx + 1}` : ""}" href="/c/${r.id}">
  <span class="rank">${idx === 0 ? "👑" : idx + 1}</span>
  ${av ? html`<img class="av" src="${av}" alt="" width="44" height="44" loading="lazy">` : html`<span class="av ph" aria-hidden="true" style="background:${a?.color ?? "#a3ff12"}">${(r.gh_login[0] ?? "?").toUpperCase()}</span>`}
  <span class="who"><b>@${r.gh_login}</b><span>${a?.emoji ?? ""} ${a?.short ?? ""}</span></span>
  <span class="val"><b>${fmt(r.v)}</b><span>${c.unit}</span></span>
</a></li>`;
        })}</ol>`
      : html`<div class="empty"><span class="big" aria-hidden="true">${c.emoji}</span>No claimed ${year} cards with ${c.label.toLowerCase()} yet.<br>Run ${PROJECT.name}, hit share, claim with GitHub. Be first.</div>`;
    return html`<section class="panel" role="tabpanel" id="panel-${c.id}" aria-labelledby="tab-${c.id}"${i === 0 ? "" : raw(" hidden")}>${list}</section>`;
  });

  const body = html`${topbar(yearForm)}
<main id="main" class="wrap">
  <div class="getstrip">
    <span class="gs-lead">Get yours<span class="gs-x"> in 10s, 100% local</span>:</span>
    <span class="gs-cmd"><code id="strip-cmd">${PROJECT.installCmd}</code><button type="button" class="copy" data-copy="#strip-cmd" aria-label="Copy install command">Copy</button></span>
    <a class="gs-demo" href="/demo/">demo &rarr;</a>
  </div>
  <section class="hero">
    <p class="kicker">Developer year in review &middot; ${year}</p>
    <h1 class="display">Who had the most <em>chaotic</em> ${year}?</h1>
    <p class="muted">Rage prompts, token burn, abandoned side projects and uptime streaks. Only cards claimed with GitHub, one per dev.</p>
  </section>
  ${strip}
  ${tabs}
  ${panels}
  ${ctaBlock()}
  <p class="foot">Stats are computed locally by the ${PROJECT.name} CLI and self-reported. For fun, not for HR.</p>
</main>`;

  return page({ title, nonce, head, body });
}

/**
 * Simple centered message page (errors, "not configured", etc.).
 * @param {{ nonce: string, emoji: string, title: string, text: string, linkHref?: string, linkText?: string }} p
 */
export function messagePage(p) {
  const body = html`${topbar(html`<a class="pill-link" href="/">Leaderboard &rarr;</a>`)}
<main id="main" class="wrap"><div class="msg">
  <div class="big" aria-hidden="true">${p.emoji}</div>
  <h1>${p.title}</h1>
  <p class="muted">${p.text}</p>
  ${p.linkHref ? html`<p><a class="btn primary" href="${p.linkHref}">${p.linkText ?? "Continue"}</a></p>` : ""}
</div></main>`;
  return page({ title: `${p.title} · ${PROJECT.name}`, nonce: p.nonce, head: html`<meta name="robots" content="noindex">`, body });
}

/**
 * "Put this card on the board as @login?" Shown after GitHub sign-in; nothing is claimed until
 * the form is POSTed with the CSRF token (see claim.js).
 * @param {{ nonce: string, row: CardRow, card: Card, gh: { login: string, avatar: string },
 *   csrf: string, replaces: { id: string, archetype_title: string } | null }} p
 */
export function confirmClaimPage({ nonce, row, card, gh, csrf, replaces }) {
  const avatar = avatarSrc(gh.avatar, 96);
  const prev = replaces ? ARCHETYPE_BY_TITLE.get(replaces.archetype_title) : null;
  const body = html`${topbar(html`<a class="pill-link" href="/">Leaderboard &rarr;</a>`)}
<main id="main" class="wrap"><div class="msg confirm">
  <p class="kicker">One more step</p>
  <h1>Put this card on the ${card.year} board as @${gh.login}?</h1>
  <div class="cf-card">
    <div class="cf-who">${avatar ? html`<img src="${avatar}" alt="" width="48" height="48">` : html`<span class="av ph" aria-hidden="true">${(gh.login[0] ?? "?").toUpperCase()}</span>`}<b>@${gh.login}</b></div>
    <div class="cf-arch"><span class="cf-emoji" aria-hidden="true">${card.archetype_emoji}</span><span>${card.archetype_title}</span></div>
    <div class="cf-score"><b>${card.chaos_score}</b><span>Chaos score /100</span></div>
    <a class="cf-link" href="/c/${row.id}" target="_blank" rel="noopener">View the full card &#8599;</a>
  </div>
  ${
    replaces
      ? html`<p class="muted cf-note">This replaces your current ${card.year} card on the board (<a href="/c/${replaces.id}">${prev?.emoji ?? ""} ${prev ? replaces.archetype_title : "card"}</a>). That one stays shareable but leaves the board.</p>`
      : ""
  }
  <p class="muted cf-note">Your GitHub username and avatar will be shown publicly next to this card. Not your card, or not you? Cancel.</p>
  <form class="cf-actions" method="post" action="/auth/github/confirm">
    <input type="hidden" name="csrf" value="${csrf}">
    <button class="btn primary" type="submit">Yes, put it on the board</button>
    <a class="btn" href="/auth/github/cancel">Cancel</a>
  </form>
</div></main>`;
  return page({ title: `Confirm · ${PROJECT.name}`, nonce, head: html`<meta name="robots" content="noindex">`, body });
}
