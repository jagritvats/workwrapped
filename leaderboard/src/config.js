// @ts-check
// Single place for links, the share contract constants, and leaderboard categories.

/** Where the CTA points people. Keep in sync with src/links.rs in the CLI. */
export const PROJECT = {
  name: "WorkWrapped",
  repoUrl: "https://github.com/jagritvats/workwrapped",
  installCmd: "npx workwrapped",
};

export const SCHEMA_VERSION = 1;
export const MIN_YEAR = 2020;
export const MAX_YEAR = 2100;

/** Request body cap: ~400 KB PNG as base64 (~534 KB) + JSON card. */
export const MAX_BODY_BYTES = 600 * 1024;
export const MAX_PNG_BYTES = 400 * 1024;
export const OG_WIDTH = 1200;
export const OG_HEIGHT = 630;

/**
 * The six archetypes: mirror of ARCHETYPES (title, emoji) in src/model.rs, compared by a unit test. The emoji is always this canonical one: the client's is ignored.
 * `short` is for the "Who's who" block on the home page; `color` paints the bars.
 */
export const ARCHETYPES = [
  { title: "The 2 AM Vibe-Architect", short: "2 AM Vibe-Architects", emoji: "🌙", color: "#8b5cf6" },
  { title: "The Polite-Turned-Ferocious Prompt Commander", short: "Prompt Commanders", emoji: "🫡", color: "#fb7185" },
  { title: "The Serial Weekend Founder", short: "Serial Weekend Founders", emoji: "🪦", color: "#a3ff12" },
  { title: "The Corporate Phantom", short: "Corporate Phantoms", emoji: "👻", color: "#38bdf8" },
  { title: "The Meeting Survivor & Tab Hoarder", short: "Meeting Survivors", emoji: "📅", color: "#fbbf24" },
  { title: "The Silicon Taskmaster", short: "Silicon Taskmasters", emoji: "🔋", color: "#10b981" },
];
export const ARCHETYPE_BY_TITLE = new Map(ARCHETYPES.map((a) => [a.title, a]));

/**
 * Mirror of SHARE_METRIC_KEYS in src/model.rs (same order; a unit test compares them).
 * The client sends only `key` + `value`: its `label`/`display` strings are ignored and the
 * server renders both from this table. `cap` bounds the value (outside [0, cap] -> dropped).
 * `fmt` picks the formatter in validate.js; `one`/`many` are the count nouns.
 * @type {Record<string, { cap: number, label: string, fmt: "count" | "usd" | "compact" | "pct" | "gb" | "days", one?: string, many?: string }>}
 */
export const METRICS = {
  prompts: { cap: 10_000_000, label: "Prompts sent", fmt: "count", one: "prompt", many: "prompts" },
  rage_prompts: { cap: 10_000_000, label: "Rage prompts", fmt: "count", one: "prompt", many: "prompts" },
  polite_prompts: { cap: 10_000_000, label: "Polite prompts", fmt: "count", one: "prompt", many: "prompts" },
  sycophancy: { cap: 10_000_000, label: "Agent apologies", fmt: "count", one: "apology", many: "apologies" },
  spend_usd: { cap: 10_000_000, label: "Est. token spend", fmt: "usd" },
  tokens: { cap: 1e13, label: "Tokens", fmt: "compact", one: "token", many: "tokens" },
  commits: { cap: 10_000_000, label: "Commits", fmt: "count", one: "commit", many: "commits" },
  agent_commit_pct: { cap: 100, label: "Agent co-written commits", fmt: "pct" },
  late_night_commits: { cap: 10_000_000, label: "Commits after midnight", fmt: "count", one: "commit", many: "commits" },
  abandoned_startups: { cap: 100_000, label: "Abandoned side projects", fmt: "count", one: "project", many: "projects" },
  dead_artifact_gb: { cap: 1_000_000, label: "Dead build artifacts", fmt: "gb" },
  stashes: { cap: 1_000_000, label: "Git stashes", fmt: "count", one: "stash", many: "stashes" },
  uptime_days: { cap: 366, label: "Longest uptime", fmt: "days" },
  crashes: { cap: 1_000_000, label: "Crashes survived", fmt: "count", one: "crash", many: "crashes" },
  late_night_visits: { cap: 10_000_000, label: "Late-night page loads", fmt: "count", one: "visit", many: "visits" },
};
export const SHARE_METRIC_KEYS = Object.keys(METRICS);

/**
 * Mirror of BADGE_TITLES in src/model.rs (exact titles; a unit test compares them). `icon` is
 * the canonical emoji from build_badges in src/archetype.rs. Anything else is dropped (job,
 * shopping and calendar badges are deliberately absent: they stay in the local deck).
 */
export const BADGES = [
  { title: "AI Couple's Counseling", icon: "🤖" },
  { title: "Prompt Machine", icon: "🤖" },
  { title: "Pair Programming Pro", icon: "🤝" },
  { title: "Graveyard Curator", icon: "🪦" },
  { title: "Commit Archeologist", icon: "🪦" },
  { title: "Live Dangerously", icon: "🔥" },
  { title: "Silicon Endurance", icon: "🔋" },
  { title: "Goldfish Search Memory", icon: "🧠" },
  { title: "Docs Spelunker", icon: "📚" },
  { title: "Digital Packrat", icon: "📸" },
  { title: "Nocturnal Committer", icon: "🦉" },
  { title: "Local Legend", icon: "🏠" },
];
export const BADGE_BY_TITLE = new Map(BADGES.map((b) => [b.title, b]));

