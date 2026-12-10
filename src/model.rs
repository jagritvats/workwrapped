use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

/// Scan configuration shared across all 4 parallel collectors.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    /// Target wrapped year (default: the current local year).
    pub year: i32,
    /// Optional override for user home directory.
    pub home_dir: Option<PathBuf>,
    /// Root directories to scan for local git repositories (Act III).
    pub dev_roots: Vec<PathBuf>,
    /// Optional explicit `.ics` calendar files or directories to scan (Act IV).
    pub ics_paths: Vec<PathBuf>,
    /// Optional explicit browser profile directories or SQLite DB files (Act I & IV).
    pub browser_paths: Vec<PathBuf>,
    /// Optional explicit Downloads / Desktop directories (Act I).
    pub downloads_dir: Option<PathBuf>,
    pub desktop_dir: Option<PathBuf>,
    /// Optional explicit agent log directories (Act II).
    pub claude_dir: Option<PathBuf>,
    pub codex_dir: Option<PathBuf>,
    pub opencode_dir: Option<PathBuf>,
    pub gemini_dir: Option<PathBuf>,
    /// Optional explicit shell history file paths (Act III).
    pub shell_history_paths: Vec<PathBuf>,
    /// Which acts to enable (defaults to all 4).
    pub enabled_acts: EnabledActs,
    /// If true, emit anonymized/redacted identifiers in JSON/HTML/summary.
    pub redact: bool,
    /// Maximum number of agent transcript files to scan per provider.
    pub max_agent_sessions: usize,
    /// Maximum directory depth when discovering local git repos.
    pub max_repo_depth: usize,
    /// Quick mode (no-flag run): auto-discover sources and favor speed over completeness.
    pub quick: bool,
    /// Hard wall-clock deadline for the whole scan. Collectors must check
    /// `out_of_time()` inside long loops and return partial results when it passes.
    pub deadline: Option<Instant>,
    /// Optional user-supplied cover hook template (see `FinaleSummary::hook_template`).
    pub hook_template: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EnabledActs {
    pub laptop: bool,
    pub agents: bool,
    pub graveyard: bool,
    pub torture: bool,
}

impl Default for EnabledActs {
    fn default() -> Self {
        Self {
            laptop: true,
            agents: true,
            graveyard: true,
            torture: true,
        }
    }
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            year: current_year(),
            home_dir: None,
            dev_roots: Vec::new(),
            ics_paths: Vec::new(),
            browser_paths: Vec::new(),
            downloads_dir: None,
            desktop_dir: None,
            claude_dir: None,
            codex_dir: None,
            opencode_dir: None,
            gemini_dir: None,
            shell_history_paths: Vec::new(),
            enabled_acts: EnabledActs::default(),
            redact: false,
            max_agent_sessions: 4000,
            max_repo_depth: 3,
            quick: false,
            deadline: None,
            hook_template: None,
        }
    }
}

