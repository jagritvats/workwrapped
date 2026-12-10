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
 * The six archetypes (titles must match src/archetype.rs exactly).
 * `emoji` is the fallback when the client sends none / an invalid one; `short` is for the
 * distribution strip; `color` paints the mix bars.
 */
export const ARCHETYPES = [
  { title: "The 2 AM Vibe-Architect", short: "2 AM Vibe-Architects", emoji: "🌙", color: "#8b5cf6" },
  { title: "The Polite-Turned-Ferocious Prompt Commander", short: "Prompt Commanders", emoji: "🤬", color: "#fb7185" },
  { title: "The Serial Weekend Founder", short: "Serial Weekend Founders", emoji: "🚀", color: "#a3ff12" },
  { title: "The Corporate Phantom", short: "Corporate Phantoms", emoji: "👻", color: "#38bdf8" },
  { title: "The Meeting Survivor & Tab Hoarder", short: "Meeting Survivors", emoji: "📅", color: "#fbbf24" },
  { title: "The Silicon Taskmaster", short: "Silicon Taskmasters", emoji: "🔋", color: "#10b981" },
];
export const ARCHETYPE_BY_TITLE = new Map(ARCHETYPES.map((a) => [a.title, a]));

/**
 * Copy of SHARE_METRIC_KEYS from src/model.rs, with a sane upper cap per key.
 * Values outside [0, cap] or non-finite are dropped.
 */
export const METRIC_CAPS = {
  prompts: 10_000_000,
  rage_prompts: 10_000_000,
  polite_prompts: 10_000_000,
  sycophancy: 10_000_000,
  spend_usd: 10_000_000,
  tokens: 1e13,
  commits: 10_000_000,
  agent_commit_pct: 100,
  late_night_commits: 10_000_000,
  abandoned_startups: 100_000,
  dead_artifact_gb: 1_000_000,
  stashes: 1_000_000,
  uptime_days: 366,
  crashes: 1_000_000,
  late_night_visits: 10_000_000,
  meeting_hours: 8_784,
};
export const SHARE_METRIC_KEYS = Object.keys(METRIC_CAPS);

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