/**
 * Mirror of TIER_NAMES in src/model.rs: every (metric, tier, emoji) triple the CLI can award. A tier not in this list is dropped; the client's emoji is ignored.
 */
export const TIERS = [
  { metric: "Rage", tier: "Zen", emoji: "🧘" },
  { metric: "Rage", tier: "Testy", emoji: "😤" },
  { metric: "Rage", tier: "Feral", emoji: "🐺" },
  { metric: "Rage", tier: "Unhinged", emoji: "🌋" },
  { metric: "Politeness", tier: "Drill Sergeant", emoji: "🪖" },
  { metric: "Politeness", tier: "Straight Shooter", emoji: "🎯" },
  { metric: "Politeness", tier: "Professional", emoji: "💼" },
  { metric: "Politeness", tier: "Courteous", emoji: "🎩" },
  { metric: "Politeness", tier: "Saint", emoji: "😇" },
  { metric: "Spend", tier: "Free Tier", emoji: "🆓" },
  { metric: "Spend", tier: "Hobbyist", emoji: "☕" },
  { metric: "Spend", tier: "Power User", emoji: "⚡" },
  { metric: "Spend", tier: "Whale", emoji: "🐋" },
  { metric: "Spend", tier: "Kraken", emoji: "🦑" },
  { metric: "Night Owl", tier: "Early Bird", emoji: "🐦" },
  { metric: "Night Owl", tier: "Night Shift", emoji: "🌙" },
  { metric: "Night Owl", tier: "Night Owl", emoji: "🦉" },
  { metric: "Night Owl", tier: "Vampire", emoji: "🧛" },
  { metric: "Graveyard", tier: "Finisher", emoji: "✅" },
  { metric: "Graveyard", tier: "Tinkerer", emoji: "🔧" },
  { metric: "Graveyard", tier: "Serial Starter", emoji: "🚀" },
  { metric: "Graveyard", tier: "Graveyard Keeper", emoji: "🪦" },
  { metric: "Graveyard", tier: "Necromancer", emoji: "💀" },
  { metric: "Uptime", tier: "Well Rested", emoji: "😴" },
  { metric: "Uptime", tier: "Light Sleeper", emoji: "💡" },
  { metric: "Uptime", tier: "Marathoner", emoji: "🏃" },
  { metric: "Uptime", tier: "Iron Laptop", emoji: "🔋" },
  { metric: "Uptime", tier: "Undead", emoji: "🧟" },
];
/** @param {string} metric @param {string} tier */
export const tierKey = (metric, tier) => `${metric}\u0000${tier}`;
export const TIER_BY_KEY = new Map(TIERS.map((t) => [tierKey(t.metric, t.tier), t]));

/** Mirror of KNOWN_AGENTS in src/model.rs (canonical spelling; matched case-insensitively). */
export const KNOWN_AGENTS = [
  "Claude Code",
  "Codex CLI",
  "Codex",
  "OpenCode",
  "Gemini CLI",
  "Antigravity",
  "Aider",
  "Cline",
  "Roo Code",
  "Cursor",
  "GitHub Copilot",
  "Copilot",
  "Windsurf",
  "Amp",
  "Goose",
  "Continue",
  "Kiro",
  "Qwen Code",
  "Crush",
  "Zed",
  "Devin",
  "Jules",
];
export const AGENT_BY_LOWER = new Map(KNOWN_AGENTS.map((a) => [a.toLowerCase(), a]));

/**
 * Leaderboard tabs. `column` is a denormalized column on `cards`; `source` is where it comes
 * from in the payload. `format` renders the value server-side (client display strings are
 * never shown on the public board).
 */
export const CATEGORIES = [
  { id: "chaos", column: "chaos_score", source: "chaos_score", label: "Chaos score", emoji: "🌀", unit: "/100", format: "int" },
  { id: "rage", column: "rage_prompts", source: "rage_prompts", label: "Rage prompts", emoji: "🤬", unit: "angry prompts", format: "int" },
  { id: "spend", column: "spend_usd", source: "spend_usd", label: "Est. spend", emoji: "💸", unit: "on tokens", format: "usd" },
  { id: "graveyard", column: "abandoned_startups", source: "abandoned_startups", label: "Abandoned side projects", emoji: "🪦", unit: "projects", format: "int" },
  { id: "uptime", column: "uptime_days", source: "uptime_days", label: "Uptime days", emoji: "🔋", unit: "days no reboot", format: "dec1" },
  { id: "agentpct", column: "agent_commit_pct", source: "agent_commit_pct", label: "Agent-commit %", emoji: "🤖", unit: "of commits", format: "pct" },
  { id: "latenight", column: "late_night_commits", source: "late_night_commits", label: "Late-night commits", emoji: "🌙", unit: "after midnight", format: "int" },
];

/** Max entries per leaderboard tab. */
export const BOARD_LIMIT = 50;

export const GITHUB_AVATAR_PREFIX = "https://avatars.githubusercontent.com/";