impl ScanConfig {
    /// True once the scan deadline (if any) has passed. Cheap: call it inside loops.
    pub fn out_of_time(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    /// Time left before the deadline (None = unlimited).
    pub fn time_left(&self) -> Option<std::time::Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    pub fn resolved_home(&self) -> Option<PathBuf> {
        self.home_dir.clone().or_else(default_home_dir)
    }
}

/// The current calendar year in local time (the default wrapped year).
pub fn current_year() -> i32 {
    use chrono::Datelike;
    chrono::Local::now().year()
}

pub fn default_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Complete top-level WorkWrapped report combining all 4 Acts + Finale.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WrappedReport {
    pub version: String,
    pub year: i32,
    pub generated_at: DateTime<Utc>,
    pub is_demo: bool,
    pub redacted: bool,
    pub host_os: String,
    pub host_name: String,
    pub scan_duration_ms: u64,
    pub act_timings_ms: ActTimingsMs,
    pub act1_laptop: LaptopAct,
    pub act2_agents: AgentTherapyAct,
    pub act3_graveyard: DevGraveyardAct,
    pub act4_torture: TortureAndCalendarAct,
    pub finale: FinaleSummary,
    /// True when produced by the no-flag quick scan (time-boxed, auto-discovered sources).
    #[serde(default)]
    pub quick_mode: bool,
    /// Acts that hit the deadline and returned partial data (e.g. ["agents"]).
    #[serde(default)]
    pub partial_acts: Vec<String>,
    /// Share-safe, PII-free payload: the ONLY thing ever sent to the leaderboard.
    #[serde(default)]
    pub share: SharePayload,
    /// Where exports/captions point people (repo, install command, leaderboard).
    #[serde(default)]
    pub links: ShareLinks,
}

// ============================================================================
// SHARING CONTRACT (story deck <-> leaderboard web app)
// ============================================================================

/// PII-free summary card. No hostnames, paths, repo/file/domain names, queries,
/// meeting titles or free text written by the user: only numbers, fixed labels,
/// archetype info and the generated hook text (which is built only from numbers).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SharePayload {
    /// Schema version for the leaderboard API. Currently 1.
    pub schema: u32,
    pub year: i32,
    pub archetype_title: String,
    pub archetype_emoji: String,
    pub archetype_mix: Vec<ArchetypeShare>,
    pub chaos_score: u8,
    pub caffeine_index: u8,
    /// Rendered cover hook text. Always a BUILT-IN template rendered with numbers /
    /// fixed words; a user `--hook` template never reaches it (local display only).
    pub hook: String,
    /// Leaderboard metrics, fixed keys (see `SHARE_METRIC_KEYS`).
    pub metrics: Vec<ShareMetric>,
    pub tiers: Vec<TierLabel>,
    pub badges: Vec<String>,
    /// Which agents were detected (product names only, e.g. "Claude Code").
    pub agents: Vec<String>,
}

/// Fixed metric keys the leaderboard accepts (anything else is dropped server-side).
pub const SHARE_METRIC_KEYS: &[&str] = &[
    "prompts",
    "rage_prompts",
    "polite_prompts",
    "sycophancy",
    "spend_usd",
    "tokens",
    "commits",
    "agent_commit_pct",
    "late_night_commits",
    "abandoned_startups",
    "dead_artifact_gb",
    "stashes",
    "uptime_days",
    "crashes",
    "late_night_visits",
];

// The lists below are the complete share-side vocabulary. The leaderboard mirrors them
// verbatim (one literal per line, parsed by a leaderboard unit test): keep that layout.

/// Badge titles `SharePayload::badges` may carry. Job-hunting, shopping and calendar
/// badges are deliberately absent: they stay in the local deck only.
pub const BADGE_TITLES: &[&str] = &[
    "AI Couple's Counseling",
    "Prompt Machine",
    "Pair Programming Pro",
    "Graveyard Curator",
    "Commit Archeologist",
    "Live Dangerously",
    "Silicon Endurance",
    "Goldfish Search Memory",
    "Docs Spelunker",
    "Digital Packrat",
    "Nocturnal Committer",
    "Local Legend",
];

