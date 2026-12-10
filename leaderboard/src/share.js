// @ts-check
// Social share intents + the server-side caption for a card page.
//
// The intent builders are pure and mirror the `ww:intents` block in the deck
// (src/assets/story_template.html); test/unit/share.test.js evaluates that block and checks both
// produce byte-identical URLs, so keep them in sync.

import { PROJECT } from "./config.js";

/** @typedef {import("./validate.js").Card} Card */

const enc = encodeURIComponent;

/** X (Twitter) compose intent. @param {string} text @param {string} url */
export function xIntent(text, url) {
  return "https://x.com/intent/post?text=" + enc(text || "") + (url ? "&url=" + enc(url) : "");
}

/** LinkedIn ignores any text param: the caption has to go via the clipboard. @param {string} url */
export function linkedinIntent(url) {
  return "https://www.linkedin.com/sharing/share-offsite/?url=" + enc(url || "");
}

/** WhatsApp has no url field: the link rides at the end of the text. @param {string} text @param {string} url */
export function whatsappIntent(text, url) {
  return "https://wa.me/?text=" + enc([text, url].filter(Boolean).join("\n\n"));
}

/** @param {"x" | "linkedin" | "whatsapp"} target @param {string} text @param {string} url */
export function buildIntent(target, text, url) {
  if (target === "x") return xIntent(text, url);
  if (target === "linkedin") return linkedinIntent(url);
  if (target === "whatsapp") return whatsappIntent(text, url);
  return "";
}

/**
 * Caption for a stored card: archetype + emoji, the server-generated headline (`hook`, built
 * from whitelisted numbers in validate.js), the hashtag and the install command. The card link
 * itself is passed separately to each intent.
 * @param {Pick<Card, "archetype_title" | "archetype_emoji" | "hook" | "year">} card
 */
export function cardCaption(card) {
  const head = `I'm ${card.archetype_title} ${card.archetype_emoji}`.trim() + ` of ${card.year}.`;
  const hook = String(card.hook || "").trim();
  return [head, hook, `#${PROJECT.name} · wrap yours: ${PROJECT.installCmd}`].filter(Boolean).join("\n");
}

/** Inline SVG glyphs (no external assets; the deck carries the same set). */
const svg = (/** @type {string} */ body, fill = true) =>
  `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false" ${fill ? 'fill="currentColor"' : 'fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'}>${body}</svg>`;
export const ICONS = {
  x: svg('<path d="M17.8 3h3.1l-6.8 7.8L22 21h-6.2l-4.9-6.4L5.3 21H2.2l7.3-8.3L2 3h6.4l4.4 5.8zm-1.1 16.2h1.7L7.4 4.7H5.6z"/>'),
  linkedin: svg('<path d="M5 3.3a2.2 2.2 0 110 4.4 2.2 2.2 0 010-4.4zM3.1 9.2h3.8V21H3.1zM9.4 9.2H13v1.6h.1c.5-.9 1.7-1.9 3.6-1.9 3.8 0 4.5 2.5 4.5 5.8V21h-3.8v-5.6c0-1.3 0-3-1.9-3s-2.2 1.5-2.2 3V21H9.4z"/>'),
  whatsapp: svg(
    '<path d="M12 2.2a9.8 9.8 0 00-8.4 14.9L2.2 21.8l4.8-1.3A9.8 9.8 0 1012 2.2zm0 1.8a8 8 0 11-4.2 14.8l-.3-.2-2.8.8.8-2.7-.2-.3A8 8 0 0112 4z"/><path d="M8.9 7.4c.2-.4.4-.4.6-.4h.5c.2 0 .4 0 .6.5l.8 1.9c.1.2.1.4 0 .6l-.5.7c-.1.2-.2.3 0 .6.6 1 1.4 1.8 2.5 2.4.3.1.4.1.6-.1l.7-.8c.2-.2.3-.2.6-.1l1.8.9c.3.1.4.2.4.4 0 .5-.1 1.2-.6 1.6-.6.5-1.4.7-2.2.5-1.5-.4-3-1.3-4.2-2.6-1-1.1-1.8-2.3-2-3.6-.1-.9.1-1.6.4-2.1z"/>'
  ),
  instagram: svg('<rect x="3" y="3" width="18" height="18" rx="5.2"/><circle cx="12" cy="12" r="4.1"/><circle cx="17.4" cy="6.6" r="1.1" fill="currentColor" stroke="none"/>', false),
  copy: svg('<path d="M10 13.5a4.5 4.5 0 006.4.4l3-3a4.5 4.5 0 00-6.4-6.4l-1.6 1.6"/><path d="M14 10.5a4.5 4.5 0 00-6.4-.4l-3 3a4.5 4.5 0 006.4 6.4l1.6-1.6"/>', false),
  more: svg('<circle cx="5.5" cy="12" r="1.9"/><circle cx="12" cy="12" r="1.9"/><circle cx="18.5" cy="12" r="1.9"/>'),
};