/// Canonical agent product names `SharePayload::agents` may carry.
pub const KNOWN_AGENTS: &[&str] = &[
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

/// Every (metric, tier, emoji) triple `SharePayload::tiers` may carry.
pub const TIER_NAMES: &[(&str, &str, &str)] = &[
    ("Rage", "Zen", "🧘"),
    ("Rage", "Testy", "😤"),
    ("Rage", "Feral", "🐺"),
    ("Rage", "Unhinged", "🌋"),
    ("Politeness", "Drill Sergeant", "🪖"),
    ("Politeness", "Straight Shooter", "🎯"),
    ("Politeness", "Professional", "💼"),
    ("Politeness", "Courteous", "🎩"),
    ("Politeness", "Saint", "😇"),
    ("Spend", "Free Tier", "🆓"),
    ("Spend", "Hobbyist", "☕"),
    ("Spend", "Power User", "⚡"),
    ("Spend", "Whale", "🐋"),
    ("Spend", "Kraken", "🦑"),
    ("Night Owl", "Early Bird", "🐦"),
    ("Night Owl", "Night Shift", "🌙"),
    ("Night Owl", "Night Owl", "🦉"),
    ("Night Owl", "Vampire", "🧛"),
    ("Graveyard", "Finisher", "✅"),
    ("Graveyard", "Tinkerer", "🔧"),
    ("Graveyard", "Serial Starter", "🚀"),
    ("Graveyard", "Graveyard Keeper", "🪦"),
    ("Graveyard", "Necromancer", "💀"),
    ("Uptime", "Well Rested", "😴"),
    ("Uptime", "Light Sleeper", "💡"),
    ("Uptime", "Marathoner", "🏃"),
    ("Uptime", "Iron Laptop", "🔋"),
    ("Uptime", "Undead", "🧟"),
];

/// Every (archetype title, emoji) pair `SharePayload::archetype_*` may carry.
pub const ARCHETYPES: &[(&str, &str)] = &[
    ("The 2 AM Vibe-Architect", "🌙"),
    ("The Polite-Turned-Ferocious Prompt Commander", "🫡"),
    ("The Serial Weekend Founder", "🪦"),
    ("The Corporate Phantom", "👻"),
    ("The Meeting Survivor & Tab Hoarder", "📅"),
    ("The Silicon Taskmaster", "🔋"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ShareMetric {
    /// One of `SHARE_METRIC_KEYS`.
    pub key: String,
    pub label: String,
    pub value: f64,
    /// Pre-formatted display string ("7,676", "$8,360", "10.8 GB").
    pub display: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ShareLinks {
    pub repo_url: String,
    pub install_cmd: String,
    /// Base URL of the leaderboard web app; empty = not configured (hide share button).
    pub leaderboard_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ArchetypeShare {
    pub title: String,
    pub emoji: String,
    /// 0..=100, all entries sum to ~100.
    pub pct: f64,
}

/// Named tier for a metric ("Rage tier: Feral") — identity beats raw counts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TierLabel {
    pub metric: String,
    pub tier: String,
    pub emoji: String,
}

/// One "one-big-number" story beat, ranked by how striking it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoryHook {
    pub id: String,
    /// "act1".."act4" or "finale".
    pub act: String,
    /// Line before the reveal: "This year you sent your coding agents…"
    pub setup: String,
    /// Big number as displayed ("7,676").
    pub value: String,
    /// Raw numeric value for count-up animation.
    pub value_num: f64,
    /// Text under the number: "prompts. 2,188 of them were angry."
    pub punchline: String,
    /// Relatable comparison: "≈ 21 a day, weekends included."
    pub comparison: String,
    /// 0..=100 how share-worthy; hooks are sorted desc.
    pub score: f64,
    /// True if the beat mentions anything sensitive (job hunting, meetings):
    /// the deck hides it when share-safe mode is on.
    pub sensitive: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActTimingsMs {
    pub laptop_ms: u64,
    pub agents_ms: u64,
    pub graveyard_ms: u64,
    pub torture_ms: u64,
}

// ============================================================================
// ACT I: LAPTOP & BROWSER FORENSICS ("If your work computer gave a recap...")
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaptopAct {
    pub available: bool,
    pub browsers_scanned: Vec<String>,
    pub total_visits: u64,
    pub unique_domains: u64,
    /// Visits to job boards (LinkedIn Jobs, Ashby, Greenhouse, Lever, Blind, Levels.fyi) during Mon-Fri 09:00-17:59.
    pub work_hour_job_hunting_visits: u64,
    pub top_job_sites: Vec<NamedCount>,
    /// Visits to shopping/delivery sites during Mon-Fri 09:00-17:59.
    pub work_hour_shopping_visits: u64,
    pub top_shopping_sites: Vec<NamedCount>,
    /// Top overall domains visited.
    pub top_domains: Vec<NamedCount>,
    /// Bookmarks created in target year that were never visited again (or 0 visits in history).
    pub bookmarks_added_in_year: u64,
    pub bookmarks_never_opened: u64,
    pub bookmark_graveyard_samples: Vec<String>,
    /// Downloads & Desktop archaeology.
    pub downloads_total_files: u64,
    pub downloads_total_bytes: u64,
    pub screenshot_count: u64,
    pub screenshot_bytes: u64,
    pub installer_hoard_count: u64,
    pub installer_hoard_bytes: u64,
    /// Filenames like `Resume_FINAL_v2 (3).pdf` or duplicate stems.
    pub final_v2_shame_files: Vec<ShameFile>,
    /// Activity hour-of-day distribution (0..23) across browser/file timestamps.
    pub hourly_activity: Vec<u64>,
    pub peak_hour: u8,
    pub late_night_visits: u64,
    pub friday_afternoon_ratio: f64,
    pub roast_line: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedCount {
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShameFile {
    pub name: String,
    pub copies_or_version: u32,
    pub size_bytes: u64,
}

// ============================================================================
// ACT II: AGENT THERAPY (Coding Agent Relationship Forensics)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentTherapyAct {
    pub available: bool,
    pub agents_detected: Vec<String>,
    pub sessions_scanned: u64,
    pub total_user_prompts: u64,
    pub total_assistant_turns: u64,
    pub total_tokens_reported: u64,
    pub estimated_spend_usd: f64,
    /// Politeness decay curve by quarter [Q1, Q2, Q3, Q4].
    pub politeness_by_quarter: Vec<QuarterPoliteness>,
    pub polite_prompts: u64,
    pub rage_prompts: u64,
    pub all_caps_prompts: u64,
    /// Exact month label (e.g., "May 2026") where politeness dropped sharpest or fell below rage.
    pub month_politeness_died: Option<String>,
    /// How many times the agent said "You're absolutely right", "I apologize", "Good catch", etc.
    pub sycophancy_count: u64,
    pub top_apology_phrase: String,
    /// Longest streak of identical failing tool calls / commands.
    pub longest_retry_loop: Option<RetryLoopRecord>,
    /// Zombie MCP servers configured with 0 observed calls across scanned sessions.
    pub zombie_mcp_servers: Vec<ZombieMcpItem>,
    pub zombie_mcp_estimated_tokens: u64,
    pub zombie_mcp_estimated_usd: f64,
    /// Files edited the most times by agents ("It's complicated").
    pub most_fought_over_files: Vec<NamedCount>,
    /// Human prompt chars vs agent output chars.
    pub human_prompt_chars: u64,
    pub agent_output_chars: u64,
    pub top_tools: Vec<NamedCount>,
    pub roast_line: String,
    pub notes: Vec<String>,
    /// Politeness per calendar month (12 entries, Jan..Dec; prompts = 0 if no data).
    #[serde(default)]
    pub politeness_by_month: Vec<MonthPoliteness>,
    /// True when sessions were sampled across the year rather than read exhaustively.
    #[serde(default)]
    pub sampled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MonthPoliteness {
    /// "Jan".."Dec".
    pub month: String,
    pub prompts: u64,
    pub polite_rate_pct: f64,
    pub rage_rate_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarterPoliteness {
    pub quarter: String,
    pub prompts: u64,
    pub polite_rate_pct: f64,
    pub rage_rate_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetryLoopRecord {
    pub agent: String,
    pub command_or_tool: String,
    pub streak: u32,
    pub session_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZombieMcpItem {
    pub server_name: String,
    pub config_source: String,
    pub estimated_tokens: u64,
    pub estimated_usd: f64,
}

// ============================================================================
// ACT III: DEV GRAVEYARD (Local .git + Shell History — Anti-GitHub Wrapped)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DevGraveyardAct {
    pub available: bool,
    pub repos_scanned: u64,
    pub total_commits_in_year: u64,
    /// Repos created/first-committed in target year with <= 5 commits and abandoned within 72h.
    pub weekend_startups_abandoned: u64,
    pub abandoned_repo_names: Vec<String>,
    /// Oldest untouched `git stash` found across local repos.
    pub total_stashes: u64,
    pub oldest_stash: Option<StashFossil>,
    /// Commit message descent into madness.
    pub low_effort_commits: u64,
    pub swear_commits: u64,
    pub late_night_commits: u64,
    pub revert_commits: u64,
    pub commit_madness_samples: Vec<String>,
    /// Disk tax of heavy artifact dirs (`node_modules`, `target`, `.venv`, `dist`) in repos untouched > 45 days.
    pub dead_artifact_bytes: u64,
    pub total_artifact_bytes: u64,
    pub heaviest_dead_repos: Vec<DeadRepoDisk>,
    /// Shell history forensics.
    pub shell_histories_scanned: Vec<String>,
    pub total_shell_commands: u64,
    pub top_commands: Vec<NamedCount>,
    pub typo_hall_of_fame: Vec<NamedCount>,
    pub force_push_count: u64,
    pub rm_rf_count: u64,
    pub kill_9_count: u64,
    pub roast_line: String,
    pub notes: Vec<String>,
    /// Commits in the year carrying an agent signature (Co-Authored-By trailer,
    /// bot author, agent-generated footer). Counted IN totals, never filtered out.
    #[serde(default)]
    pub agent_authored_commits: u64,
    /// Which agents signed those commits ("Claude", "Codex", "Copilot", ...).
    #[serde(default)]
    pub agent_commit_signers: Vec<NamedCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashFossil {
    pub repo_name: String,
    pub message: String,
    pub age_days: i64,
    pub date_str: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeadRepoDisk {
    pub repo_name: String,
    pub artifact_kind: String,
    pub bytes: u64,
    pub days_untouched: i64,
}

// ============================================================================
// ACT IV: HARDWARE TORTURE, MEETING SURVIVAL & SEARCH AMNESIA (The 4th Angle)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TortureAndCalendarAct {
    pub available: bool,
    // Hardware torture
    pub current_uptime_hours: f64,
    pub longest_uptime_streak_days: f64,
    pub total_sleep_wake_cycles: u64,
    pub unexpected_reboots_or_crashes: u64,
    pub low_battery_cliffhangers: u64,
    pub latest_lid_close_time: Option<String>,
    pub cpu_brand: String,
    pub total_ram_gb: f64,
    // Search Amnesia & Browser Rabbit Holes
    pub repeated_search_amnesia: Vec<NamedCount>,
    pub longest_rabbit_hole: Option<RabbitHoleRecord>,
    pub wikipedia_or_docs_spirals: u64,
    // Calendar / Meeting Survival (.ics)
    pub ics_files_scanned: u64,
    pub total_meetings: u64,
    pub total_meeting_hours: f64,
    pub recurring_meetings: u64,
    pub friday_after_4pm_ambushes: u64,
    pub back_to_back_marathons: u64,
    pub busiest_meeting_day: Option<String>,
    pub top_meeting_title: Option<String>,
    pub roast_line: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RabbitHoleRecord {
    pub domain: String,
    pub consecutive_pages: u64,
    pub date_label: String,
}

// ============================================================================
// FINALE: ARCHETYPE, BADGES & SHAREABLE SUMMARY
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FinaleSummary {
    pub archetype_title: String,
    pub archetype_subtitle: String,
    pub archetype_tagline: String,
    pub chaos_score: u8,
    pub caffeine_index: u8,
    pub badges: Vec<AwardBadge>,
    pub headline_stats: Vec<HeadlineStat>,
    pub executive_roast: String,
    /// Share-safe executive roast: never mentions job boards, shopping, meetings or
    /// browsing. The deck shows it instead of `executive_roast` in share-safe mode.
    #[serde(default)]
    pub executive_roast_safe: String,
    #[serde(default)]
    pub archetype_emoji: String,
    /// Score share across all archetypes, sorted desc (first = winner).
    #[serde(default)]
    pub archetype_mix: Vec<ArchetypeShare>,
    /// Warm closing line (redemption after the roast).
    #[serde(default)]
    pub compliment: String,
    #[serde(default)]
    pub tiers: Vec<TierLabel>,
    /// Ranked one-big-number beats for the story deck.
    #[serde(default)]
    pub hooks: Vec<StoryHook>,
    /// Programmable cover hook: template with `{var}` placeholders. User-supplied
    /// via `--hook`/WORKWRAPPED_HOOK, else auto-picked. Rendered with `hook_vars`.
    #[serde(default)]
    pub hook_template: String,
    /// Variables available to hook templates (numbers/fixed words only, no names).
    #[serde(default)]
    pub hook_vars: BTreeMap<String, String>,
    /// `hook_template` rendered with `hook_vars`.
    #[serde(default)]
    pub hook: String,
    /// Ready-to-paste share caption (includes links.install_cmd / repo url). Built only
    /// from built-in fragments, numbers and the link; never from the user's hook.
    #[serde(default)]
    pub share_caption: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AwardBadge {
    pub icon: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeadlineStat {
    pub label: String,
    pub value: String,
    pub act: String,
}
