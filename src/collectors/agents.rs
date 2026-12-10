use crate::model::{
    AgentTherapyAct, MonthPoliteness, NamedCount, QuarterPoliteness, RetryLoopRecord, ScanConfig,
    ZombieMcpItem,
};
use crate::scrub::scrub_paths;
use crate::text::{group, plural};
use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Utc};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const POLITE_CUES: &[(&str, bool)] = &[
    ("please", false),
    ("pls", false),
    ("plz", false),
    ("thanks", false),
    ("thank you", false),
    ("thank u", false),
    ("thx", false),
    ("appreciate", false),
    ("could you", false),
    ("would you", false),
    ("would you mind", false),
    ("kindly", false),
    ("great job", false),
    ("good job", false),
    ("nice work", false),
    ("well done", false),
];

/// Frustration cues. Deliberately excludes plain instructions ("stop the server",
/// "revert the migration", "undo that", "this is wrong") that are normal work, not rage.
const RAGE_CUES: &[(&str, bool)] = &[
    ("wtf", false),
    ("wth", false),
    ("ffs", false),
    ("omfg", false),
    ("what the hell", false),
    ("what the fuck", false),
    ("fuck", true),
    ("fck", false),
    ("shit", true),
    ("goddamn", false),
    ("dammit", false),
    ("damn it", false),
    ("you broke", false),
    ("you've broken", false),
    ("you have broken", false),
    ("still broken", false),
    ("broken again", false),
    ("still not working", false),
    ("still doesn't work", false),
    ("still does not work", false),
    ("still failing", false),
    ("wrong again", false),
    ("not what i asked", false),
    ("that's not what i", false),
    ("why did you", false),
    ("why would you", false),
    ("why the hell", false),
    ("i told you", false),
    ("i already told you", false),
    ("i said", false),
    ("how many times", false),
    ("for the second time", false),
    ("for the third time", false),
    ("for the last time", false),
    ("stop doing", false),
    ("stop it", false),
    ("stop guessing", false),
    ("stop making", false),
    ("hallucinat", true),
    ("useless", false),
    ("stupid", false),
    ("idiot", true),
    ("are you kidding", false),
    ("are you serious", false),
    ("seriously?", false),
    ("come on", false),
    ("no!", false),
    ("nope", false),
    ("just do it", false),
    ("just do what i", false),
    ("!!!", false),
    ("?!", false),
];

const SYCOPHANCY_PHRASES: &[(&str, &str)] = &[
    ("you're absolutely right", "You're absolutely right"),
    ("you are absolutely right", "You are absolutely right"),
    ("good catch", "Good catch"),
    ("great catch", "Great catch"),
    ("i apologize", "I apologize"),
    ("my mistake", "My mistake"),
    ("sorry about that", "Sorry about that"),
    ("my apologies", "My apologies"),
    ("you're right", "You're right"),
];

const ZOMBIE_MCP_SCHEMA_TOKENS_PER_TURN: u64 = 8_500;
const ZOMBIE_MCP_PRICE_PER_MILLION_USD: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderKind {
    ClaudeCode,
    CodexCli,
    OpenCode,
    GeminiCli,
    Antigravity,
    Aider,
    Cline,
    RooCode,
}

impl ProviderKind {
    fn label(self) -> &'static str {
        match self {
            ProviderKind::ClaudeCode => "Claude Code",
            ProviderKind::CodexCli => "Codex CLI",
            ProviderKind::OpenCode => "OpenCode",
            ProviderKind::GeminiCli => "Gemini CLI",
            ProviderKind::Antigravity => "Antigravity",
            ProviderKind::Aider => "Aider",
            ProviderKind::Cline => "Cline",
            ProviderKind::RooCode => "Roo Code",
        }
    }
}

#[derive(Debug, Clone)]
enum CandidateSource {
    File {
        provider: ProviderKind,
        path: PathBuf,
    },
    OpenCodeSplit {
        session_file: PathBuf,
        storage_root: PathBuf,
    },
    ClineTask {
        provider: ProviderKind,
        task_dir: PathBuf,
    },
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct TokenTotals {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    unsplit_total_tokens: u64,
}

impl TokenTotals {
    fn add_assign(&mut self, other: &TokenTotals) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_read_tokens = self
            .cache_read_tokens
            .saturating_add(other.cache_read_tokens);
        self.cache_creation_tokens = self
            .cache_creation_tokens
            .saturating_add(other.cache_creation_tokens);
        self.unsplit_total_tokens = self
            .unsplit_total_tokens
            .saturating_add(other.unsplit_total_tokens);
    }

    fn merge_max(&mut self, other: &TokenTotals) {
        self.input_tokens = self.input_tokens.max(other.input_tokens);
        self.output_tokens = self.output_tokens.max(other.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.max(other.cache_read_tokens);
        self.cache_creation_tokens = self.cache_creation_tokens.max(other.cache_creation_tokens);
        self.unsplit_total_tokens = self.unsplit_total_tokens.max(other.unsplit_total_tokens);
    }

    fn saturating_sub(&self, baseline: &TokenTotals) -> TokenTotals {
        TokenTotals {
            input_tokens: self.input_tokens.saturating_sub(baseline.input_tokens),
            output_tokens: self.output_tokens.saturating_sub(baseline.output_tokens),
            cache_read_tokens: self
                .cache_read_tokens
                .saturating_sub(baseline.cache_read_tokens),
            cache_creation_tokens: self
                .cache_creation_tokens
                .saturating_sub(baseline.cache_creation_tokens),
            unsplit_total_tokens: self
                .unsplit_total_tokens
                .saturating_sub(baseline.unsplit_total_tokens),
        }
    }

    fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_read_tokens)
            .saturating_add(self.cache_creation_tokens)
            .saturating_add(self.unsplit_total_tokens)
    }

    fn estimated_usd(&self) -> f64 {
        let input_cost = (self.input_tokens.saturating_add(self.cache_creation_tokens) as f64
            / 1_000_000.0)
            * 3.0;
        let output_cost = (self.output_tokens as f64 / 1_000_000.0) * 15.0;
        let cache_read_cost = (self.cache_read_tokens as f64 / 1_000_000.0) * 0.30;
        let fallback_cost = (self.unsplit_total_tokens as f64 / 1_000_000.0) * 4.0;
        input_cost + output_cost + cache_read_cost + fallback_cost
    }
}

#[derive(Debug, Default, Clone)]
struct MonthBucket {
    prompts: u64,
    polite: u64,
    rage: u64,
}

#[derive(Debug, Default)]
struct SessionMetrics {
    agent: String,
    session_label: String,
    has_activity: bool,
    user_prompts: u64,
    assistant_turns: u64,
    tokens: TokenTotals,
    monthly: [MonthBucket; 12],
    polite_prompts: u64,
    rage_prompts: u64,
    all_caps_prompts: u64,
    sycophancy_counts: HashMap<&'static str, u64>,
    human_prompt_chars: u64,
    agent_output_chars: u64,
    tool_counts: HashMap<String, u64>,
    observed_mcp_servers: HashSet<String>,
    observed_norm_tools: HashSet<String>,
    edited_files: HashMap<String, u64>,
    longest_retry: Option<RetryLoopRecord>,
    skipped_lines: u64,
    /// Working directory of the session (for repo-relative file names).
    cwd: Option<String>,
    /// Prompts in this transcript were written by software (subagent briefs, SDK
    /// automation, `codex exec`, guardian reviewers), not typed by the human.
    prompts_not_human: bool,
    /// Parsing stopped early because the scan deadline passed.
    truncated: bool,
}

/// Longest run of identical consecutive tool calls that each FAILED (error result or
/// non-zero exit). Waits/polls (sleep, `until` loops, `tail -f`, status checks...) are
/// ignored entirely: re-running a poll is patience, not a retry loop.
#[derive(Debug, Default)]
struct RetryTracker {
    last_fail_key: Option<String>,
    fail_streak: u32,
    best: Option<RetryLoopRecord>,
}

impl RetryTracker {
    fn record_tool_result(
        &mut self,
        agent: &str,
        session_label: &str,
        tool_name: &str,
        target: Option<&str>,
        is_error: bool,
    ) {
        let target = target.unwrap_or("");
        if is_wait_or_poll(tool_name, target) {
            return;
        }
        if !is_error {
            self.last_fail_key = None;
            self.fail_streak = 0;
            return;
        }
        let key = format!(
            "{}\u{0}{}",
            tool_name.trim().to_ascii_lowercase(),
            normalize_target_key(target)
        );
        if self.last_fail_key.as_deref() == Some(key.as_str()) {
            self.fail_streak = self.fail_streak.saturating_add(1);
        } else {
            self.last_fail_key = Some(key);
            self.fail_streak = 1;
        }
        if self.fail_streak >= 2 {
            self.consider_candidate(RetryLoopRecord {
                agent: agent.to_string(),
                command_or_tool: retry_label(tool_name, target),
                streak: self.fail_streak,
                session_label: session_label.to_string(),
            });
        }
    }

    fn consider_candidate(&mut self, cand: RetryLoopRecord) {
        let replace = match &self.best {
            None => true,
            Some(cur) => {
                cand.streak > cur.streak
                    || (cand.streak == cur.streak && cand.command_or_tool < cur.command_or_tool)
            }
        };
        if replace {
            self.best = Some(cand);
        }
    }
}

#[derive(Debug, Clone)]
struct PendingTool {
    tool_name: String,
    target: String,
}

#[derive(Debug, Clone)]
struct ConfiguredMcpServer {
    server_name: String,
    normalized_name: String,
    config_source: String,
}

/// Collects Act II ("Agent Therapy") metrics from local coding agent transcripts and MCP configs.
pub fn collect_agent_therapy_act(config: &ScanConfig) -> AgentTherapyAct {
    let mut act = AgentTherapyAct {
        politeness_by_quarter: empty_quarters(),
        ..AgentTherapyAct::default()
    };

    let home = config.resolved_home();
    let mut notes = Vec::new();
    // (label, is_subagent_pool, eligible candidates)
    let mut pools: Vec<(&'static str, bool, Vec<CandidateSource>)> = Vec::new();

    // 1. Discover candidate files per provider (mtime year >= target year, newest-first, capped).
    let mut claude_roots = Vec::new();
    if let Some(custom) = &config.claude_dir {
        push_unique_path(&mut claude_roots, custom.clone());
    } else {
        if config.home_dir.is_none() {
            if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
                push_unique_path(&mut claude_roots, PathBuf::from(dir).join("projects"));
            }
        }
        if let Some(h) = &home {
            push_unique_path(&mut claude_roots, h.join(".claude").join("projects"));
        }
    }
    let (claude_picked, _) = discover_jsonl_files_multi(
        &claude_roots,
        ProviderKind::ClaudeCode,
        usize::MAX,
        config.year,
        config.deadline,
    );
    let (claude_sub, claude_main): (Vec<_>, Vec<_>) =
        claude_picked.into_iter().partition(|src| match src {
            CandidateSource::File { path, .. } => is_claude_subagent_path(path),
            _ => false,
        });
    pools.push(("Claude Code", false, claude_main));
    pools.push(("Claude Code subagent", true, claude_sub));

    let mut codex_roots = Vec::new();
    if let Some(custom) = &config.codex_dir {
        push_unique_path(&mut codex_roots, custom.clone());
    } else {
        if config.home_dir.is_none() {
            if let Some(dir) = std::env::var_os("CODEX_HOME") {
                let base = PathBuf::from(dir);
                push_unique_path(&mut codex_roots, base.join("sessions"));
                push_unique_path(&mut codex_roots, base.join("archived_sessions"));
            }
        }
        if let Some(h) = &home {
            let base = h.join(".codex");
            push_unique_path(&mut codex_roots, base.join("sessions"));
            push_unique_path(&mut codex_roots, base.join("archived_sessions"));
        }
    }
    let (codex_picked, _) = discover_jsonl_files_multi(
        &codex_roots,
        ProviderKind::CodexCli,
        usize::MAX,
        config.year,
        config.deadline,
    );
    pools.push(("Codex CLI", false, codex_picked));

    let mut opencode_roots = Vec::new();
    if let Some(custom) = &config.opencode_dir {
        push_unique_path(&mut opencode_roots, custom.clone());
    } else {
        if config.home_dir.is_none() {
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
                push_unique_path(&mut opencode_roots, PathBuf::from(xdg).join("opencode"));
            }
            if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
                push_unique_path(
                    &mut opencode_roots,
                    PathBuf::from(local_appdata).join("opencode"),
                );
            }
            if let Some(appdata) = std::env::var_os("APPDATA") {
                push_unique_path(&mut opencode_roots, PathBuf::from(appdata).join("opencode"));
            }
        }
        if let Some(h) = &home {
            push_unique_path(
                &mut opencode_roots,
                h.join(".local").join("share").join("opencode"),
            );
            push_unique_path(
                &mut opencode_roots,
                h.join("Library")
                    .join("Application Support")
                    .join("opencode"),
            );
            push_unique_path(
                &mut opencode_roots,
                h.join("AppData").join("Local").join("opencode"),
            );
            push_unique_path(
                &mut opencode_roots,
                h.join("AppData").join("Roaming").join("opencode"),
            );
        }
    }
    let (oc_picked, _) = discover_opencode_sources(&opencode_roots, usize::MAX, config.year);
    pools.push(("OpenCode", false, oc_picked));

    let gemini_root = config
        .gemini_dir
        .clone()
        .or_else(|| home.as_ref().map(|h| h.join(".gemini")));
    if let Some(root) = gemini_root {
        let (gem_picked, _) =
            discover_gemini_chats(&root, usize::MAX, config.year, config.deadline);
        pools.push(("Gemini CLI", false, gem_picked));

        let (ag_picked, _) = discover_antigravity_logs(&root, usize::MAX, config.year);
        pools.push(("Antigravity", false, ag_picked));
    }

    let (aider_picked, _) =
        discover_aider_files(home.as_deref(), &config.dev_roots, usize::MAX, config.year);
    pools.push(("Aider", false, aider_picked));

    let vscode_storage_roots = collect_vscode_global_storage_roots(config, home.as_deref());
    let (cline_picked, _) = discover_cline_roo_sources(
        &vscode_storage_roots,
        "saoudrizwan.claude-dev",
        ProviderKind::Cline,
        usize::MAX,
        config.year,
    );
    pools.push(("Cline", false, cline_picked));

    let (roo_picked, _) = discover_cline_roo_sources(
        &vscode_storage_roots,
        "rooveterinaryinc.roo-cline",
        ProviderKind::RooCode,
        usize::MAX,
        config.year,
    );
    pools.push(("Roo Code", false, roo_picked));

    // 2. Pick a month-stratified sample per provider when over budget, then parse in
    //    parallel. Every read session carries a weight (eligible / read in its
    //    provider-month stratum) so totals stay honest estimates when sampling.
    if config.out_of_time() {
        act.sampled = true;
        notes.push(
            "time budget hit while listing agent transcripts; results are partial".to_string(),
        );
    }
    let quick_cap = if config.quick { 150 } else { usize::MAX };
    let mut strata_totals: Vec<usize> = Vec::new();
    let mut stratum_pool: Vec<usize> = Vec::new();
    let mut per_pool_lists: Vec<Vec<(usize, CandidateSource)>> = Vec::new();
    let mut pool_meta: Vec<(&'static str, usize, usize)> = Vec::new(); // (label, eligible, picked)
    for (label, is_sub, items) in pools {
        if items.is_empty() {
            continue;
        }
        let base_cap = config.max_agent_sessions.min(quick_cap);
        // Subagent transcripts carry no human prompts: in quick mode give them a smaller slice.
        let cap = if is_sub && config.quick {
            (base_cap / 3).max(1)
        } else {
            base_cap
        };
        let eligible = items.len();
        let pool_idx = pool_meta.len();
        let (picked, month_totals) = stratified_pick(items, cap, config.year);
        let base = strata_totals.len();
        strata_totals.extend_from_slice(&month_totals);
        stratum_pool.extend(std::iter::repeat_n(pool_idx, 12));
        pool_meta.push((label, eligible, picked.len()));
        per_pool_lists.push(picked.into_iter().map(|(m, src)| (base + m, src)).collect());
    }
    // Interleave pools so a deadline cut leaves every provider represented.
    let mut ordered: Vec<(usize, CandidateSource)> = Vec::new();
    {
        let mut iters: Vec<_> = per_pool_lists.into_iter().map(|v| v.into_iter()).collect();
        loop {
            let mut any = false;
            for it in iters.iter_mut() {
                if let Some(x) = it.next() {
                    ordered.push(x);
                    any = true;
                }
            }
            if !any {
                break;
            }
        }
    }
    let parse_deadline = config.deadline.map(|d| {
        d.checked_sub(std::time::Duration::from_millis(300))
            .unwrap_or(d)
    });
    let dedupe = Arc::new(RecordDedupe::default());
    let attempted_per_stratum: Vec<AtomicUsize> = (0..strata_totals.len())
        .map(|_| AtomicUsize::new(0))
        .collect();
    let parsed: Vec<(usize, SessionMetrics)> = ordered
        .par_iter()
        .filter_map(|(stratum, src)| {
            if parse_deadline.is_some_and(|d| Instant::now() >= d) {
                return None;
            }
            attempted_per_stratum[*stratum].fetch_add(1, Ordering::Relaxed);
            let file_id = (src as *const CandidateSource) as usize;
            parse_candidate(src, config.year, parse_deadline, Some((&dedupe, file_id)))
                .map(|m| (*stratum, m))
        })
        .collect();
    let attempted: Vec<usize> = attempted_per_stratum
        .iter()
        .map(|a| a.load(Ordering::Relaxed))
        .collect();
    let mut pool_attempted = vec![0usize; pool_meta.len()];
    for (idx, n) in attempted.iter().enumerate() {
        pool_attempted[stratum_pool[idx]] += n;
    }
    let hit_deadline =
        attempted.iter().sum::<usize>() < ordered.len() || parsed.iter().any(|(_, m)| m.truncated);
    for (idx, (label, eligible, picked)) in pool_meta.iter().enumerate() {
        let read = pool_attempted[idx];
        if read < *eligible {
            act.sampled = true;
            let why = if read < *picked {
                "time budget hit"
            } else {
                "sampled"
            };
            notes.push(format!(
                "{label}: {why}, read {} of {} session logs (spread across months; totals scaled to estimate)",
                group(read as u64),
                group(*eligible as u64)
            ));
        }
    }
    if hit_deadline {
        act.sampled = true;
    }
    let parsed_sessions: Vec<SessionMetrics> = parsed
        .into_iter()
        .map(|(stratum, mut sess)| {
            let read = attempted[stratum].max(1);
            let weight = strata_totals[stratum] as f64 / read as f64;
            if weight > 1.0001 {
                scale_session(&mut sess, weight);
            }
            sess
        })
        .collect();

    // 3. Aggregate metrics across all in-year sessions.
    let mut agents_set: BTreeSet<String> = BTreeSet::new();
    let mut total_tokens = TokenTotals::default();
    let mut monthly: [MonthBucket; 12] = std::array::from_fn(|_| MonthBucket::default());
    let mut sycophancy_by_phrase: HashMap<&'static str, u64> = HashMap::new();
    let mut tool_counts: HashMap<String, u64> = HashMap::new();
    let mut observed_mcp_servers: HashSet<String> = HashSet::new();
    let mut observed_norm_tools: HashSet<String> = HashSet::new();
    let mut edited_files: HashMap<String, u64> = HashMap::new();
    let mut best_retry: Option<RetryLoopRecord> = None;
    let mut total_skipped_lines: u64 = 0;

    for sess in parsed_sessions {
        if !sess.has_activity {
            continue;
        }
        act.sessions_scanned = act.sessions_scanned.saturating_add(1);
        agents_set.insert(sess.agent);
        act.total_user_prompts = act.total_user_prompts.saturating_add(sess.user_prompts);
        act.total_assistant_turns = act
            .total_assistant_turns
            .saturating_add(sess.assistant_turns);
        total_tokens.add_assign(&sess.tokens);
        act.polite_prompts = act.polite_prompts.saturating_add(sess.polite_prompts);
        act.rage_prompts = act.rage_prompts.saturating_add(sess.rage_prompts);
        act.all_caps_prompts = act.all_caps_prompts.saturating_add(sess.all_caps_prompts);
        act.human_prompt_chars = act
            .human_prompt_chars
            .saturating_add(sess.human_prompt_chars);
        act.agent_output_chars = act
            .agent_output_chars
            .saturating_add(sess.agent_output_chars);
        total_skipped_lines = total_skipped_lines.saturating_add(sess.skipped_lines);

        for (total, m) in monthly.iter_mut().zip(sess.monthly.iter()) {
            total.prompts = total.prompts.saturating_add(m.prompts);
            total.polite = total.polite.saturating_add(m.polite);
            total.rage = total.rage.saturating_add(m.rage);
        }

        for (phrase, cnt) in sess.sycophancy_counts {
            *sycophancy_by_phrase.entry(phrase).or_insert(0) += cnt;
        }
        for (tool, cnt) in sess.tool_counts {
            *tool_counts.entry(tool).or_insert(0) += cnt;
        }
        observed_mcp_servers.extend(sess.observed_mcp_servers);
        observed_norm_tools.extend(sess.observed_norm_tools);
        for (file, cnt) in sess.edited_files {
            *edited_files.entry(file).or_insert(0) += cnt;
        }

        if let Some(cand) = sess.longest_retry {
            let replace = match &best_retry {
                None => true,
                Some(cur) => {
                    cand.streak > cur.streak
                        || (cand.streak == cur.streak
                            && (&cand.agent, &cand.command_or_tool, &cand.session_label)
                                < (&cur.agent, &cur.command_or_tool, &cur.session_label))
                }
            };
            if replace {
                best_retry = Some(cand);
            }
        }
    }

    if total_skipped_lines > 0 {
        notes.push(format!(
            "Skipped {total_skipped_lines} malformed or partial transcript line(s)"
        ));
    }

    act.agents_detected = agents_set.into_iter().collect();
    act.total_tokens_reported = total_tokens.total_tokens();
    act.estimated_spend_usd = round2(total_tokens.estimated_usd());
    act.politeness_by_quarter = build_quarters(&monthly);
    act.politeness_by_month = build_months(&monthly);
    act.month_politeness_died = compute_month_politeness_died(&monthly, config.year);

    // Sycophancy totals and top apology phrase
    act.sycophancy_count = sycophancy_by_phrase.values().copied().sum();
    if let Some((top_phrase, _)) = sycophancy_by_phrase
        .iter()
        .max_by(|(p1, c1), (p2, c2)| c1.cmp(c2).then_with(|| p2.cmp(p1)))
    {
        act.top_apology_phrase = (*top_phrase).to_string();
    }

    // Longest retry loop (with optional redaction)
    act.longest_retry_loop = best_retry.map(|mut rec| {
        rec.session_label = scrub_paths(&rec.session_label);
        rec.command_or_tool = scrub_paths(&rec.command_or_tool);
        if config.redact {
            rec.session_label = "redacted-session".to_string();
            if let Some((tool, _)) = rec.command_or_tool.split_once(':') {
                rec.command_or_tool = format!("{}: <redacted>", tool.trim());
            }
        }
        rec
    });

    // Top 6 most fought-over files (repo-relative; keyed by repo so two repos'
    // `src/main.rs` never merge into one fake hotspot).
    let fought_raw: Vec<(String, String, u64)> = edited_files
        .into_iter()
        .map(|(key, count)| {
            let (repo, display) = key.split_once('\u{1}').unwrap_or(("", key.as_str()));
            (scrub_paths(repo), scrub_paths(display), count)
        })
        .collect();
    // Paths seen without a known repo merge into the single repo that has the same file.
    let mut merged: Vec<(String, String, u64)> = Vec::new();
    let (unknown, known): (Vec<_>, Vec<_>) =
        fought_raw.into_iter().partition(|(r, _, _)| r.is_empty());
    merged.extend(known);
    for (repo, display, count) in unknown {
        let matches: Vec<usize> = merged
            .iter()
            .enumerate()
            .filter(|(_, (r, d, _))| !r.is_empty() && *d == display)
            .map(|(i, _)| i)
            .collect();
        if matches.len() == 1 {
            merged[matches[0]].2 += count;
        } else {
            merged.push((repo, display, count));
        }
    }
    let mut fought_raw = merged;
    fought_raw.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    fought_raw.truncate(6);
    let mut fought: Vec<NamedCount> = fought_raw
        .iter()
        .map(|(repo, display, count)| {
            let dup = fought_raw.iter().filter(|(_, d, _)| d == display).count() > 1;
            let name = if dup && !repo.is_empty() {
                format!("{display} ({repo})")
            } else {
                display.clone()
            };
            NamedCount {
                name,
                count: *count,
            }
        })
        .collect();
    if config.redact {
        for (idx, item) in fought.iter_mut().enumerate() {
            let ext = Path::new(&item.name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            item.name = format!("file-{}{}", idx + 1, ext);
        }
    }
    act.most_fought_over_files = fought;

    // Top 8 tools
    let mut tools: Vec<NamedCount> = tool_counts
        .into_iter()
        .map(|(name, count)| NamedCount { name, count })
        .collect();
    tools.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    tools.truncate(8);
    act.top_tools = tools;

    // 4. Zombie MCP detection across local agent configs and dev_roots
    let configured_mcps = discover_configured_mcp_servers(config, home.as_deref());
    let effective_turns = act.total_assistant_turns.clamp(10, 400);
    let per_server_tokens = ZOMBIE_MCP_SCHEMA_TOKENS_PER_TURN.saturating_mul(effective_turns);
    let per_server_usd =
        round2((per_server_tokens as f64 / 1_000_000.0) * ZOMBIE_MCP_PRICE_PER_MILLION_USD);

    let mut zombies = Vec::new();
    for srv in configured_mcps {
        if !mcp_server_was_observed(
            &srv.normalized_name,
            &observed_mcp_servers,
            &observed_norm_tools,
        ) {
            let source_label = if config.redact {
                Path::new(&srv.config_source)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("mcp-config")
                    .to_string()
            } else {
                srv.config_source
            };
            let source_label = scrub_paths(&source_label);
            zombies.push(ZombieMcpItem {
                server_name: srv.server_name,
                config_source: source_label,
                estimated_tokens: per_server_tokens,
                estimated_usd: per_server_usd,
            });
        }
    }
    zombies.sort_by(|a, b| a.server_name.cmp(&b.server_name));
    act.zombie_mcp_estimated_tokens = zombies
        .iter()
        .fold(0u64, |acc, z| acc.saturating_add(z.estimated_tokens));
    act.zombie_mcp_estimated_usd = round2(
        (act.zombie_mcp_estimated_tokens as f64 / 1_000_000.0) * ZOMBIE_MCP_PRICE_PER_MILLION_USD,
    );
    act.zombie_mcp_servers = zombies;

    act.available = act.sessions_scanned > 0 || !act.zombie_mcp_servers.is_empty();
    if !act.available {
        notes.push(format!(
            "No coding agent transcripts or MCP configs detected for {}",
            config.year
        ));
    }
    act.roast_line = scrub_paths(&build_roast_line(&act, config.year));
    act.notes = notes.iter().map(|n| scrub_paths(n)).collect();
    act
}

// ============================================================================
// Discovery helpers
// ============================================================================

/// Claude Code writes subagent (Task/Agent tool) transcripts to `<session>/subagents/agent-*.jsonl`.
fn is_claude_subagent_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_str() == Some("subagents"))
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("agent-"))
}

fn candidate_mtime(src: &CandidateSource) -> SystemTime {
    let probe: PathBuf = match src {
        CandidateSource::File { path, .. } => path.clone(),
        CandidateSource::OpenCodeSplit { session_file, .. } => session_file.clone(),
        CandidateSource::ClineTask { task_dir, .. } => {
            let api = task_dir.join("api_conversation_history.json");
            if api.is_file() {
                api
            } else {
                task_dir.join("ui_messages.json")
            }
        }
    };
    probe
        .metadata()
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Month bucket (0..12) of a session for the target year, from its mtime. Files touched
/// after the target year land in December; unknown mtimes too.
fn month_bucket(mt: SystemTime, target_year: i32) -> usize {
    if mt == SystemTime::UNIX_EPOCH {
        return 11;
    }
    let dt = DateTime::<Utc>::from(mt);
    if dt.year() == target_year {
        (dt.month0() as usize).min(11)
    } else if dt.year() > target_year {
        11
    } else {
        0
    }
}

/// Picks up to `cap` sources spread evenly across the target year's months (round-robin
/// over months, deterministic shuffle within a month) instead of the newest N, so a big December
/// can't crowd out the rest of the year. Returns (month, source) in pick order plus the
/// eligible count per month.
fn stratified_pick(
    items: Vec<CandidateSource>,
    cap: usize,
    target_year: i32,
) -> (Vec<(usize, CandidateSource)>, [usize; 12]) {
    let mut by_month: Vec<Vec<(SystemTime, CandidateSource)>> =
        (0..12).map(|_| Vec::new()).collect();
    for src in items {
        let mt = candidate_mtime(&src);
        by_month[month_bucket(mt, target_year)].push((mt, src));
    }
    let mut totals = [0usize; 12];
    for (m, v) in by_month.iter_mut().enumerate() {
        totals[m] = v.len();
        // Deterministic shuffle (hash of the path), not newest-first: newest files are
        // biased (resumed sessions carry copied history), which skews scaled totals.
        v.sort_by_key(|(_, src)| stable_hash(&candidate_key(src)));
    }
    let mut iters: Vec<std::vec::IntoIter<(SystemTime, CandidateSource)>> =
        by_month.into_iter().map(|v| v.into_iter()).collect();
    let mut picked = Vec::new();
    'outer: loop {
        let mut any = false;
        for (m, it) in iters.iter_mut().enumerate() {
            if picked.len() >= cap {
                break 'outer;
            }
            if let Some((_, src)) = it.next() {
                picked.push((m, src));
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    (picked, totals)
}

fn candidate_key(src: &CandidateSource) -> String {
    match src {
        CandidateSource::File { path, .. } => path.to_string_lossy().into_owned(),
        CandidateSource::OpenCodeSplit { session_file, .. } => {
            session_file.to_string_lossy().into_owned()
        }
        CandidateSource::ClineTask { task_dir, .. } => task_dir.to_string_lossy().into_owned(),
    }
}

/// FNV-1a: stable across runs and platforms (unlike `DefaultHasher` seeds).
fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Scales a session's additive counters by `w` (sampling weight).
fn scale_session(sess: &mut SessionMetrics, w: f64) {
    let sc = |v: u64| -> u64 { (v as f64 * w).round() as u64 };
    sess.user_prompts = sc(sess.user_prompts);
    sess.assistant_turns = sc(sess.assistant_turns);
    sess.tokens.input_tokens = sc(sess.tokens.input_tokens);
    sess.tokens.output_tokens = sc(sess.tokens.output_tokens);
    sess.tokens.cache_read_tokens = sc(sess.tokens.cache_read_tokens);
    sess.tokens.cache_creation_tokens = sc(sess.tokens.cache_creation_tokens);
    sess.tokens.unsplit_total_tokens = sc(sess.tokens.unsplit_total_tokens);
    for m in sess.monthly.iter_mut() {
        m.prompts = sc(m.prompts);
        m.polite = sc(m.polite);
        m.rage = sc(m.rage);
    }
    sess.polite_prompts = sc(sess.polite_prompts);
    sess.rage_prompts = sc(sess.rage_prompts);
    sess.all_caps_prompts = sc(sess.all_caps_prompts);
    for v in sess.sycophancy_counts.values_mut() {
        *v = sc(*v);
    }
    sess.human_prompt_chars = sc(sess.human_prompt_chars);
    sess.agent_output_chars = sc(sess.agent_output_chars);
    for v in sess.tool_counts.values_mut() {
        *v = sc(*v);
    }
    for v in sess.edited_files.values_mut() {
        *v = sc(*v);
    }
}

fn push_unique_path(paths: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !paths.contains(&candidate) {
        paths.push(candidate);
    }
}

fn mtime_eligible_for_year(mt: SystemTime, target_year: i32) -> bool {
    if mt == SystemTime::UNIX_EPOCH {
        return true;
    }
    DateTime::<Utc>::from(mt).year() >= target_year
}

fn sort_and_cap_paths(paths: Vec<PathBuf>, cap: usize, target_year: i32) -> (Vec<PathBuf>, usize) {
    let mut with_mtime: Vec<(SystemTime, PathBuf)> = paths
        .into_iter()
        .filter_map(|p| {
            let mt = p
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            mtime_eligible_for_year(mt, target_year).then_some((mt, p))
        })
        .collect();
    let total = with_mtime.len();
    if cap == 0 || total == 0 {
        return (Vec::new(), total);
    }
    with_mtime.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    with_mtime.truncate(cap);
    (with_mtime.into_iter().map(|(_, p)| p).collect(), total)
}

fn discover_jsonl_files_multi(
    roots: &[PathBuf],
    provider: ProviderKind,
    cap: usize,
    target_year: i32,
    deadline: Option<Instant>,
) -> (Vec<CandidateSource>, usize) {
    let mut files = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for root in roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .take_while(|_| deadline.is_none_or(|d| Instant::now() < d))
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.into_path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            if seen.insert(path.clone()) {
                files.push(path);
            }
        }
    }

    let (selected, total) = sort_and_cap_paths(files, cap, target_year);
    let sources = selected
        .into_iter()
        .map(|path| CandidateSource::File { provider, path })
        .collect();
    (sources, total)
}

fn discover_opencode_sources(
    roots: &[PathBuf],
    cap: usize,
    target_year: i32,
) -> (Vec<CandidateSource>, usize) {
    let mut tagged: Vec<(SystemTime, CandidateSource)> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    for root in roots {
        if !root.exists() {
            continue;
        }
        let storage = root.join("storage");
        let split_session_dir = storage.join("session");
        let split_msg_dir = storage.join("message");

        if split_session_dir.exists() && split_msg_dir.exists() {
            for entry in WalkDir::new(&split_session_dir)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.into_path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if !seen_paths.insert(path.clone()) {
                    continue;
                }
                let mt = path
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if !mtime_eligible_for_year(mt, target_year) {
                    continue;
                }
                tagged.push((
                    mt,
                    CandidateSource::OpenCodeSplit {
                        session_file: path,
                        storage_root: storage.clone(),
                    },
                ));
            }
        }

        for entry in WalkDir::new(root)
            .max_depth(4)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.into_path();
            if path.starts_with(&storage) {
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != "json" && ext != "jsonl" {
                continue;
            }
            if !seen_paths.insert(path.clone()) {
                continue;
            }
            let mt = path
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if !mtime_eligible_for_year(mt, target_year) {
                continue;
            }
            tagged.push((
                mt,
                CandidateSource::File {
                    provider: ProviderKind::OpenCode,
                    path,
                },
            ));
        }
    }

    let total = tagged.len();
    if cap == 0 || total == 0 {
        return (Vec::new(), total);
    }
    tagged.sort_by_key(|b| std::cmp::Reverse(b.0));
    tagged.truncate(cap);
    (tagged.into_iter().map(|(_, s)| s).collect(), total)
}

fn discover_gemini_chats(
    root: &Path,
    cap: usize,
    target_year: i32,
    deadline: Option<Instant>,
) -> (Vec<CandidateSource>, usize) {
    if !root.exists() {
        return (Vec::new(), 0);
    }
    let search_root = if root.join("tmp").exists() {
        root.join("tmp")
    } else {
        root.to_path_buf()
    };

    // Never descend into Antigravity's brain (tens of thousands of artifacts) or other
    // bulky non-chat trees when falling back to walking the whole ~/.gemini root.
    let files: Vec<PathBuf> = WalkDir::new(&search_root)
        .max_depth(6)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 || !e.file_type().is_dir() {
                return true;
            }
            let name = e.file_name().to_str().unwrap_or("").to_ascii_lowercase();
            !(name.starts_with("antigravity")
                || matches!(
                    name.as_str(),
                    "brain"
                        | "extensions"
                        | "node_modules"
                        | ".git"
                        | "history"
                        | "cache"
                        | "skills"
                        | "commands"
                        | "bin"
                ))
        })
        .filter_map(Result::ok)
        .take_while(|_| deadline.is_none_or(|d| Instant::now() < d))
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| {
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                return false;
            }
            let in_chats = p
                .parent()
                .and_then(|parent| parent.file_name())
                .and_then(|n| n.to_str())
                == Some("chats");
            let is_session = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("session-"));
            in_chats || is_session
        })
        .collect();

    let (selected, total) = sort_and_cap_paths(files, cap, target_year);
    let sources = selected
        .into_iter()
        .map(|path| CandidateSource::File {
            provider: ProviderKind::GeminiCli,
            path,
        })
        .collect();
    (sources, total)
}

fn discover_antigravity_logs(
    root: &Path,
    cap: usize,
    target_year: i32,
) -> (Vec<CandidateSource>, usize) {
    if !root.exists() {
        return (Vec::new(), 0);
    }
    let brain_dirs = [
        root.join("antigravity-cli").join("brain"),
        root.join("antigravity").join("brain"),
    ];
    let mut files = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for brain_dir in brain_dirs {
        if !brain_dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&brain_dir) {
            for entry in entries.flatten() {
                let candidate = entry
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if candidate.is_file() && seen.insert(candidate.clone()) {
                    files.push(candidate);
                }
            }
        }
    }

    let (selected, total) = sort_and_cap_paths(files, cap, target_year);
    let sources = selected
        .into_iter()
        .map(|path| CandidateSource::File {
            provider: ProviderKind::Antigravity,
            path,
        })
        .collect();
    (sources, total)
}

fn discover_aider_files(
    home: Option<&Path>,
    dev_roots: &[PathBuf],
    cap: usize,
    target_year: i32,
) -> (Vec<CandidateSource>, usize) {
    let mut files = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    if let Some(h) = home {
        let candidate = h.join(".aider.chat.history.md");
        if candidate.is_file() && seen.insert(candidate.clone()) {
            files.push(candidate);
        }
    }

    for root in dev_roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .max_depth(2)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                if e.file_type().is_dir() {
                    let name = e.file_name().to_str().unwrap_or("");
                    !matches!(
                        name,
                        ".git" | "node_modules" | "target" | ".venv" | "dist" | "build"
                    )
                } else {
                    true
                }
            })
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file()
                && entry.file_name().to_str() == Some(".aider.chat.history.md")
            {
                let p = entry.into_path();
                if seen.insert(p.clone()) {
                    files.push(p);
                }
            }
        }
    }

    let (selected, total) = sort_and_cap_paths(files, cap, target_year);
    let sources = selected
        .into_iter()
        .map(|path| CandidateSource::File {
            provider: ProviderKind::Aider,
            path,
        })
        .collect();
    (sources, total)
}

fn collect_vscode_global_storage_roots(config: &ScanConfig, home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if config.home_dir.is_none() {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            push_unique_path(
                &mut roots,
                PathBuf::from(appdata)
                    .join("Code")
                    .join("User")
                    .join("globalStorage"),
            );
        }
        if let Some(xdg_cfg) = std::env::var_os("XDG_CONFIG_HOME") {
            push_unique_path(
                &mut roots,
                PathBuf::from(xdg_cfg)
                    .join("Code")
                    .join("User")
                    .join("globalStorage"),
            );
        }
    }

    if let Some(h) = home {
        push_unique_path(
            &mut roots,
            h.join("AppData")
                .join("Roaming")
                .join("Code")
                .join("User")
                .join("globalStorage"),
        );
        push_unique_path(
            &mut roots,
            h.join("Library")
                .join("Application Support")
                .join("Code")
                .join("User")
                .join("globalStorage"),
        );
        push_unique_path(
            &mut roots,
            h.join(".config")
                .join("Code")
                .join("User")
                .join("globalStorage"),
        );
    }
    roots
}

fn discover_cline_roo_sources(
    storage_roots: &[PathBuf],
    extension_id: &str,
    provider: ProviderKind,
    cap: usize,
    target_year: i32,
) -> (Vec<CandidateSource>, usize) {
    let mut tagged: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for storage_root in storage_roots {
        let tasks_dir = storage_root.join(extension_id).join("tasks");
        if !tasks_dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&tasks_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let task_dir = entry.path();
            if !task_dir.is_dir() || !seen.insert(task_dir.clone()) {
                continue;
            }
            let api_file = task_dir.join("api_conversation_history.json");
            let ui_file = task_dir.join("ui_messages.json");
            let probe = if api_file.is_file() {
                api_file
            } else if ui_file.is_file() {
                ui_file
            } else {
                continue;
            };
            let mt = probe
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if !mtime_eligible_for_year(mt, target_year) {
                continue;
            }
            tagged.push((mt, task_dir));
        }
    }

    let total = tagged.len();
    if cap == 0 || total == 0 {
        return (Vec::new(), total);
    }
    tagged.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    tagged.truncate(cap);
    let sources = tagged
        .into_iter()
        .map(|(_, task_dir)| CandidateSource::ClineTask { provider, task_dir })
        .collect();
    (sources, total)
}

// ============================================================================
// Parsers
// ============================================================================

fn parse_candidate(
    source: &CandidateSource,
    target_year: i32,
    deadline: Option<Instant>,
    dedupe: Option<(&Arc<RecordDedupe>, usize)>,
) -> Option<SessionMetrics> {
    match source {
        CandidateSource::File { provider, path } => match provider {
            ProviderKind::ClaudeCode => parse_claude_jsonl(path, target_year, deadline, dedupe),
            ProviderKind::CodexCli => parse_codex_jsonl(path, target_year, deadline),
            ProviderKind::OpenCode => parse_opencode_file(path, target_year),
            ProviderKind::GeminiCli => parse_gemini_chat(path, target_year),
            ProviderKind::Antigravity => parse_antigravity_jsonl(path, target_year, deadline),
            ProviderKind::Aider => parse_aider_history(path, target_year),
            ProviderKind::Cline | ProviderKind::RooCode => None,
        },
        CandidateSource::OpenCodeSplit {
            session_file,
            storage_root,
        } => parse_opencode_split(session_file, storage_root, target_year),
        CandidateSource::ClineTask { provider, task_dir } => {
            parse_cline_roo_task(*provider, task_dir, target_year)
        }
    }
}

const MAX_PREFIX_TS_BUFFER: usize = 256;
const MAX_CLINE_JSON_BYTES: u64 = 24 * 1024 * 1024;

/// Claude Code copies earlier records into resumed/forked session files (same `uuid`,
/// same assistant `message.id`). The first file to claim a record owns it, so prompts,
/// turns and tokens are counted once across all sessions.
#[derive(Default)]
struct RecordDedupe {
    owners: Mutex<HashMap<String, usize>>,
}

impl RecordDedupe {
    fn claim(&self, key: String, file_id: usize) -> bool {
        let Ok(mut map) = self.owners.lock() else {
            return true;
        };
        *map.entry(key).or_insert(file_id) == file_id
    }
}

#[derive(Default)]
struct ClaudeParseState {
    dedupe: Option<Arc<RecordDedupe>>,
    file_id: usize,
    retry: RetryTracker,
    pending_tools: HashMap<String, PendingTool>,
    usage_by_msg_id: HashMap<String, TokenTotals>,
    unkeyed_tokens: TokenTotals,
    seen_assistant_ids: HashSet<String>,
    label_from_cwd: bool,
}

fn parse_claude_jsonl(
    path: &Path,
    target_year: i32,
    deadline: Option<Instant>,
    dedupe: Option<(&Arc<RecordDedupe>, usize)>,
) -> Option<SessionMetrics> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let fallback_ts = file_mtime_utc(path);

    let is_subagent_file = is_claude_subagent_path(path);
    let mut metrics = SessionMetrics {
        agent: ProviderKind::ClaudeCode.label().to_string(),
        session_label: derive_session_label(None, path),
        prompts_not_human: is_subagent_file,
        ..SessionMetrics::default()
    };
    if is_subagent_file {
        // Label subagent runs by their parent project folder, not the agent id.
        if let Some(proj) = path.ancestors().find(|a| {
            a.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                == Some("projects")
        }) {
            metrics.session_label = derive_session_label(None, proj);
        }
    }
    let mut state = ClaudeParseState::default();
    if let Some((d, id)) = dedupe {
        state.dedupe = Some(Arc::clone(d));
        state.file_id = id;
    }
    let mut last_ts: Option<DateTime<Utc>> = None;
    let mut prefix_buffer: Vec<Value> = Vec::new();

    for (line_no, line_res) in reader.lines().enumerate() {
        if line_no % 1024 == 1023 && deadline.is_some_and(|d| Instant::now() >= d) {
            metrics.truncated = true;
            break;
        }
        let Ok(line) = line_res else {
            metrics.skipped_lines += 1;
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Fast paths (most bytes in big transcripts): records with no message (API
        // request blobs, snapshots, bookkeeping) carry nothing we count, and tool-result
        // records only matter for retry tracking, which needs just the id + error flag.
        if !trimmed.contains("\"message\":") && !trimmed.contains("\"cwd\":") {
            continue;
        }
        if last_ts.is_some() && trimmed.contains("\"toolUseResult\":") {
            if let Some((use_id, is_error)) = fast_tool_result(trimmed) {
                let is_error = is_error && !is_rejection_text(trimmed);
                let ts = fast_timestamp(trimmed).or(last_ts);
                if ts.is_some_and(|dt| dt.year() == target_year) {
                    if let Some(pending) = state.pending_tools.get(use_id) {
                        state.retry.record_tool_result(
                            &metrics.agent,
                            &metrics.session_label,
                            &pending.tool_name,
                            Some(&pending.target),
                            is_error,
                        );
                    }
                }
                continue;
            }
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            metrics.skipped_lines += 1;
            continue;
        };

        let raw_ts = extract_entry_timestamp(&val);
        if let Some(t) = raw_ts {
            if last_ts.is_none() && !prefix_buffer.is_empty() {
                for buffered in prefix_buffer.drain(..) {
                    process_claude_entry(
                        &buffered,
                        Some(t),
                        path,
                        target_year,
                        &mut metrics,
                        &mut state,
                    );
                }
            }
            last_ts = Some(t);
            process_claude_entry(&val, Some(t), path, target_year, &mut metrics, &mut state);
        } else if let Some(t) = last_ts {
            process_claude_entry(&val, Some(t), path, target_year, &mut metrics, &mut state);
        } else if prefix_buffer.len() < MAX_PREFIX_TS_BUFFER {
            prefix_buffer.push(val);
        } else {
            for buffered in prefix_buffer.drain(..) {
                process_claude_entry(
                    &buffered,
                    fallback_ts,
                    path,
                    target_year,
                    &mut metrics,
                    &mut state,
                );
            }
            last_ts = fallback_ts;
            process_claude_entry(
                &val,
                fallback_ts,
                path,
                target_year,
                &mut metrics,
                &mut state,
            );
        }
    }

    if !prefix_buffer.is_empty() {
        for buffered in prefix_buffer.drain(..) {
            process_claude_entry(
                &buffered,
                fallback_ts,
                path,
                target_year,
                &mut metrics,
                &mut state,
            );
        }
    }

    metrics.tokens.add_assign(&state.unkeyed_tokens);
    for toks in state.usage_by_msg_id.values() {
        metrics.tokens.add_assign(toks);
    }

    metrics.longest_retry = state.retry.best;
    metrics.has_activity.then_some(metrics)
}

/// Single tool result in a raw Claude JSONL line: (tool_use_id, is_error). Structural keys
/// can't be forged by string content because quotes inside JSON strings are escaped.
/// None (=> full parse) when the line holds zero or several distinct results.
/// Tool "errors" that are really the human (or a permission policy) saying no.
fn is_rejection_text(text: &str) -> bool {
    text.contains("doesn't want to proceed")
        || text.contains("doesn't want to take this action")
        || text.contains("Permission for this action was denied")
        || text.contains("interrupted by user")
        || text.contains("user rejected")
        || text.contains("User rejected")
        || text.contains("was rejected by the user")
}

fn fast_tool_result(line: &str) -> Option<(&str, bool)> {
    const KEY: &str = "\"tool_use_id\":\"";
    let mut found: Option<&str> = None;
    let mut from = 0;
    while let Some(rel) = line[from..].find(KEY) {
        let start = from + rel + KEY.len();
        let end = start + line[start..].find('"')?;
        let id = &line[start..end];
        match found {
            Some(prev) if prev != id => return None,
            _ => found = Some(id),
        }
        from = end;
    }
    let id = found?;
    let is_error = line.contains("\"is_error\":true") || line.contains("\"is_error\": true");
    Some((id, is_error))
}

/// Top-level `"timestamp":"..."` of a raw JSONL line (last structural occurrence, which is
/// the record's own stamp in Claude Code's field order).
fn fast_timestamp(line: &str) -> Option<DateTime<Utc>> {
    const KEY: &str = "\"timestamp\":\"";
    let pos = line.rfind(KEY)? + KEY.len();
    let end = pos + line[pos..].find('"')?;
    parse_timestamp_str(&line[pos..end])
}

/// True when a Claude Code `user` record was typed by a human (vs. written by the harness,
/// a parent agent, a background task or an SDK driver).
fn claude_entry_is_human(val: &Value, file_is_subagent: bool) -> bool {
    if file_is_subagent || val.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) {
        return false;
    }
    if val.get("agentId").is_some_and(|v| !v.is_null()) {
        return false;
    }
    if let Some(ut) = val.get("userType").and_then(|v| v.as_str()) {
        if ut != "external" {
            return false;
        }
    }
    if let Some(kind) = val.pointer("/origin/kind").and_then(|v| v.as_str()) {
        if kind != "human" {
            return false;
        }
    }
    if let Some(src) = val.get("promptSource").and_then(|v| v.as_str()) {
        if !matches!(src, "typed" | "queued" | "pasted" | "voice" | "human") {
            return false;
        }
    }
    if let Some(origin) = val.get("turnOrigin").and_then(|v| v.as_str()) {
        if origin != "human" {
            return false;
        }
    }
    if let Some(ep) = val.get("entrypoint").and_then(|v| v.as_str()) {
        if ep.starts_with("sdk") {
            return false;
        }
    }
    true
}

fn process_claude_entry(
    val: &Value,
    ts: Option<DateTime<Utc>>,
    path: &Path,
    target_year: i32,
    metrics: &mut SessionMetrics,
    state: &mut ClaudeParseState,
) {
    if !state.label_from_cwd {
        if let Some(cwd) = val.get("cwd").and_then(|v| v.as_str()) {
            if !cwd.trim().is_empty() {
                metrics.session_label = derive_session_label(Some(cwd), path);
                metrics.cwd = Some(cwd.to_string());
                state.label_from_cwd = true;
            }
        }
    }

    let in_year = ts.is_some_and(|dt| dt.year() == target_year);
    if !in_year {
        return;
    }

    if val.get("isMeta").and_then(|v| v.as_bool()) == Some(true)
        || val.get("isCompactSummary").and_then(|v| v.as_bool()) == Some(true)
        || val
            .get("isVisibleInTranscriptOnly")
            .and_then(|v| v.as_bool())
            == Some(true)
    {
        return;
    }

    let entry_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    // Only conversation records count. Everything else (system, summary, progress,
    // snapshots, `api-request-blob` replays of the whole request, attachments...) would
    // re-count prompts and tokens that already appear in their own user/assistant record.
    if !entry_type.is_empty() && !matches!(entry_type, "user" | "assistant") {
        return;
    }

    let Some(message) = val.get("message") else {
        return;
    };

    let msg_key = message
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            val.get("requestId")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
        });

    // Records copied into a resumed/forked session are owned by the first file.
    if let Some(d) = &state.dedupe {
        let record_key = if message.get("role").and_then(|v| v.as_str()) == Some("assistant") {
            msg_key.map(|k| format!("a:{k}"))
        } else {
            val.get("uuid")
                .and_then(|v| v.as_str())
                .map(|u| format!("u:{u}"))
        };
        if let Some(k) = record_key {
            if !d.claim(k, state.file_id) {
                return;
            }
        }
    }

    if let Some(usage) = message.get("usage").and_then(|v| v.as_object()) {
        let turn_tokens = TokenTotals {
            input_tokens: usage
                .get("input_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            output_tokens: usage
                .get("output_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            cache_read_tokens: usage
                .get("cache_read_input_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            cache_creation_tokens: usage
                .get("cache_creation_input_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            unsplit_total_tokens: 0,
        };
        if turn_tokens.total_tokens() > 0 {
            if let Some(key) = msg_key {
                state
                    .usage_by_msg_id
                    .entry(key.to_string())
                    .or_default()
                    .merge_max(&turn_tokens);
            } else {
                state.unkeyed_tokens.add_assign(&turn_tokens);
            }
            metrics.has_activity = true;
        }
    }

    let role = message
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or(entry_type);

    if role == "assistant" {
        let count_turn = match msg_key {
            Some(key) => state.seen_assistant_ids.insert(key.to_string()),
            None => true,
        };
        if count_turn {
            metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
        }
        metrics.has_activity = true;
    }

    // Only text the human typed counts as a prompt: tool results, subagent briefs
    // (sidechains), SDK/automation launches and harness notifications do not.
    let is_tool_result_record = val.get("toolUseResult").is_some()
        || !claude_entry_is_human(val, metrics.prompts_not_human);

    let Some(content) = message.get("content") else {
        return;
    };

    match content {
        Value::String(text) => {
            if role == "user" {
                if !is_tool_result_record {
                    record_user_prompt(metrics, text, ts);
                }
            } else if role == "assistant" {
                record_assistant_text(metrics, text);
            }
        }
        Value::Array(blocks) => {
            let mut combined_text = String::new();
            for block in blocks {
                let btype = block.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match btype {
                    "text" => {
                        if role == "user" && is_tool_result_record {
                            continue;
                        }
                        if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                            if !t.trim().is_empty() {
                                if !combined_text.is_empty() {
                                    combined_text.push('\n');
                                }
                                combined_text.push_str(t);
                            }
                        }
                    }
                    "tool_use" => {
                        let tool_name = block
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown");
                        let input = block.get("input").unwrap_or(&Value::Null);
                        let target = extract_tool_target(tool_name, input);
                        record_tool_call(metrics, &mut state.retry, tool_name, &target, input);
                        if let Some(id) = block.get("id").and_then(|v| v.as_str()) {
                            if !id.is_empty() {
                                state.pending_tools.insert(
                                    id.to_string(),
                                    PendingTool {
                                        tool_name: tool_name.to_string(),
                                        target,
                                    },
                                );
                            }
                        }
                    }
                    "tool_result" => {
                        let use_id = block
                            .get("tool_use_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let is_error = block
                            .get("is_error")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                            && !is_rejection_text(&extract_text_content(block.get("content")));
                        if let Some(pending) = state.pending_tools.get(use_id) {
                            state.retry.record_tool_result(
                                &metrics.agent,
                                &metrics.session_label,
                                &pending.tool_name,
                                Some(&pending.target),
                                is_error,
                            );
                        } else if is_error {
                            state.retry.record_tool_result(
                                &metrics.agent,
                                &metrics.session_label,
                                "tool_result",
                                None,
                                true,
                            );
                        }
                    }
                    _ => {}
                }
            }
            if !combined_text.is_empty() {
                if role == "user" {
                    if !is_tool_result_record {
                        record_user_prompt(metrics, &combined_text, ts);
                    }
                } else if role == "assistant" {
                    record_assistant_text(metrics, &combined_text);
                }
            }
        }
        _ => {}
    }
}

struct CodexParseState {
    retry: RetryTracker,
    pending_calls: HashMap<String, PendingTool>,
    label_from_cwd: bool,
    in_tool_batch: bool,
    saw_cumulative_usage: bool,
    pre_year_cumulative: TokenTotals,
    in_year_cumulative: TokenTotals,
    incremental_tokens: TokenTotals,
    saw_response_since_last_token_event: bool,
    last_incremental_snap: Option<TokenTotals>,
    fallback_agent_messages: Vec<String>,
    fallback_user_messages: Vec<(String, Option<DateTime<Utc>>)>,
}

impl Default for CodexParseState {
    fn default() -> Self {
        Self {
            retry: RetryTracker::default(),
            pending_calls: HashMap::new(),
            label_from_cwd: false,
            in_tool_batch: false,
            saw_cumulative_usage: false,
            pre_year_cumulative: TokenTotals::default(),
            in_year_cumulative: TokenTotals::default(),
            incremental_tokens: TokenTotals::default(),
            saw_response_since_last_token_event: true,
            last_incremental_snap: None,
            fallback_agent_messages: Vec::new(),
            fallback_user_messages: Vec::new(),
        }
    }
}

fn parse_codex_jsonl(
    path: &Path,
    target_year: i32,
    deadline: Option<Instant>,
) -> Option<SessionMetrics> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let fallback_ts = extract_path_timestamp(path).or_else(|| file_mtime_utc(path));

    let mut metrics = SessionMetrics {
        agent: ProviderKind::CodexCli.label().to_string(),
        session_label: derive_session_label(None, path),
        ..SessionMetrics::default()
    };
    let mut state = CodexParseState::default();
    let mut last_ts: Option<DateTime<Utc>> = None;
    let mut prefix_buffer: Vec<Value> = Vec::new();

    for (line_no, line_res) in reader.lines().enumerate() {
        if line_no % 1024 == 1023 && deadline.is_some_and(|d| Instant::now() >= d) {
            metrics.truncated = true;
            break;
        }
        let Ok(line) = line_res else {
            metrics.skipped_lines += 1;
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            metrics.skipped_lines += 1;
            continue;
        };

        let raw_ts = extract_entry_timestamp(&val);
        if let Some(t) = raw_ts {
            if last_ts.is_none() && !prefix_buffer.is_empty() {
                for buffered in prefix_buffer.drain(..) {
                    process_codex_entry(
                        &buffered,
                        Some(t),
                        path,
                        target_year,
                        &mut metrics,
                        &mut state,
                    );
                }
            }
            last_ts = Some(t);
            process_codex_entry(&val, Some(t), path, target_year, &mut metrics, &mut state);
        } else if let Some(t) = last_ts {
            process_codex_entry(&val, Some(t), path, target_year, &mut metrics, &mut state);
        } else if prefix_buffer.len() < MAX_PREFIX_TS_BUFFER {
            prefix_buffer.push(val);
        } else {
            for buffered in prefix_buffer.drain(..) {
                process_codex_entry(
                    &buffered,
                    fallback_ts,
                    path,
                    target_year,
                    &mut metrics,
                    &mut state,
                );
            }
            last_ts = fallback_ts;
            process_codex_entry(
                &val,
                fallback_ts,
                path,
                target_year,
                &mut metrics,
                &mut state,
            );
        }
    }

    if !prefix_buffer.is_empty() {
        for buffered in prefix_buffer.drain(..) {
            process_codex_entry(
                &buffered,
                fallback_ts,
                path,
                target_year,
                &mut metrics,
                &mut state,
            );
        }
    }

    if state.saw_cumulative_usage {
        let effective = if state.pre_year_cumulative.total_tokens() > 0
            && state.in_year_cumulative.total_tokens() >= state.pre_year_cumulative.total_tokens()
        {
            state
                .in_year_cumulative
                .saturating_sub(&state.pre_year_cumulative)
        } else {
            state.in_year_cumulative
        };
        metrics.tokens.add_assign(&effective);
    } else {
        metrics.tokens.add_assign(&state.incremental_tokens);
    }

    if metrics.agent_output_chars == 0 && !state.fallback_agent_messages.is_empty() {
        let count_turns = metrics.assistant_turns == 0;
        for msg in &state.fallback_agent_messages {
            if !msg.trim().is_empty() {
                record_assistant_text(&mut metrics, msg);
                if count_turns {
                    metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
                }
            }
        }
    }
    if metrics.user_prompts == 0 && !state.fallback_user_messages.is_empty() {
        for (msg, ts) in &state.fallback_user_messages {
            record_user_prompt(&mut metrics, msg, *ts);
        }
    }

    metrics.longest_retry = state.retry.best;
    metrics.has_activity.then_some(metrics)
}

fn process_codex_entry(
    val: &Value,
    ts: Option<DateTime<Utc>>,
    path: &Path,
    target_year: i32,
    metrics: &mut SessionMetrics,
    state: &mut CodexParseState,
) {
    let top_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let payload = val.get("payload").unwrap_or(val);

    if !state.label_from_cwd && matches!(top_type, "session_meta" | "turn_context") {
        if let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()) {
            if !cwd.trim().is_empty() {
                metrics.session_label = derive_session_label(Some(cwd), path);
                metrics.cwd = Some(cwd.to_string());
                state.label_from_cwd = true;
            }
        }
    }
    if top_type == "session_meta" {
        // Subagent threads (guardian reviewers, spawned workers) and `codex exec`
        // automation get their prompts from software, not from a human at a keyboard.
        let source = payload.get("source");
        let originator = payload
            .get("originator")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let source_is_subagent =
            source.is_some_and(|v| v.is_object() && v.get("subagent").is_some());
        let source_is_exec =
            source.and_then(|v| v.as_str()) == Some("exec") || originator == "codex_exec";
        if source_is_subagent || source_is_exec {
            metrics.prompts_not_human = true;
        }
    }

    // Track pre-year cumulative baseline if a Codex session spans a year boundary.
    if top_type == "event_msg" {
        let ev_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if ev_type == "token_count" {
            let info_opt = payload
                .get("info")
                .and_then(|v| v.as_object())
                .or_else(|| payload.as_object());
            if let Some(info) = info_opt {
                if ts.is_some_and(|dt| dt.year() < target_year) {
                    if let Some(total) = info.get("total_token_usage").and_then(|v| v.as_object()) {
                        let snap = parse_codex_usage(total);
                        if snap.total_tokens() >= state.pre_year_cumulative.total_tokens() {
                            state.pre_year_cumulative = snap;
                        }
                    }
                    return;
                }
            }
        }
    }

    if ts.is_none_or(|dt| dt.year() != target_year) {
        return;
    }

    match top_type {
        "event_msg" => {
            let ev_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match ev_type {
                "token_count" => {
                    let info_opt = payload
                        .get("info")
                        .and_then(|v| v.as_object())
                        .or_else(|| payload.as_object());
                    if let Some(info) = info_opt {
                        if let Some(total) =
                            info.get("total_token_usage").and_then(|v| v.as_object())
                        {
                            let snap = parse_codex_usage(total);
                            if snap.total_tokens() >= state.in_year_cumulative.total_tokens() {
                                state.in_year_cumulative = snap;
                            }
                            state.saw_cumulative_usage = true;
                            metrics.has_activity = true;
                        } else if !state.saw_cumulative_usage {
                            if let Some(last) =
                                info.get("last_token_usage").and_then(|v| v.as_object())
                            {
                                let snap = parse_codex_usage(last);
                                let is_duplicate = !state.saw_response_since_last_token_event
                                    && state.last_incremental_snap.as_ref() == Some(&snap);
                                if snap.total_tokens() > 0 && !is_duplicate {
                                    state.incremental_tokens.add_assign(&snap);
                                    state.last_incremental_snap = Some(snap);
                                    state.saw_response_since_last_token_event = false;
                                    metrics.has_activity = true;
                                }
                            }
                        }
                    }
                }
                "agent_message" => {
                    let text = extract_text_content(
                        payload
                            .get("message")
                            .or_else(|| payload.get("text"))
                            .or_else(|| payload.get("content")),
                    );
                    if !text.trim().is_empty() {
                        state.fallback_agent_messages.push(text);
                        metrics.has_activity = true;
                    }
                }
                "user_message" => {
                    let text = extract_text_content(
                        payload
                            .get("message")
                            .or_else(|| payload.get("text"))
                            .or_else(|| payload.get("content")),
                    );
                    if !text.trim().is_empty() {
                        state.fallback_user_messages.push((text, ts));
                    }
                }
                _ => {}
            }
        }
        "response_item" => {
            state.saw_response_since_last_token_event = true;
            process_codex_item(
                payload,
                ts,
                metrics,
                &mut state.retry,
                &mut state.pending_calls,
                &mut state.in_tool_batch,
            );
        }
        "message"
        | "function_call"
        | "function_call_output"
        | "custom_tool_call"
        | "custom_tool_call_output" => {
            state.saw_response_since_last_token_event = true;
            process_codex_item(
                val,
                ts,
                metrics,
                &mut state.retry,
                &mut state.pending_calls,
                &mut state.in_tool_batch,
            );
        }
        _ => {}
    }
}

fn parse_codex_usage(map: &serde_json::Map<String, Value>) -> TokenTotals {
    let input_raw = map
        .get("input_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cached = map
        .get("cached_input_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let output = map
        .get("output_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let reasoning = map
        .get("reasoning_output_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let total_only = map
        .get("total_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let split_sum = input_raw.saturating_add(output).saturating_add(reasoning);
    if split_sum == 0 && total_only > 0 {
        TokenTotals {
            unsplit_total_tokens: total_only,
            ..TokenTotals::default()
        }
    } else {
        // In OpenAI Responses API, `output_tokens` already includes `reasoning_output_tokens`
        // (so `total_tokens == input_tokens + output_tokens`). Only add `reasoning` separately
        // if `total_tokens` is absent or explicitly larger than `input + output`.
        let effective_output = if total_only > 0 && total_only <= input_raw.saturating_add(output) {
            output
        } else {
            output.saturating_add(reasoning)
        };
        TokenTotals {
            input_tokens: input_raw.saturating_sub(cached),
            output_tokens: effective_output,
            cache_read_tokens: cached,
            cache_creation_tokens: 0,
            unsplit_total_tokens: 0,
        }
    }
}

fn process_codex_item(
    item: &Value,
    ts: Option<DateTime<Utc>>,
    metrics: &mut SessionMetrics,
    retry: &mut RetryTracker,
    pending_calls: &mut HashMap<String, PendingTool>,
    in_tool_batch: &mut bool,
) {
    let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match item_type {
        "message" => {
            *in_tool_batch = false;
            let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("");
            if role == "developer" || role == "system" {
                return;
            }
            let text = extract_text_content(item.get("content"));
            if role == "user" {
                record_user_prompt(metrics, &text, ts);
            } else if role == "assistant" {
                metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
                metrics.has_activity = true;
                record_assistant_text(metrics, &text);
            }
        }
        "function_call" | "custom_tool_call" => {
            if !*in_tool_batch {
                metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
                *in_tool_batch = true;
            }
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
            let raw_args = item
                .get("arguments")
                .or_else(|| item.get("input"))
                .cloned()
                .unwrap_or(Value::Null);
            let parsed_args = match &raw_args {
                Value::String(s) => {
                    serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.clone()))
                }
                other => other.clone(),
            };
            let target = extract_tool_target(name, &parsed_args);
            record_tool_call(metrics, retry, name, &target, &parsed_args);

            if let Some(call_id) = item.get("call_id").and_then(|v| v.as_str()) {
                if !call_id.is_empty() {
                    pending_calls.insert(
                        call_id.to_string(),
                        PendingTool {
                            tool_name: name.to_string(),
                            target,
                        },
                    );
                }
            }
        }
        "function_call_output" | "custom_tool_call_output" => {
            *in_tool_batch = false;
            let call_id = item.get("call_id").and_then(|v| v.as_str()).unwrap_or("");
            let output_text = match item.get("output") {
                Some(Value::String(s)) => s.clone(),
                Some(other) if !other.is_null() => serde_json::to_string(other).unwrap_or_default(),
                _ => String::new(),
            };
            let is_error = output_indicates_error(&output_text);
            if let Some(pending) = pending_calls.get(call_id) {
                retry.record_tool_result(
                    &metrics.agent,
                    &metrics.session_label,
                    &pending.tool_name,
                    Some(&pending.target),
                    is_error,
                );
            } else if is_error {
                retry.record_tool_result(
                    &metrics.agent,
                    &metrics.session_label,
                    "tool_output",
                    None,
                    true,
                );
            }
        }
        _ => {}
    }
}

fn parse_opencode_split(
    session_file: &Path,
    storage_root: &Path,
    target_year: i32,
) -> Option<SessionMetrics> {
    let raw = fs::read_to_string(session_file).ok()?;
    let meta: Value = serde_json::from_str(&raw).ok()?;
    let sid = meta.get("id").and_then(|v| v.as_str())?;
    let dir = meta.get("directory").and_then(|v| v.as_str());
    let fallback_ts = parse_timestamp(meta.pointer("/time/created"))
        .or_else(|| parse_timestamp(meta.get("createdAt")))
        .or_else(|| parse_timestamp(meta.get("created_at")))
        .or_else(|| parse_timestamp(meta.pointer("/time/updated")))
        .or_else(|| file_mtime_utc(session_file));

    let mut metrics = SessionMetrics {
        agent: ProviderKind::OpenCode.label().to_string(),
        session_label: derive_session_label(dir, session_file),
        cwd: dir.map(str::to_string),
        ..SessionMetrics::default()
    };
    let mut retry = RetryTracker::default();

    let msg_dir = storage_root.join("message").join(sid);
    let part_root = storage_root.join("part");
    if msg_dir.is_dir() {
        let mut msg_files: Vec<PathBuf> = WalkDir::new(&msg_dir)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .collect();
        msg_files.sort();

        for mpath in msg_files {
            let Ok(mraw) = fs::read_to_string(&mpath) else {
                continue;
            };
            let Ok(msg) = serde_json::from_str::<Value>(&mraw) else {
                metrics.skipped_lines += 1;
                continue;
            };
            ingest_opencode_message(
                &msg,
                Some(&part_root),
                fallback_ts,
                target_year,
                &mut metrics,
                &mut retry,
            );
        }
    }

    metrics.longest_retry = retry.best;
    metrics.has_activity.then_some(metrics)
}

fn parse_opencode_file(path: &Path, target_year: i32) -> Option<SessionMetrics> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let fallback_ts = file_mtime_utc(path);
    let mut metrics = SessionMetrics {
        agent: ProviderKind::OpenCode.label().to_string(),
        session_label: derive_session_label(None, path),
        ..SessionMetrics::default()
    };
    let mut retry = RetryTracker::default();

    if ext == "json" {
        let raw = fs::read_to_string(path).ok()?;
        let val: Value = serde_json::from_str(&raw).ok()?;
        let messages = val.get("messages").and_then(|v| v.as_array())?;
        let cwd = val
            .get("directory")
            .or_else(|| val.get("cwd"))
            .and_then(|v| v.as_str());
        if cwd.is_some() {
            metrics.session_label = derive_session_label(cwd, path);
            metrics.cwd = cwd.map(str::to_string);
        }
        let earliest_msg_ts = messages.iter().find_map(extract_entry_timestamp);
        let sess_ts = parse_timestamp(
            val.pointer("/time/created")
                .or_else(|| val.get("createdAt"))
                .or_else(|| val.get("created_at"))
                .or_else(|| val.get("startTime")),
        )
        .or(earliest_msg_ts)
        .or_else(|| {
            parse_timestamp(
                val.pointer("/time/updated")
                    .or_else(|| val.get("updatedAt"))
                    .or_else(|| val.get("updated_at")),
            )
        })
        .or(fallback_ts);

        let mut last_ts = sess_ts;
        for msg in messages {
            if let Some(t) = extract_entry_timestamp(msg) {
                last_ts = Some(t);
            }
            ingest_opencode_message(msg, None, last_ts, target_year, &mut metrics, &mut retry);
        }
    } else if ext == "jsonl" {
        let file = File::open(path).ok()?;
        let reader = BufReader::new(file);
        let mut last_ts: Option<DateTime<Utc>> = None;
        let mut prefix_buffer: Vec<Value> = Vec::new();
        for line_res in reader.lines() {
            let Ok(line) = line_res else {
                metrics.skipped_lines += 1;
                continue;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                metrics.skipped_lines += 1;
                continue;
            };
            let raw_ts = extract_entry_timestamp(&msg);
            if let Some(t) = raw_ts {
                if last_ts.is_none() && !prefix_buffer.is_empty() {
                    for buffered in prefix_buffer.drain(..) {
                        ingest_opencode_message(
                            &buffered,
                            None,
                            Some(t),
                            target_year,
                            &mut metrics,
                            &mut retry,
                        );
                    }
                }
                last_ts = Some(t);
                ingest_opencode_message(&msg, None, Some(t), target_year, &mut metrics, &mut retry);
            } else if let Some(t) = last_ts {
                ingest_opencode_message(&msg, None, Some(t), target_year, &mut metrics, &mut retry);
            } else if prefix_buffer.len() < MAX_PREFIX_TS_BUFFER {
                prefix_buffer.push(msg);
            } else {
                for buffered in prefix_buffer.drain(..) {
                    ingest_opencode_message(
                        &buffered,
                        None,
                        fallback_ts,
                        target_year,
                        &mut metrics,
                        &mut retry,
                    );
                }
                last_ts = fallback_ts;
                ingest_opencode_message(
                    &msg,
                    None,
                    fallback_ts,
                    target_year,
                    &mut metrics,
                    &mut retry,
                );
            }
        }
        if !prefix_buffer.is_empty() {
            for buffered in prefix_buffer.drain(..) {
                ingest_opencode_message(
                    &buffered,
                    None,
                    fallback_ts,
                    target_year,
                    &mut metrics,
                    &mut retry,
                );
            }
        }
    }

    metrics.longest_retry = retry.best;
    metrics.has_activity.then_some(metrics)
}

fn ingest_opencode_message(
    msg: &Value,
    part_root: Option<&Path>,
    fallback_ts: Option<DateTime<Utc>>,
    target_year: i32,
    metrics: &mut SessionMetrics,
    retry: &mut RetryTracker,
) {
    let ts = extract_entry_timestamp(msg).or(fallback_ts);
    if ts.is_none_or(|dt| dt.year() != target_year) {
        return;
    }

    let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
    if role == "assistant" {
        metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
        metrics.has_activity = true;
    }

    if let Some(toks) = msg.get("tokens").and_then(|v| v.as_object()) {
        let cache_read = toks
            .get("cache")
            .and_then(|c| c.get("read"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let cache_write = toks
            .get("cache")
            .and_then(|c| c.get("write"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let t = TokenTotals {
            input_tokens: toks.get("input").and_then(|v| v.as_u64()).unwrap_or(0),
            output_tokens: toks.get("output").and_then(|v| v.as_u64()).unwrap_or(0),
            cache_read_tokens: cache_read,
            cache_creation_tokens: cache_write,
            unsplit_total_tokens: 0,
        };
        if t.total_tokens() > 0 {
            metrics.tokens.add_assign(&t);
            metrics.has_activity = true;
        }
    }

    let content_text = extract_text_content(msg.get("content"));
    if !content_text.trim().is_empty() {
        if role == "user" {
            record_user_prompt(metrics, &content_text, ts);
        } else if role == "assistant" {
            record_assistant_text(metrics, &content_text);
        }
    }

    if let Some(parts) = msg.get("parts").and_then(|v| v.as_array()) {
        for part in parts {
            ingest_opencode_part(part, role, ts, metrics, retry);
        }
    }

    if let (Some(pr), Some(mid)) = (part_root, msg.get("id").and_then(|v| v.as_str())) {
        let pdir = pr.join(mid);
        if pdir.is_dir() {
            let mut pfiles: Vec<PathBuf> = WalkDir::new(&pdir)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file())
                .map(|e| e.into_path())
                .collect();
            pfiles.sort();
            for pfile in pfiles {
                if let Ok(raw) = fs::read_to_string(&pfile) {
                    if let Ok(part) = serde_json::from_str::<Value>(&raw) {
                        ingest_opencode_part(&part, role, ts, metrics, retry);
                    }
                }
            }
        }
    }
}

fn ingest_opencode_part(
    part: &Value,
    role: &str,
    ts: Option<DateTime<Utc>>,
    metrics: &mut SessionMetrics,
    retry: &mut RetryTracker,
) {
    let ptype = part.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match ptype {
        "text" => {
            if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                if role == "user" {
                    record_user_prompt(metrics, text, ts);
                } else if role == "assistant" {
                    record_assistant_text(metrics, text);
                }
            }
        }
        "tool" | "tool-invocation" | "tool-call" | "tool_use" => {
            let tool_name = part
                .get("tool")
                .or_else(|| part.get("toolName"))
                .or_else(|| part.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("tool");
            let state = part.get("state").unwrap_or(part);
            let input = state
                .get("input")
                .or_else(|| part.get("args"))
                .or_else(|| part.get("input"))
                .unwrap_or(&Value::Null);
            let target = extract_tool_target(tool_name, input);
            record_tool_call(metrics, retry, tool_name, &target, input);
            let is_error = state
                .get("status")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("error"));
            retry.record_tool_result(
                &metrics.agent,
                &metrics.session_label,
                tool_name,
                Some(&target),
                is_error,
            );
        }
        _ => {}
    }
}

fn parse_gemini_chat(path: &Path, target_year: i32) -> Option<SessionMetrics> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let messages = val.get("messages").and_then(|v| v.as_array())?;

    let cwd = val
        .get("projectName")
        .or_else(|| val.get("cwd"))
        .and_then(|v| v.as_str());
    let earliest_msg_ts = messages.iter().find_map(extract_entry_timestamp);
    let sess_ts = parse_timestamp(val.get("startTime"))
        .or_else(|| parse_timestamp(val.get("createdAt")))
        .or_else(|| parse_timestamp(val.get("created_at")))
        .or(earliest_msg_ts)
        .or_else(|| parse_timestamp(val.get("lastUpdated")))
        .or_else(|| file_mtime_utc(path));

    let mut metrics = SessionMetrics {
        agent: ProviderKind::GeminiCli.label().to_string(),
        session_label: derive_session_label(cwd, path),
        cwd: cwd.map(str::to_string),
        ..SessionMetrics::default()
    };
    let mut retry = RetryTracker::default();
    let mut last_ts = sess_ts;

    for msg in messages {
        let raw_ts = extract_entry_timestamp(msg);
        if let Some(t) = raw_ts {
            last_ts = Some(t);
        }
        let ts = raw_ts.or(last_ts);
        if ts.is_none_or(|dt| dt.year() != target_year) {
            continue;
        }

        let mtype = msg
            .get("type")
            .or_else(|| msg.get("role"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let is_assistant = matches!(mtype, "gemini" | "model" | "assistant");
        if is_assistant {
            metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
            metrics.has_activity = true;
        }

        if let Some(toks) = msg.get("tokens").and_then(|v| v.as_object()) {
            let input = toks.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
            let cached = toks.get("cached").and_then(|v| v.as_u64()).unwrap_or(0);
            let output = toks.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
            let thoughts = toks.get("thoughts").and_then(|v| v.as_u64()).unwrap_or(0);
            let total_only = toks.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
            let t = if input + output + thoughts == 0 && total_only > 0 {
                TokenTotals {
                    unsplit_total_tokens: total_only,
                    ..TokenTotals::default()
                }
            } else {
                TokenTotals {
                    input_tokens: input.saturating_sub(cached),
                    output_tokens: output.saturating_add(thoughts),
                    cache_read_tokens: cached,
                    cache_creation_tokens: 0,
                    unsplit_total_tokens: 0,
                }
            };
            if t.total_tokens() > 0 {
                metrics.tokens.add_assign(&t);
                metrics.has_activity = true;
            }
        }

        let text = extract_text_content(msg.get("content"));
        if mtype == "user" {
            record_user_prompt(&mut metrics, &text, ts);
        } else if is_assistant {
            record_assistant_text(&mut metrics, &text);
        }

        if let Some(tool_calls) = msg.get("toolCalls").and_then(|v| v.as_array()) {
            for tc in tool_calls {
                let name = tc.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                let args = tc.get("args").unwrap_or(&Value::Null);
                let target = extract_tool_target(name, args);
                record_tool_call(&mut metrics, &mut retry, name, &target, args);
                let is_error = tc
                    .get("status")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("error"));
                retry.record_tool_result(
                    &metrics.agent,
                    &metrics.session_label,
                    name,
                    Some(&target),
                    is_error,
                );
            }
        }
    }

    metrics.longest_retry = retry.best;
    metrics.has_activity.then_some(metrics)
}

#[derive(Default)]
struct AntigravityParseState {
    retry: RetryTracker,
    pending_queue: Vec<PendingTool>,
}

fn parse_antigravity_jsonl(
    path: &Path,
    target_year: i32,
    deadline: Option<Instant>,
) -> Option<SessionMetrics> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let fallback_ts = file_mtime_utc(path);

    // Derive session label from brain/<conv-id>/.system_generated/logs/transcript.jsonl
    let conv_label = path
        .parent() // logs
        .and_then(|p| p.parent()) // .system_generated
        .and_then(|p| p.parent()) // <conv-id>
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.chars().take(12).collect::<String>())
        .unwrap_or_else(|| "antigravity".to_string());

    let mut metrics = SessionMetrics {
        agent: ProviderKind::Antigravity.label().to_string(),
        session_label: format!("ag-{conv_label}"),
        ..SessionMetrics::default()
    };
    let mut state = AntigravityParseState::default();
    let mut last_ts: Option<DateTime<Utc>> = None;
    let mut prefix_buffer: Vec<Value> = Vec::new();

    for (line_no, line_res) in reader.lines().enumerate() {
        if line_no % 1024 == 1023 && deadline.is_some_and(|d| Instant::now() >= d) {
            metrics.truncated = true;
            break;
        }
        let Ok(line) = line_res else {
            metrics.skipped_lines += 1;
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            metrics.skipped_lines += 1;
            continue;
        };

        let raw_ts = extract_entry_timestamp(&val);
        if let Some(t) = raw_ts {
            if last_ts.is_none() && !prefix_buffer.is_empty() {
                for buffered in prefix_buffer.drain(..) {
                    process_antigravity_entry(
                        &buffered,
                        Some(t),
                        target_year,
                        &mut metrics,
                        &mut state,
                    );
                }
            }
            last_ts = Some(t);
            process_antigravity_entry(&val, Some(t), target_year, &mut metrics, &mut state);
        } else if let Some(t) = last_ts {
            process_antigravity_entry(&val, Some(t), target_year, &mut metrics, &mut state);
        } else if prefix_buffer.len() < MAX_PREFIX_TS_BUFFER {
            prefix_buffer.push(val);
        } else {
            for buffered in prefix_buffer.drain(..) {
                process_antigravity_entry(
                    &buffered,
                    fallback_ts,
                    target_year,
                    &mut metrics,
                    &mut state,
                );
            }
            last_ts = fallback_ts;
            process_antigravity_entry(&val, fallback_ts, target_year, &mut metrics, &mut state);
        }
    }

    if !prefix_buffer.is_empty() {
        for buffered in prefix_buffer.drain(..) {
            process_antigravity_entry(
                &buffered,
                fallback_ts,
                target_year,
                &mut metrics,
                &mut state,
            );
        }
    }

    metrics.longest_retry = state.retry.best;
    metrics.has_activity.then_some(metrics)
}

fn process_antigravity_entry(
    val: &Value,
    ts: Option<DateTime<Utc>>,
    target_year: i32,
    metrics: &mut SessionMetrics,
    state: &mut AntigravityParseState,
) {
    if ts.is_none_or(|dt| dt.year() != target_year) {
        return;
    }

    let step_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let source = val.get("source").and_then(|v| v.as_str()).unwrap_or("");

    match step_type {
        "SYSTEM_MESSAGE" => {}
        "USER_INPUT" => {
            let text = extract_text_content(
                val.get("content")
                    .or_else(|| val.get("text"))
                    .or_else(|| val.get("message")),
            );
            record_user_prompt(metrics, &extract_antigravity_user_request(&text), ts);
        }
        "PLANNER_RESPONSE" | "ASSISTANT_RESPONSE" | "MODEL_RESPONSE" => {
            metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
            metrics.has_activity = true;
            state.pending_queue.clear();

            let usage = val.get("usage").and_then(|v| v.as_object());
            let t = TokenTotals {
                input_tokens: val
                    .get("input_tokens")
                    .or_else(|| usage.and_then(|u| u.get("input_tokens")))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                output_tokens: val
                    .get("output_tokens")
                    .or_else(|| usage.and_then(|u| u.get("output_tokens")))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                cache_read_tokens: val
                    .get("cache_read_tokens")
                    .or_else(|| usage.and_then(|u| u.get("cache_read_tokens")))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                cache_creation_tokens: 0,
                unsplit_total_tokens: 0,
            };
            if t.total_tokens() > 0 {
                metrics.tokens.add_assign(&t);
            }

            let response_text = extract_text_content(
                val.get("content")
                    .or_else(|| val.get("response"))
                    .or_else(|| val.get("modified_response"))
                    .or_else(|| val.get("text"))
                    .or_else(|| val.get("message")),
            );
            let had_inline_text = !response_text.trim().is_empty();
            if had_inline_text {
                record_assistant_text(metrics, &response_text);
            }

            if let Some(calls) = val.get("tool_calls").and_then(|v| v.as_array()) {
                for tc in calls {
                    let name = tc.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                    let raw_args = tc.get("args").unwrap_or(&Value::Null);
                    let cleaned_args = unquote_antigravity_args(raw_args);
                    let target = extract_tool_target(name, &cleaned_args);
                    record_tool_call(metrics, &mut state.retry, name, &target, &cleaned_args);
                    state.pending_queue.push(PendingTool {
                        tool_name: name.to_string(),
                        target,
                    });

                    // In Antigravity IDE, user-facing replies are often sent via `notify_user`.
                    if !had_inline_text
                        && (name.eq_ignore_ascii_case("notify_user")
                            || name.eq_ignore_ascii_case("send_message"))
                    {
                        if let Some(msg) = cleaned_args
                            .get("Message")
                            .or_else(|| cleaned_args.get("message"))
                            .and_then(|v| v.as_str())
                        {
                            record_assistant_text(metrics, msg);
                        }
                    }
                }
            }
        }
        "GENERIC" | "TOOL_RESULT" => {
            let is_error = val
                .get("status")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("ERROR"))
                || val.get("error").is_some();
            if !state.pending_queue.is_empty() {
                let pending = state.pending_queue.remove(0);
                state.retry.record_tool_result(
                    &metrics.agent,
                    &metrics.session_label,
                    &pending.tool_name,
                    Some(&pending.target),
                    is_error,
                );
            } else if is_error {
                state.retry.record_tool_result(
                    &metrics.agent,
                    &metrics.session_label,
                    "tool_result",
                    None,
                    true,
                );
            }
        }
        _ => {
            if source.eq_ignore_ascii_case("MODEL")
                && !step_type.to_ascii_uppercase().contains("TOOL")
            {
                let text = extract_text_content(
                    val.get("content")
                        .or_else(|| val.get("response"))
                        .or_else(|| val.get("text")),
                );
                record_assistant_text(metrics, &text);
            }
        }
    }
}

/// Antigravity wraps typed text in `<USER_REQUEST>` next to injected
/// `<ADDITIONAL_METADATA>` / `<USER_SETTINGS_CHANGE>` blocks: keep only the request.
fn extract_antigravity_user_request(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if let Some(start) = lower.find("<user_request>") {
        let body_start = start + "<user_request>".len();
        // Logs truncate long inputs (~4k chars), dropping the closing tag: then stop at the
        // first injected block (metadata, settings, attached artifacts/plans).
        let end = [
            "</user_request>",
            "<additional_metadata",
            "<user_settings_change",
            "<artifact",
            "<plan",
            "<truncated",
        ]
        .iter()
        .filter_map(|m| lower[body_start..].find(m).map(|e| body_start + e))
        .min()
        .unwrap_or(raw.len());
        return raw[body_start..end].to_string();
    }
    let mut text = raw.to_string();
    for tag in [
        "ADDITIONAL_METADATA",
        "USER_SETTINGS_CHANGE",
        "EPHEMERAL_MESSAGE",
    ] {
        text = strip_xml_block(&text, tag, true);
    }
    text
}

fn unquote_antigravity_args(args: &Value) -> Value {
    match args {
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let cleaned = match v {
                    Value::String(s) => {
                        if let Ok(Value::String(inner)) = serde_json::from_str::<Value>(s) {
                            Value::String(inner)
                        } else {
                            Value::String(s.clone())
                        }
                    }
                    other => other.clone(),
                };
                out.insert(k.clone(), cleaned);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn parse_aider_history(path: &Path, target_year: i32) -> Option<SessionMetrics> {
    let raw = fs::read_to_string(path).ok()?;
    let fallback_ts = file_mtime_utc(path);

    let label = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "aider".to_string());

    let mut metrics = SessionMetrics {
        agent: ProviderKind::Aider.label().to_string(),
        session_label: label,
        ..SessionMetrics::default()
    };
    let mut retry = RetryTracker::default();

    // Find the earliest `# aider chat started at ...` timestamp as an anchor before falling back to mtime.
    let first_header_ts = raw.lines().find_map(parse_aider_header_ts);
    let mut current_ts = first_header_ts.or(fallback_ts);

    let mut user_buf = String::new();
    let mut assistant_buf = String::new();
    let mut in_user = false;
    let mut in_assistant = false;
    let mut saw_user_in_section = false;

    let flush_user = |buf: &mut String, ts: Option<DateTime<Utc>>, metrics: &mut SessionMetrics| {
        if buf.trim().is_empty() {
            buf.clear();
            return;
        }
        if ts.is_some_and(|dt| dt.year() == target_year) {
            if let Some(cleaned_cmd) = strip_aider_slash_command(buf) {
                record_user_prompt(metrics, cleaned_cmd, ts);
            }
        }
        buf.clear();
    };

    let flush_assistant =
        |buf: &mut String, ts: Option<DateTime<Utc>>, metrics: &mut SessionMetrics| {
            if buf.trim().is_empty() {
                buf.clear();
                return;
            }
            if ts.is_some_and(|dt| dt.year() == target_year) {
                metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
                record_assistant_text(metrics, buf);
            }
            buf.clear();
        };

    for line in raw.lines() {
        if let Some(header_ts) = parse_aider_header_ts(line) {
            flush_user(&mut user_buf, current_ts, &mut metrics);
            flush_assistant(&mut assistant_buf, current_ts, &mut metrics);
            in_user = false;
            in_assistant = false;
            saw_user_in_section = false;
            current_ts = Some(header_ts);
            continue;
        }

        if let Some(prompt_line) = line.strip_prefix("#### ") {
            if in_assistant {
                flush_assistant(&mut assistant_buf, current_ts, &mut metrics);
                in_assistant = false;
            }
            if !user_buf.is_empty() {
                user_buf.push('\n');
            }
            user_buf.push_str(prompt_line);
            in_user = true;
            saw_user_in_section = true;
            continue;
        }

        if let Some(status_line) = line.strip_prefix("> ") {
            if in_user {
                flush_user(&mut user_buf, current_ts, &mut metrics);
                in_user = false;
            }
            if in_assistant {
                flush_assistant(&mut assistant_buf, current_ts, &mut metrics);
                in_assistant = false;
            }
            if current_ts.is_some_and(|dt| dt.year() == target_year) {
                if let Some(edited) = status_line.trim().strip_prefix("Applied edit to ") {
                    if let Some(clean) = clean_path_candidate(edited) {
                        let input = serde_json::json!({ "file_path": edited.trim() });
                        record_tool_call(&mut metrics, &mut retry, "aider_edit", &clean, &input);
                    }
                } else if status_line.trim().starts_with("Tokens:") {
                    if let Some(toks) = parse_aider_tokens_line(status_line) {
                        metrics.tokens.add_assign(&toks);
                        metrics.has_activity = true;
                    }
                }
            }
            continue;
        }

        if in_user {
            flush_user(&mut user_buf, current_ts, &mut metrics);
            in_user = false;
            if !line.trim().is_empty() {
                assistant_buf.push_str(line);
                in_assistant = true;
            }
            continue;
        }

        if in_assistant {
            if !assistant_buf.is_empty() {
                assistant_buf.push('\n');
            }
            assistant_buf.push_str(line);
        } else if saw_user_in_section && !line.trim().is_empty() {
            assistant_buf.push_str(line);
            in_assistant = true;
        }
    }

    flush_user(&mut user_buf, current_ts, &mut metrics);
    flush_assistant(&mut assistant_buf, current_ts, &mut metrics);

    metrics.longest_retry = retry.best;
    metrics.has_activity.then_some(metrics)
}

fn parse_aider_header_ts(line: &str) -> Option<DateTime<Utc>> {
    let trimmed = line.trim();
    let rest = trimmed
        .strip_prefix("# aider chat started at ")
        .or_else(|| trimmed.strip_prefix("# Aider chat started at "))?;
    parse_timestamp_str(rest)
}

fn strip_aider_slash_command(prompt: &str) -> Option<&str> {
    let trimmed = prompt.trim();
    if !trimmed.starts_with('/') {
        return Some(trimmed);
    }
    let lower = trimmed.to_ascii_lowercase();
    for passthrough in ["/ask ", "/code ", "/architect "] {
        if lower.starts_with(passthrough) {
            let rest = trimmed[passthrough.len()..].trim();
            return (!rest.is_empty()).then_some(rest);
        }
    }
    // Pure Aider meta commands like `/add`, `/drop`, `/clear`, `/exit`, `/tokens`, `/undo`.
    None
}

fn parse_aider_tokens_line(line: &str) -> Option<TokenTotals> {
    // Example: `Tokens: 4.2k sent, 850 received. Cost: $0.02 message, $0.02 session.`
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for win in tokens.windows(2) {
        let label = win[1].trim_matches(|c: char| !c.is_ascii_alphabetic());
        if label.eq_ignore_ascii_case("sent") {
            if let Some(n) = parse_shorthand_count(win[0]) {
                input_tokens = input_tokens.saturating_add(n);
            }
        } else if label.eq_ignore_ascii_case("received") {
            if let Some(n) = parse_shorthand_count(win[0]) {
                output_tokens = output_tokens.saturating_add(n);
            }
        }
    }
    if input_tokens > 0 || output_tokens > 0 {
        Some(TokenTotals {
            input_tokens,
            output_tokens,
            ..TokenTotals::default()
        })
    } else {
        None
    }
}

fn parse_shorthand_count(raw: &str) -> Option<u64> {
    let cleaned = raw.trim().trim_matches(',').replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    if let Some(num) = lower.strip_suffix('k') {
        num.parse::<f64>()
            .ok()
            .map(|v| (v * 1_000.0).round() as u64)
    } else if let Some(num) = lower.strip_suffix('m') {
        num.parse::<f64>()
            .ok()
            .map(|v| (v * 1_000_000.0).round() as u64)
    } else {
        lower.parse::<u64>().ok()
    }
}

fn parse_cline_roo_task(
    provider: ProviderKind,
    task_dir: &Path,
    target_year: i32,
) -> Option<SessionMetrics> {
    let task_id = task_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("task");
    let dir_ts = task_id.parse::<i64>().ok().and_then(timestamp_from_i64);

    let prefix = match provider {
        ProviderKind::Cline => "cline",
        ProviderKind::RooCode => "roo",
        _ => "task",
    };
    let mut metrics = SessionMetrics {
        agent: provider.label().to_string(),
        session_label: format!("{prefix}-{}", task_id.chars().take(12).collect::<String>()),
        ..SessionMetrics::default()
    };
    let mut retry = RetryTracker::default();

    let ui_path = task_dir.join("ui_messages.json");
    let api_path = task_dir.join("api_conversation_history.json");

    let mut earliest_ui_ts: Option<DateTime<Utc>> = None;
    let mut ui_user_prompts: Vec<(String, Option<DateTime<Utc>>)> = Vec::new();
    let mut ui_assistant_texts: Vec<String> = Vec::new();

    if ui_path.is_file()
        && ui_path
            .metadata()
            .map(|m| m.len() <= MAX_CLINE_JSON_BYTES)
            .unwrap_or(false)
    {
        let ui_fallback = dir_ts.or_else(|| file_mtime_utc(&ui_path));
        if let Ok(raw) = fs::read_to_string(&ui_path) {
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) {
                for item in &items {
                    let ts = extract_entry_timestamp(item).or(ui_fallback);
                    if let Some(t) = ts {
                        if match earliest_ui_ts {
                            None => true,
                            Some(cur) => t < cur,
                        } {
                            earliest_ui_ts = Some(t);
                        }
                    }
                    if ts.is_none_or(|dt| dt.year() != target_year) {
                        continue;
                    }
                    let msg_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    let say = item.get("say").and_then(|v| v.as_str()).unwrap_or("");
                    let text = item.get("text").and_then(|v| v.as_str()).unwrap_or("");

                    if msg_type == "say" {
                        match say {
                            "api_req_started" => {
                                if let Ok(meta) = serde_json::from_str::<Value>(text) {
                                    let t = TokenTotals {
                                        input_tokens: meta
                                            .get("tokensIn")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0),
                                        output_tokens: meta
                                            .get("tokensOut")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0),
                                        cache_read_tokens: meta
                                            .get("cacheReads")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0),
                                        cache_creation_tokens: meta
                                            .get("cacheWrites")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0),
                                        unsplit_total_tokens: 0,
                                    };
                                    if t.total_tokens() > 0 {
                                        metrics.tokens.add_assign(&t);
                                        metrics.has_activity = true;
                                    }
                                }
                            }
                            "task" | "user_feedback" => {
                                if !text.trim().is_empty() {
                                    ui_user_prompts.push((text.to_string(), ts));
                                }
                            }
                            "text" | "completion_result" if !text.trim().is_empty() => {
                                ui_assistant_texts.push(text.to_string());
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    let mut parsed_api = false;
    if api_path.is_file()
        && api_path
            .metadata()
            .map(|m| m.len() <= MAX_CLINE_JSON_BYTES)
            .unwrap_or(false)
    {
        let anchor_ts = earliest_ui_ts
            .or(dir_ts)
            .or_else(|| file_mtime_utc(&api_path));
        if let Ok(raw) = fs::read_to_string(&api_path) {
            if let Ok(Value::Array(messages)) = serde_json::from_str::<Value>(&raw) {
                parsed_api = true;
                let mut last_ts = anchor_ts;
                for msg in &messages {
                    if let Some(t) = extract_entry_timestamp(msg) {
                        last_ts = Some(t);
                    }
                    let ts = last_ts;
                    if ts.is_none_or(|dt| dt.year() != target_year) {
                        continue;
                    }
                    let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
                    match role {
                        "user" => {
                            let text = extract_text_content(msg.get("content"));
                            if let Some(cleaned) = clean_cline_user_text(&text) {
                                record_user_prompt(&mut metrics, &cleaned, ts);
                            }
                        }
                        "assistant" => {
                            metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
                            metrics.has_activity = true;
                            if let Some(Value::Array(blocks)) = msg.get("content") {
                                let mut combined = String::new();
                                for block in blocks {
                                    let btype =
                                        block.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                    match btype {
                                        "text" => {
                                            if let Some(t) =
                                                block.get("text").and_then(|v| v.as_str())
                                            {
                                                if !t.trim().is_empty() {
                                                    if !combined.is_empty() {
                                                        combined.push('\n');
                                                    }
                                                    combined.push_str(t);
                                                }
                                            }
                                        }
                                        "tool_use" => {
                                            let tool_name = block
                                                .get("name")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("tool");
                                            let input = block.get("input").unwrap_or(&Value::Null);
                                            let target = extract_tool_target(tool_name, input);
                                            record_tool_call(
                                                &mut metrics,
                                                &mut retry,
                                                tool_name,
                                                &target,
                                                input,
                                            );
                                        }
                                        _ => {}
                                    }
                                }
                                if !combined.is_empty() {
                                    record_assistant_text(&mut metrics, &combined);
                                }
                            } else {
                                let text = extract_text_content(msg.get("content"));
                                record_assistant_text(&mut metrics, &text);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    if !parsed_api || (metrics.user_prompts == 0 && metrics.assistant_turns == 0) {
        for (prompt, ts) in ui_user_prompts {
            record_user_prompt(&mut metrics, &prompt, ts);
        }
        for reply in ui_assistant_texts {
            metrics.assistant_turns = metrics.assistant_turns.saturating_add(1);
            record_assistant_text(&mut metrics, &reply);
        }
    }

    metrics.longest_retry = retry.best;
    metrics.has_activity.then_some(metrics)
}

fn clean_cline_user_text(raw: &str) -> Option<String> {
    let mut text = unwrap_xml_tag(raw, "task");
    text = unwrap_xml_tag(&text, "feedback");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Skip Cline/Roo synthetic tool-output messages wrapped in `[tool_name for ...] Result:`
    if trimmed.starts_with('[') && trimmed.contains("] Result:") {
        return None;
    }
    Some(trimmed.to_string())
}

// ============================================================================
// Metric Recording & Text Forensics
// ============================================================================

const MAX_TYPED_PROMPT_CHARS: usize = 1_200;

fn record_user_prompt(metrics: &mut SessionMetrics, text: &str, ts: Option<DateTime<Utc>>) {
    if metrics.prompts_not_human {
        // Still evidence of a live session, but not a human prompt.
        if !text.trim().is_empty() {
            metrics.has_activity = true;
        }
        return;
    }
    let cleaned = sanitize_human_prompt(text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return;
    }

    metrics.has_activity = true;
    metrics.user_prompts = metrics.user_prompts.saturating_add(1);
    // Almost nobody types 1,200+ characters into a prompt box: anything longer is a paste
    // (logs, specs, code). Count at most this much as typed, and classify only it.
    let typed: String = trimmed.chars().take(MAX_TYPED_PROMPT_CHARS).collect();
    metrics.human_prompt_chars = metrics
        .human_prompt_chars
        .saturating_add(typed.chars().count() as u64);
    let trimmed = typed.as_str();

    let lower = normalize_quotes_lower(trimmed);
    let is_polite = POLITE_CUES
        .iter()
        .any(|(cue, prefix_only)| contains_cue(&lower, cue, *prefix_only));
    let is_rage = RAGE_CUES
        .iter()
        .any(|(cue, prefix_only)| contains_cue(&lower, cue, *prefix_only));

    if is_polite {
        metrics.polite_prompts = metrics.polite_prompts.saturating_add(1);
    }
    if is_rage {
        metrics.rage_prompts = metrics.rage_prompts.saturating_add(1);
    }
    if is_all_caps_prompt(trimmed) {
        metrics.all_caps_prompts = metrics.all_caps_prompts.saturating_add(1);
    }

    if let Some(dt) = ts {
        let idx = (dt.month().saturating_sub(1) as usize).min(11);
        metrics.monthly[idx].prompts = metrics.monthly[idx].prompts.saturating_add(1);
        if is_polite {
            metrics.monthly[idx].polite = metrics.monthly[idx].polite.saturating_add(1);
        }
        if is_rage {
            metrics.monthly[idx].rage = metrics.monthly[idx].rage.saturating_add(1);
        }
    }
}

fn sanitize_human_prompt(raw: &str) -> String {
    let trimmed_raw = raw.trim();
    if trimmed_raw.is_empty() {
        return String::new();
    }

    let raw_lower = trimmed_raw.to_ascii_lowercase();
    if raw_lower.starts_with("the following is a <system_message>")
        || raw_lower.starts_with(
            "this session is being continued from a previous conversation that ran out of context",
        )
        || raw_lower.starts_with(
            "caveat: the messages below were generated by the user while running local commands",
        )
        || raw_lower.starts_with("<task-notification")
        || raw_lower.starts_with("[system]")
        || raw_lower.starts_with("the following is the codex agent history")
        || raw_lower.starts_with(">>> transcript")
        || raw_lower.starts_with("<user_shell_command")
        || raw_lower.starts_with("base directory for this skill:")
    {
        return String::new();
    }

    let mut text = trimmed_raw.to_string();
    const HARNESS_XML_TAGS: &[&str] = &[
        "system-reminder",
        "system_message",
        "system-message",
        "command-message",
        "command-name",
        "command-args",
        "local-command-stdout",
        "local-command-stderr",
        "local-command-caveat",
        "task-notification",
        "environment_context",
        "environment_details",
        "instructions",
        "permissions instructions",
        "collaboration_mode",
        "skills_instructions",
        "turn_aborted",
        "ide_opened_file",
        "ide_selection",
        "user-prompt-submit-hook",
        "pasted_content",
        "pasted-content",
        "bash-input",
        "bash-stdout",
        "bash-stderr",
        "teammate-message",
        "channel-message",
        "user_instructions",
        "user_shell_command",
        "additional_metadata",
        "user_settings_change",
        "ephemeral_message",
        "attached_files",
        "file_attachment",
        "document",
        "hook_output",
        "subagent_notification",
    ];
    for tag in HARNESS_XML_TAGS {
        text = strip_xml_block(&text, tag, true);
    }

    let mut kept_lines = Vec::new();
    for line in text.lines() {
        let lt = line.trim();
        if lt.is_empty() {
            continue;
        }
        let ll = lt.to_ascii_lowercase();
        if ll.starts_with("[request interrupted by user")
            || ll.starts_with("# agents.md instructions for ")
            || ll.starts_with("caveat: the messages below were generated by the user")
            || ll.starts_with("[image #")
            || ll.starts_with("[pasted text #")
            || ll.starts_with("[image: source:")
        {
            continue;
        }
        kept_lines.push(lt);
    }
    kept_lines.join("\n")
}

fn strip_xml_block(input: &str, tag: &str, strip_if_unclosed: bool) -> String {
    let open_prefix = format!("<{}", tag.to_ascii_lowercase());
    let close_marker = format!("</{}>", tag.to_ascii_lowercase());
    let mut current = input.to_string();
    let mut search_from = 0usize;

    loop {
        if search_from >= current.len() {
            break;
        }
        let lower = current.to_ascii_lowercase();
        let Some(rel) = lower[search_from..].find(&open_prefix) else {
            break;
        };
        let start = search_from + rel;
        let after = start + open_prefix.len();
        let next_byte = lower.as_bytes().get(after).copied();
        let valid_boundary = matches!(
            next_byte,
            Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'/')
        );
        if !valid_boundary {
            search_from = after;
            continue;
        }
        let Some(open_gt_rel) = lower[after..].find('>') else {
            if strip_if_unclosed {
                current.truncate(start);
            }
            break;
        };
        let open_end = after + open_gt_rel + 1;
        // Self-closing tag like `<system-reminder/>`
        if open_end >= 2 && lower.as_bytes()[open_end - 2] == b'/' {
            current.replace_range(start..open_end, "");
            search_from = start;
            continue;
        }
        if let Some(close_rel) = lower[open_end..].find(&close_marker) {
            let end = open_end + close_rel + close_marker.len();
            current.replace_range(start..end, "");
            search_from = start;
        } else if strip_if_unclosed {
            current.truncate(start);
            break;
        } else {
            search_from = open_end;
        }
    }

    current
}

fn unwrap_xml_tag(input: &str, tag: &str) -> String {
    let open_prefix = format!("<{}", tag.to_ascii_lowercase());
    let close_marker = format!("</{}>", tag.to_ascii_lowercase());
    let mut current = input.to_string();
    let mut search_from = 0usize;

    loop {
        if search_from >= current.len() {
            break;
        }
        let lower = current.to_ascii_lowercase();
        let Some(rel) = lower[search_from..].find(&open_prefix) else {
            break;
        };
        let start = search_from + rel;
        let after = start + open_prefix.len();
        let next_byte = lower.as_bytes().get(after).copied();
        if !matches!(next_byte, Some(b'>') | Some(b' ') | Some(b'\t')) {
            search_from = after;
            continue;
        }
        let Some(gt_rel) = lower[after..].find('>') else {
            break;
        };
        let open_end = after + gt_rel + 1;
        current.replace_range(start..open_end, "");
        search_from = start;
    }

    loop {
        let lower = current.to_ascii_lowercase();
        let Some(pos) = lower.find(&close_marker) else {
            break;
        };
        current.replace_range(pos..pos + close_marker.len(), "");
    }

    current
}

fn record_assistant_text(metrics: &mut SessionMetrics, text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    metrics.has_activity = true;
    metrics.agent_output_chars = metrics
        .agent_output_chars
        .saturating_add(trimmed.chars().count() as u64);

    let lower = normalize_quotes_lower(trimmed);
    for (needle, display) in SYCOPHANCY_PHRASES {
        let hits = count_phrase_occurrences(&lower, needle);
        if hits > 0 {
            *metrics.sycophancy_counts.entry(*display).or_insert(0) += hits;
        }
    }
}

fn record_tool_call(
    metrics: &mut SessionMetrics,
    retry: &mut RetryTracker,
    tool_name: &str,
    target: &str,
    input: &Value,
) {
    let trimmed_tool = tool_name.trim();
    if trimmed_tool.is_empty() {
        return;
    }

    metrics.has_activity = true;
    *metrics
        .tool_counts
        .entry(trimmed_tool.to_string())
        .or_insert(0) += 1;
    metrics
        .observed_norm_tools
        .insert(normalize_mcp_name(trimmed_tool));

    if let Some((server, _)) = parse_mcp_tool_name(trimmed_tool) {
        metrics
            .observed_mcp_servers
            .insert(normalize_mcp_name(&server));
    }

    if is_file_edit_tool(trimmed_tool) {
        for fp in extract_edit_file_paths(trimmed_tool, input) {
            let (repo, display) = repo_relative_display(&fp, metrics.cwd.as_deref());
            *metrics
                .edited_files
                .entry(format!("{repo}\u{1}{display}"))
                .or_insert(0) += 1;
        }
    }

    // Retry loops are tracked on failed results only (see `RetryTracker`).
    let _ = (retry, target);
}

fn normalize_quotes_lower(text: &str) -> String {
    text.replace(['\u{2018}', '\u{2019}', '\u{02BC}'], "'")
        .to_ascii_lowercase()
}

fn contains_cue(lower: &str, cue: &str, prefix_only: bool) -> bool {
    let bytes = lower.as_bytes();
    let cue_len = cue.len();
    if cue_len == 0 || cue_len > lower.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = lower[start..].find(cue) {
        let pos = start + rel;
        let end = pos + cue_len;
        let cue_starts_word = cue.as_bytes()[0].is_ascii_alphanumeric();
        let cue_ends_word = cue.as_bytes()[cue_len - 1].is_ascii_alphanumeric();
        let left_ok = !cue_starts_word || pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let right_ok = !cue_ends_word
            || prefix_only
            || end == bytes.len()
            || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = pos + lower[pos..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn count_phrase_occurrences(lower: &str, phrase: &str) -> u64 {
    let bytes = lower.as_bytes();
    let plen = phrase.len();
    if plen == 0 || plen > lower.len() {
        return 0;
    }
    let mut count = 0u64;
    let mut start = 0;
    while let Some(rel) = lower[start..].find(phrase) {
        let pos = start + rel;
        let end = pos + plen;
        let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            count += 1;
            start = end;
        } else {
            start = pos + lower[pos..].chars().next().map_or(1, char::len_utf8);
        }
    }
    count
}

fn is_all_caps_prompt(text: &str) -> bool {
    let mut alpha: u64 = 0;
    let mut upper: u64 = 0;
    for ch in text.chars() {
        if ch.is_ascii_alphabetic() {
            alpha += 1;
            if ch.is_ascii_uppercase() {
                upper += 1;
            }
        }
    }
    alpha >= 12 && (upper as f64 / alpha as f64) >= 0.70
}

fn empty_quarters() -> Vec<QuarterPoliteness> {
    ["Q1", "Q2", "Q3", "Q4"]
        .into_iter()
        .map(|q| QuarterPoliteness {
            quarter: q.to_string(),
            prompts: 0,
            polite_rate_pct: 0.0,
            rage_rate_pct: 0.0,
        })
        .collect()
}

fn build_quarters(monthly: &[MonthBucket; 12]) -> Vec<QuarterPoliteness> {
    let labels = ["Q1", "Q2", "Q3", "Q4"];
    (0..4)
        .map(|q| {
            let start = q * 3;
            let prompts: u64 = monthly[start..start + 3].iter().map(|m| m.prompts).sum();
            let polite: u64 = monthly[start..start + 3].iter().map(|m| m.polite).sum();
            let rage: u64 = monthly[start..start + 3].iter().map(|m| m.rage).sum();
            let (polite_rate_pct, rage_rate_pct) = if prompts > 0 {
                (
                    round1((polite as f64 / prompts as f64) * 100.0),
                    round1((rage as f64 / prompts as f64) * 100.0),
                )
            } else {
                (0.0, 0.0)
            };
            QuarterPoliteness {
                quarter: labels[q].to_string(),
                prompts,
                polite_rate_pct,
                rage_rate_pct,
            }
        })
        .collect()
}

const MONTH_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn build_months(monthly: &[MonthBucket; 12]) -> Vec<MonthPoliteness> {
    monthly
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            let (polite_rate_pct, rage_rate_pct) = if m.prompts > 0 {
                (
                    round1((m.polite as f64 / m.prompts as f64) * 100.0),
                    round1((m.rage as f64 / m.prompts as f64) * 100.0),
                )
            } else {
                (0.0, 0.0)
            };
            MonthPoliteness {
                month: MONTH_ABBR[idx].to_string(),
                prompts: m.prompts,
                polite_rate_pct,
                rage_rate_pct,
            }
        })
        .collect()
}

/// Minimum prompts in a month before its politeness rate is trusted.
const MIN_PROMPTS_FOR_MONTH_RATE: u64 = 30;

/// The month politeness "died": the first month where rage overtook politeness after a
/// month where politeness led (a real crossover), else the sharpest real drop in the
/// polite rate (>= 5 points and >= 25% relative). Only months with enough prompts count;
/// None when the data can't support the claim.
fn compute_month_politeness_died(monthly: &[MonthBucket; 12], year: i32) -> Option<String> {
    let month_names = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];

    let eligible: Vec<(usize, f64, f64)> = monthly
        .iter()
        .enumerate()
        .filter(|(_, m)| m.prompts >= MIN_PROMPTS_FOR_MONTH_RATE)
        .map(|(idx, m)| {
            let p_rate = (m.polite as f64 / m.prompts as f64) * 100.0;
            let r_rate = (m.rage as f64 / m.prompts as f64) * 100.0;
            (idx, p_rate, r_rate)
        })
        .collect();
    if eligible.len() < 2 {
        return None;
    }

    // 1. Crossover: politeness >= rage, then rage > politeness.
    for win in eligible.windows(2) {
        let (prev, cur) = (win[0], win[1]);
        // Real crossover only: rage leads by >= 1 point (noise otherwise).
        if prev.1 >= prev.2 && cur.2 >= cur.1 + 1.0 {
            return Some(format!("{} {year}", month_names[cur.0]));
        }
    }

    // 2. Sharpest meaningful drop in the polite rate.
    let mut best: Option<(usize, f64)> = None;
    for win in eligible.windows(2) {
        let (prev, cur) = (win[0], win[1]);
        let drop = prev.1 - cur.1;
        if drop >= 5.0
            && prev.1 > 0.0
            && drop / prev.1 >= 0.25
            && best.is_none_or(|(_, d)| drop > d + 1e-9)
        {
            best = Some((cur.0, drop));
        }
    }
    best.map(|(idx, _)| format!("{} {year}", month_names[idx]))
}

// ============================================================================
// Zombie MCP Config Discovery
// ============================================================================

fn discover_configured_mcp_servers(
    config: &ScanConfig,
    home: Option<&Path>,
) -> Vec<ConfiguredMcpServer> {
    let mut found = Vec::new();
    let mut seen_norm: HashSet<String> = HashSet::new();

    if config.home_dir.is_none() {
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
            let base = PathBuf::from(dir);
            parse_json_mcps(
                &base.join("settings.json"),
                "$CLAUDE_CONFIG_DIR/settings.json",
                &mut found,
                &mut seen_norm,
            );
        }
        if let Some(dir) = std::env::var_os("CODEX_HOME") {
            let base = PathBuf::from(dir);
            parse_codex_toml_mcps(
                &base.join("config.toml"),
                "$CODEX_HOME/config.toml",
                &mut found,
                &mut seen_norm,
            );
        }
    }

    if let Some(h) = home {
        parse_claude_json_mcps(
            &h.join(".claude.json"),
            "~/.claude.json",
            &mut found,
            &mut seen_norm,
        );
        parse_json_mcps(
            &h.join(".mcp.json"),
            "~/.mcp.json",
            &mut found,
            &mut seen_norm,
        );
        parse_json_mcps(
            &h.join(".claude").join("settings.json"),
            "~/.claude/settings.json",
            &mut found,
            &mut seen_norm,
        );
        parse_codex_toml_mcps(
            &h.join(".codex").join("config.toml"),
            "~/.codex/config.toml",
            &mut found,
            &mut seen_norm,
        );
        parse_json_mcps(
            &h.join(".gemini").join("settings.json"),
            "~/.gemini/settings.json",
            &mut found,
            &mut seen_norm,
        );
    }

    // Also inspect explicit gemini_dir/settings.json if provided.
    if let Some(gdir) = &config.gemini_dir {
        let settings = gdir.join("settings.json");
        if settings.is_file() {
            parse_json_mcps(
                &settings,
                "gemini/settings.json",
                &mut found,
                &mut seen_norm,
            );
        }
    }

    // Scan dev_roots (up to depth 2) for project `.mcp.json` files.
    for root in &config.dev_roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .max_depth(2)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                if e.file_type().is_dir() {
                    let name = e.file_name().to_str().unwrap_or("");
                    !matches!(
                        name,
                        ".git" | "node_modules" | "target" | ".venv" | "dist" | "build"
                    )
                } else {
                    true
                }
            })
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file() && entry.file_name().to_str() == Some(".mcp.json") {
                let p = entry.path();
                let label = p
                    .parent()
                    .and_then(|par| par.file_name())
                    .and_then(|n| n.to_str())
                    .map(|n| format!("{n}/.mcp.json"))
                    .unwrap_or_else(|| ".mcp.json".to_string());
                parse_json_mcps(p, &label, &mut found, &mut seen_norm);
            }
        }
    }

    found
}

fn parse_json_mcps(
    path: &Path,
    source_label: &str,
    out: &mut Vec<ConfiguredMcpServer>,
    seen_norm: &mut HashSet<String>,
) {
    if !path.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    if let Some(servers) = val.get("mcpServers").and_then(|v| v.as_object()) {
        collect_json_server_map(servers, source_label, out, seen_norm);
    }
}

fn parse_claude_json_mcps(
    path: &Path,
    source_label: &str,
    out: &mut Vec<ConfiguredMcpServer>,
    seen_norm: &mut HashSet<String>,
) {
    if !path.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    if let Some(servers) = val.get("mcpServers").and_then(|v| v.as_object()) {
        collect_json_server_map(servers, source_label, out, seen_norm);
    }
    if let Some(projects) = val.get("projects").and_then(|v| v.as_object()) {
        for proj_val in projects.values() {
            if let Some(servers) = proj_val.get("mcpServers").and_then(|v| v.as_object()) {
                collect_json_server_map(servers, source_label, out, seen_norm);
            }
        }
    }
}

fn collect_json_server_map(
    servers: &serde_json::Map<String, Value>,
    source_label: &str,
    out: &mut Vec<ConfiguredMcpServer>,
    seen_norm: &mut HashSet<String>,
) {
    let ordered: BTreeMap<&String, &Value> = servers.iter().collect();
    for (name, cfg) in ordered {
        let disabled = cfg
            .get("disabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || cfg
                .get("enabled")
                .and_then(|v| v.as_bool())
                .is_some_and(|e| !e);
        if disabled {
            continue;
        }
        let norm = normalize_mcp_name(name);
        if norm.is_empty() || !seen_norm.insert(norm.clone()) {
            continue;
        }
        out.push(ConfiguredMcpServer {
            server_name: name.clone(),
            normalized_name: norm,
            config_source: source_label.to_string(),
        });
    }
}

fn parse_codex_toml_mcps(
    path: &Path,
    source_label: &str,
    out: &mut Vec<ConfiguredMcpServer>,
    seen_norm: &mut HashSet<String>,
) {
    if !path.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let Ok(doc) = raw.parse::<toml::Value>() else {
        return;
    };
    let Some(servers) = doc.get("mcp_servers").and_then(|v| v.as_table()) else {
        return;
    };
    let ordered: BTreeMap<&String, &toml::Value> = servers.iter().collect();
    for (name, cfg) in ordered {
        let disabled = cfg
            .get("enabled")
            .and_then(|v| v.as_bool())
            .is_some_and(|e| !e)
            || cfg
                .get("disabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if disabled {
            continue;
        }
        let norm = normalize_mcp_name(name);
        if norm.is_empty() || !seen_norm.insert(norm.clone()) {
            continue;
        }
        out.push(ConfiguredMcpServer {
            server_name: name.clone(),
            normalized_name: norm,
            config_source: source_label.to_string(),
        });
    }
}

fn mcp_server_was_observed(
    norm_server: &str,
    observed_mcp_servers: &HashSet<String>,
    observed_norm_tools: &HashSet<String>,
) -> bool {
    if observed_mcp_servers.contains(norm_server) {
        return true;
    }
    let prefix_mcp = format!("mcp__{norm_server}__");
    let prefix_double = format!("{norm_server}__");
    let prefix_single = format!("{norm_server}_");
    let infix = format!("_{norm_server}_");

    for tool in observed_norm_tools {
        if tool == norm_server
            || tool.starts_with(&prefix_mcp)
            || tool.starts_with(&prefix_double)
            || tool.starts_with(&prefix_single)
            || tool.contains(&infix)
            || (norm_server.len() >= 4 && tool.contains(norm_server))
        {
            return true;
        }
    }
    false
}

// ============================================================================
// Tool, Path, Timestamp & Formatting Utilities
// ============================================================================

fn normalize_mcp_name(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .replace(['-', ' ', '.'], "_")
}

fn parse_mcp_tool_name(tool_name: &str) -> Option<(String, String)> {
    let trimmed = tool_name.trim();
    let rest = trimmed.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    if !server.is_empty() && !tool.is_empty() {
        Some((server.to_string(), tool.to_string()))
    } else {
        None
    }
}

fn is_file_edit_tool(tool_name: &str) -> bool {
    matches!(
        tool_name.trim().to_ascii_lowercase().as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "edit_file"
            | "write_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "apply_patch"
            | "write_to_file"
            | "notebookedit"
            | "replace_in_file"
            | "apply_diff"
            | "insert_content"
            | "search_and_replace"
            | "patch_file"
            | "create_file"
            | "update_file"
            | "str_replace_editor"
            | "aider_edit"
    )
}

fn extract_edit_file_paths(tool_name: &str, input: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    let lower_tool = tool_name.trim().to_ascii_lowercase();

    if lower_tool == "apply_patch" {
        let patch_text = input.as_str().or_else(|| {
            input.as_object().and_then(|obj| {
                obj.get("patch")
                    .or_else(|| obj.get("input"))
                    .or_else(|| obj.get("command"))
                    .and_then(|v| v.as_str())
            })
        });
        if let Some(patch) = patch_text {
            for line in patch.lines() {
                let trimmed = line.trim();
                for prefix in &[
                    "*** Update File: ",
                    "*** Add File: ",
                    "*** Delete File: ",
                    "+++ b/",
                ] {
                    if let Some(rest) = trimmed.strip_prefix(prefix) {
                        if let Some(clean) = clean_path_candidate(rest) {
                            paths.push(clean);
                        }
                    }
                }
            }
        }
    }

    if paths.is_empty() {
        if let Some(obj) = input.as_object() {
            for key in &[
                "file_path",
                "path",
                "Path",
                "TargetFile",
                "AbsolutePath",
                "notebook_path",
                "file",
            ] {
                if let Some(raw) = obj.get(*key).and_then(|v| v.as_str()) {
                    if let Some(clean) = clean_path_candidate(raw) {
                        paths.push(clean);
                        break;
                    }
                }
            }
        }
    }

    paths
}

/// Validates a tool-supplied file path and normalizes it to forward slashes
/// (full path kept; see `repo_relative_display` for what gets shown).
fn clean_path_candidate(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace('\\', "/");
    if trimmed.is_empty()
        || trimmed.len() > 260
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains("://")
        || trimmed.contains('*')
        || trimmed.contains('?')
        || trimmed.contains('<')
        || trimmed.contains('>')
        || trimmed.contains('|')
    {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "/dev/null" | "dev/null" | "nul" | "null" | "con" | "prn" | "." | ".." | "/"
    ) {
        return None;
    }

    // Filter out agent-internal scratch, transcript, and plan metadata paths.
    for internal_marker in [
        "/.gemini/antigravity",
        "/.claude/plans/",
        "/.claude/projects/",
        "/.claude/todos/",
        "/.codex/sessions/",
        "/.codex/archived_sessions/",
        "/.system_generated/",
    ] {
        if lower.contains(internal_marker) {
            return None;
        }
    }

    let parts: Vec<&str> = trimmed
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.is_empty() {
        return None;
    }

    let last = *parts.last()?;
    if last.is_empty()
        || last.len() > 100
        || last.ends_with(':')
        || last.starts_with("--")
        || (last.starts_with('-') && last.len() <= 3)
        || last.eq_ignore_ascii_case("nul")
        || last.eq_ignore_ascii_case("null")
    {
        return None;
    }

    Some(trimmed)
}

fn is_absolute_like(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/')
        || p.starts_with('~')
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// Lowercased comparison key: `C:\dev\x` and `/c/dev/x` both -> `c:/dev/x`.
fn path_cmp_key(p: &str) -> String {
    let mut s = p
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let b = s.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b'/' {
        s = format!("{}:{}", &s[1..2], &s[2..]);
    }
    if let Some(rest) = s.strip_prefix("/mnt/") {
        if rest.len() >= 2 && rest.as_bytes()[1] == b'/' {
            s = format!("{}:{}", &rest[..1], &rest[1..]);
        }
    }
    s
}

/// (repo name, repo-relative display path) for an edited file.
fn repo_relative_display(path: &str, cwd: Option<&str>) -> (String, String) {
    let repo = cwd
        .and_then(|c| {
            c.replace('\\', "/")
                .split('/')
                .rfind(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let norm = path.replace('\\', "/");
    if !is_absolute_like(&norm) {
        let rel = norm.trim_start_matches("./");
        return (repo, last_components(rel, 4));
    }
    if let Some(c) = cwd {
        let ck = path_cmp_key(c);
        let pk = path_cmp_key(&norm);
        if !ck.is_empty() && pk.starts_with(&ck) && pk.as_bytes().get(ck.len()) == Some(&b'/') {
            // Same byte offsets after normalization except the MSYS/WSL drive rewrite; slice
            // the tail by component count instead to stay safe.
            let tail_components = pk[ck.len() + 1..]
                .split('/')
                .filter(|s| !s.is_empty())
                .count();
            return (repo, last_components(&norm, tail_components.clamp(1, 4)));
        }
    }
    // Outside the session's repo: show the last two components only.
    (String::new(), last_components(&norm, 2))
}

fn extract_tool_target(tool_name: &str, input: &Value) -> String {
    if let Some(obj) = input.as_object() {
        for key in &[
            "command",
            "cmd",
            "CommandLine",
            "file_path",
            "path",
            "Path",
            "TargetFile",
            "AbsolutePath",
            "pattern",
            "query",
            "url",
            "description",
            "prompt",
        ] {
            if let Some(val) = obj.get(*key).and_then(|v| v.as_str()) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return short_preview(trimmed, 80);
                }
            }
        }
        if let Some(arr) = obj.get("command").and_then(|v| v.as_array()) {
            let parts: Vec<&str> = arr.iter().filter_map(|v| v.as_str()).collect();
            if !parts.is_empty() {
                if parts.len() >= 3 && (parts[1] == "-lc" || parts[1] == "-c") {
                    return short_preview(parts[2], 80);
                }
                return short_preview(&parts.join(" "), 80);
            }
        }
    } else if let Some(s) = input.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return short_preview(trimmed, 80);
        }
    }
    tool_name.to_string()
}

fn extract_text_content(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => {
            let mut out = String::new();
            for item in items {
                if let Some(obj) = item.as_object() {
                    if obj.get("thought").and_then(|v| v.as_bool()) == Some(true) {
                        continue;
                    }
                    let btype = obj
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if matches!(
                        btype.as_str(),
                        "tool_result"
                            | "tool_use"
                            | "tool_call"
                            | "function_call"
                            | "function_call_output"
                            | "thinking"
                            | "reasoning"
                            | "image"
                            | "input_image"
                            | "document"
                    ) {
                        continue;
                    }
                }
                let piece = item
                    .as_str()
                    .or_else(|| item.get("text").and_then(|v| v.as_str()))
                    .or_else(|| item.get("output_text").and_then(|v| v.as_str()));
                if let Some(t) = piece {
                    if !t.trim().is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(t);
                    }
                }
            }
            out
        }
        _ => String::new(),
    }
}

fn output_indicates_error(output: &str) -> bool {
    let head: String = output.chars().take(400).collect();
    if head.starts_with("Error:")
        || head.starts_with("error:")
        || output.contains("\"is_error\":true")
        || output.contains("\"is_error\": true")
    {
        return true;
    }
    for marker in [
        "\"exit_code\":",
        "\"exit_code\": ",
        "Exit code:",
        "Process exited with code",
        "exit status",
    ] {
        let mut from = 0;
        while let Some(rel) = output[from..].find(marker) {
            let pos = from + rel + marker.len();
            let rest = output[pos..].trim_start();
            let digits: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            if let Ok(code) = digits.parse::<i64>() {
                return code != 0;
            }
            from = pos;
        }
    }
    false
}

fn normalize_target_key(target: &str) -> String {
    let collapsed: String = target
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    collapsed.chars().take(80).collect()
}

/// Tools and shell commands that wait or poll: repeating them is not a retry loop.
fn is_wait_or_poll(tool_name: &str, target: &str) -> bool {
    let tool = tool_name.trim().to_ascii_lowercase();
    if matches!(
        tool.as_str(),
        "bashoutput"
            | "taskoutput"
            | "killshell"
            | "monitor"
            | "wait"
            | "sleep"
            | "command_status"
            | "read_terminal"
            | "check_status"
            | "get_task_status"
            | "write_stdin"
            | "todowrite"
            | "todoread"
            | "update_plan"
    ) || tool.contains("wait")
        || tool.contains("poll")
        || tool.contains("status")
    {
        return true;
    }
    let cmd = target.trim().to_ascii_lowercase();
    if cmd.is_empty() {
        return false;
    }
    let first = cmd
        .split_whitespace()
        .find(|t| !t.contains('='))
        .unwrap_or("")
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".exe");
    if matches!(
        first,
        "sleep"
            | "timeout"
            | "watch"
            | "wait"
            | "until"
            | "while"
            | "start-sleep"
            | "ps"
            | "tasklist"
            | "jobs"
            | "pgrep"
            | "uptime"
            | "get-process"
            | "get-job"
            | "receive-job"
            | "wait-job"
    ) {
        return true;
    }
    const POLL_MARKERS: &[&str] = &[
        "sleep ",
        "start-sleep",
        "until ",
        "while ",
        "while(",
        "watch ",
        "tail -f",
        "tail -n",
        "get-content -wait",
        "--watch",
        "--follow",
        "gh run watch",
        "gh run view",
        "gh run list",
        "gh pr checks",
        "gh pr view",
        "git status",
        "docker ps",
        "kubectl get",
        "kubectl rollout status",
        "curl -s http://localhost",
        "curl -s http://127.0.0.1",
        "curl http://localhost",
        "curl -sf",
        "/health",
        "healthz",
        "systemctl status",
        "netstat",
        "lsof -i",
        "test -s ",
        "[ -s ",
        "[ -f ",
        "test -f ",
        "test-path",
    ];
    POLL_MARKERS.iter().any(|m| cmd.contains(m))
}

const SHELL_TOOL_NAMES: &[&str] = &[
    "bash",
    "shell",
    "powershell",
    "exec_command",
    "local_shell",
    "run_command",
    "run_terminal_cmd",
    "run_in_terminal",
    "execute_command",
    "terminal",
    "container.exec",
];

/// Short human label for a retried call: "cargo test", "npm run build",
/// "Edit: src/app.ts", "WebFetch". Never a full shell line or an absolute path.
fn retry_label(tool_name: &str, target: &str) -> String {
    let tool = tool_name.trim();
    let tool_lower = tool.to_ascii_lowercase();
    let target = target.trim();
    let label = if SHELL_TOOL_NAMES.contains(&tool_lower.as_str())
        || tool_lower.ends_with("shell")
        || tool_lower.contains("command")
    {
        command_label(target).unwrap_or_else(|| tool.to_string())
    } else if is_file_edit_tool(tool)
        || matches!(
            tool_lower.as_str(),
            "read" | "read_file" | "view_file" | "notebookread"
        )
    {
        match clean_path_candidate(target).map(|p| last_components(&p, 2)) {
            Some(p) => format!("{tool}: {p}"),
            None => tool.to_string(),
        }
    } else if let Some((server, t)) = parse_mcp_tool_name(tool) {
        format!("{server}: {t}")
    } else {
        tool.to_string()
    };
    let label = scrub_paths(&label);
    short_preview(&label, 48)
}

/// "cd repo && FOO=1 npx vitest run src/a.test.ts --reporter dot" -> "npx vitest".
fn command_label(cmd: &str) -> Option<String> {
    // Take the last meaningful segment of a `cd x && ...` chain.
    let segments: Vec<&str> = cmd
        .split("&&")
        .flat_map(|s| s.split(';'))
        .flat_map(|s| s.split("||"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let seg = segments
        .iter()
        .rev()
        .find(|s| {
            let f = s
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            !matches!(
                f.as_str(),
                "cd" | "pushd" | "set-location" | "export" | "set" | "source" | "." | "echo"
            )
        })
        .or(segments.first())?;
    let seg = seg.split('|').next().unwrap_or(seg);
    let tokens: Vec<String> = seg
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c| c == '"' || c == '\'' || c == '`')
                .to_string()
        })
        .filter(|t| !t.is_empty() && !is_shell_env_assignment(t))
        .collect();
    let mut iter = tokens.iter().peekable();
    // Skip wrappers.
    while let Some(t) = iter.peek() {
        let l = t.to_ascii_lowercase();
        if matches!(
            l.as_str(),
            "sudo"
                | "env"
                | "time"
                | "nohup"
                | "exec"
                | "&"
                | "call"
                | "cmd"
                | "/c"
                | "pwsh"
                | "powershell"
                | "-command"
                | "-c"
                | "bash"
                | "sh"
                | "-lc"
        ) {
            iter.next();
        } else {
            break;
        }
    }
    let prog_raw = iter.next()?;
    let prog = prog_raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(prog_raw)
        .trim_end_matches(".exe")
        .trim_end_matches(".cmd")
        .to_string();
    if prog.is_empty() || prog.len() > 32 {
        return None;
    }
    let prog_l = prog.to_ascii_lowercase();
    let rest: Vec<&String> = iter.collect();
    let first_word = |skip_flags: bool| -> Option<String> {
        rest.iter()
            .find(|t| !(skip_flags && t.starts_with('-')))
            .map(|t| t.to_string())
            .filter(|t| t.len() <= 24 && !t.contains(['/', '\\', '=', '$', '(', ')']))
    };
    const SUBCOMMAND_TOOLS: &[&str] = &[
        "cargo",
        "git",
        "go",
        "make",
        "docker",
        "kubectl",
        "pip",
        "pip3",
        "uv",
        "gh",
        "dotnet",
        "mvn",
        "gradle",
        "gradlew",
        "bun",
        "deno",
        "npx",
        "pnpx",
        "bunx",
        "poetry",
        "terraform",
        "helm",
        "rustup",
        "brew",
        "apt",
        "apt-get",
        "winget",
        "choco",
        "flutter",
        "dart",
        "swift",
        "xcodebuild",
        "mix",
        "rails",
        "bundle",
        "composer",
        "php",
        "artisan",
        "nx",
        "turbo",
        "vercel",
        "wrangler",
        "firebase",
        "supabase",
        "prisma",
        "alembic",
        "tsc",
        "eslint",
        "vitest",
        "jest",
        "pytest",
    ];
    const RUNNERS: &[&str] = &["npm", "pnpm", "yarn"];
    let label = if RUNNERS.contains(&prog_l.as_str()) {
        match first_word(true) {
            Some(sub) if sub == "run" || sub == "run-script" => {
                let script = rest
                    .iter()
                    .filter(|t| !t.starts_with('-'))
                    .nth(1)
                    .map(|t| t.to_string());
                match script {
                    Some(sc) if sc.len() <= 24 => format!("{prog} run {sc}"),
                    _ => format!("{prog} run"),
                }
            }
            Some(sub) => format!("{prog} {sub}"),
            None => prog.clone(),
        }
    } else if matches!(
        prog_l.as_str(),
        "python" | "python3" | "py" | "node" | "ruby" | "deno" | "tsx" | "ts-node"
    ) {
        match rest.iter().find(|t| !t.starts_with('-')) {
            Some(t) if t.as_str() == "-m" => prog.clone(),
            Some(script) => {
                let base = script.rsplit(['/', '\\']).next().unwrap_or(script);
                if base.len() <= 28 && !base.is_empty() {
                    format!("{prog} {base}")
                } else {
                    prog.clone()
                }
            }
            None => prog.clone(),
        }
    } else if SUBCOMMAND_TOOLS.contains(&prog_l.as_str()) {
        match first_word(true) {
            Some(sub) => format!("{prog} {sub}"),
            None => prog.clone(),
        }
    } else {
        prog.clone()
    };
    Some(label)
}

fn is_shell_env_assignment(token: &str) -> bool {
    match token.split_once('=') {
        Some((k, _)) => {
            !k.is_empty()
                && !k.starts_with('-')
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

fn last_components(path: &str, n: usize) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    if parts.len() <= n {
        parts.join("/")
    } else {
        parts[parts.len() - n..].join("/")
    }
}

fn short_preview(text: &str, max_chars: usize) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut iter = collapsed.chars();
    let taken: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

fn derive_session_label(cwd: Option<&str>, path: &Path) -> String {
    if let Some(c) = cwd {
        let norm = c.trim().replace('\\', "/");
        if let Some(last) = norm.split('/').rfind(|s| !s.is_empty()) {
            return last.to_string();
        }
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.chars().take(24).collect())
        .unwrap_or_else(|| "session".to_string())
}

fn file_mtime_utc(path: &Path) -> Option<DateTime<Utc>> {
    let mt = path.metadata().ok()?.modified().ok()?;
    Some(DateTime::<Utc>::from(mt))
}

fn extract_entry_timestamp(val: &Value) -> Option<DateTime<Utc>> {
    for key in [
        "timestamp",
        "created_at",
        "createdAt",
        "ts",
        "time",
        "date",
        "startTime",
    ] {
        if let Some(v) = val.get(key) {
            if let Some(dt) = parse_timestamp(Some(v)) {
                return Some(dt);
            }
            if let Some(obj) = v.as_object() {
                for sub in ["created", "start", "updated", "timestamp"] {
                    if let Some(dt) = parse_timestamp(obj.get(sub)) {
                        return Some(dt);
                    }
                }
            }
        }
    }
    for ptr in [
        "/payload/timestamp",
        "/payload/created_at",
        "/payload/createdAt",
        "/message/timestamp",
        "/message/created_at",
        "/message/createdAt",
        "/snapshot/timestamp",
    ] {
        if let Some(dt) = parse_timestamp(val.pointer(ptr)) {
            return Some(dt);
        }
    }
    None
}

fn extract_path_timestamp(path: &Path) -> Option<DateTime<Utc>> {
    // 1. Check filename stem for `YYYY-MM-DDTHH-MM-SS` or `YYYY-MM-DD` (e.g. Codex `rollout-2026-02-15T10-30-00-...`)
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        let bytes = stem.as_bytes();
        if bytes.len() >= 10 {
            for i in 0..=bytes.len() - 10 {
                let slice = &stem[i..i + 10];
                if slice.as_bytes()[4] == b'-' && slice.as_bytes()[7] == b'-' {
                    if let (Ok(y), Ok(m), Ok(d)) = (
                        slice[0..4].parse::<i32>(),
                        slice[5..7].parse::<u32>(),
                        slice[8..10].parse::<u32>(),
                    ) {
                        if (2020..=2100).contains(&y) {
                            if let Some(dt) = Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).single() {
                                return Some(dt);
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Check directory components for `.../YYYY/MM/DD/...`
    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    for win in comps.windows(3) {
        if win[0].len() == 4 && win[1].len() == 2 && win[2].len() == 2 {
            if let (Ok(y), Ok(m), Ok(d)) = (
                win[0].parse::<i32>(),
                win[1].parse::<u32>(),
                win[2].parse::<u32>(),
            ) {
                if (2020..=2100).contains(&y) {
                    if let Some(dt) = Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).single() {
                        return Some(dt);
                    }
                }
            }
        }
    }
    None
}

fn parse_timestamp(val: Option<&Value>) -> Option<DateTime<Utc>> {
    let v = val?;
    if let Some(s) = v.as_str() {
        return parse_timestamp_str(s);
    } else if let Some(n) = v.as_i64() {
        return timestamp_from_i64(n);
    } else if let Some(u) = v.as_u64() {
        return i64::try_from(u).ok().and_then(timestamp_from_i64);
    } else if let Some(f) = v.as_f64() {
        if f.is_finite() && f > 0.0 {
            return timestamp_from_i64(f as i64);
        }
    }
    None
}

fn parse_timestamp_str(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f%#z",
        "%Y-%m-%dT%H:%M:%S%.f%#z",
        "%Y-%m-%d %H:%M:%SZ",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(s, fmt) {
            return Some(dt.with_timezone(&Utc));
        }
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.and_utc());
        }
    }
    if let Ok(n) = s.parse::<i64>() {
        return timestamp_from_i64(n);
    }
    if let Ok(f) = s.parse::<f64>() {
        return timestamp_from_i64(f as i64);
    }
    None
}

fn timestamp_from_i64(ts: i64) -> Option<DateTime<Utc>> {
    if ts > 1_000_000_000_000_000_000 {
        // Nanoseconds
        Utc.timestamp_millis_opt(ts / 1_000_000).single()
    } else if ts > 1_000_000_000_000_000 {
        // Microseconds
        Utc.timestamp_millis_opt(ts / 1_000).single()
    } else if ts > 1_000_000_000_000 {
        // Milliseconds
        Utc.timestamp_millis_opt(ts).single()
    } else if ts > 1_000_000_000 {
        // Seconds
        Utc.timestamp_opt(ts, 0).single()
    } else {
        None
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn build_roast_line(act: &AgentTherapyAct, year: i32) -> String {
    if !act.available {
        return format!(
            "No {year} agent transcripts found — either you hand-crafted every semicolon yourself, or your AI therapy notes are hidden in another directory."
        );
    }

    if let Some(month) = &act.month_politeness_died {
        if act.sycophancy_count > 1 && !act.top_apology_phrase.is_empty() {
            return format!(
                "Politeness flatlined in {month}, while your agents said \"{}\" {} just to survive the conversation.",
                act.top_apology_phrase,
                plural(act.sycophancy_count, "time", "times")
            );
        }
        return format!(
            "Politeness officially flatlined in {month} — by the end of the year you were typing like a hostage negotiator with a failing CI build."
        );
    }

    if let Some(loop_rec) = &act.longest_retry_loop {
        if loop_rec.streak >= 3 {
            return format!(
                "{} ran `{}` {} times in a row, failing every time, hoping the universe would change its mind.",
                loop_rec.agent, loop_rec.command_or_tool, loop_rec.streak
            );
        }
    }

    if !act.zombie_mcp_servers.is_empty() && act.zombie_mcp_estimated_usd >= 0.01 {
        return format!(
            "You paid ~${:.2} in context rent for {} you configured once and never called.",
            act.zombie_mcp_estimated_usd,
            plural(
                act.zombie_mcp_servers.len() as u64,
                "zombie MCP server",
                "zombie MCP servers"
            )
        );
    }

    if act.sycophancy_count > 1 && !act.top_apology_phrase.is_empty() {
        return format!(
            "Your coding agents hit you with \"{}\" {} across {} — couples counseling is still tax-deductible, right?",
            act.top_apology_phrase,
            plural(act.sycophancy_count, "time", "times"),
            plural(act.sessions_scanned, "session", "sessions")
        );
    }

    if let Some(top_file) = act.most_fought_over_files.first() {
        if top_file.count >= 3 {
            return format!(
                "You and your agents had {} separate custody battles over `{}`.",
                group(top_file.count),
                top_file.name
            );
        }
    }

    if act.total_user_prompts > 0 {
        return format!(
            "Across {} and {}, your agents did their best while burning roughly ${:.2} in tokens.",
            plural(act.sessions_scanned, "session", "sessions"),
            plural(act.total_user_prompts, "prompt", "prompts"),
            act.estimated_spend_usd
        );
    }
    format!(
        "Your agents worked through {} on their own — you mostly just watched.",
        plural(act.sessions_scanned, "session", "sessions")
    )
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    fn write_text(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut f = File::create(path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
    }

    #[test]
    fn analyzes_claude_codex_politeness_sycophancy_retries_files_and_zombie_mcps() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let dev_root = home.join("dev");
        let repo = dev_root.join("alpha-app");
        fs::create_dir_all(&repo).unwrap();

        // 1. Claude Code transcript (Q1 polite -> Q2 rage + all-caps, sycophancy, retry loop, file edits, MCP call)
        let claude_log = home
            .join(".claude")
            .join("projects")
            .join("alpha-app")
            .join("session-1.jsonl");
        let claude_jsonl = [
            // Malformed line must be skipped gracefully
            "{not valid json",
            // Out-of-year (2025) prompt must be ignored
            r#"{"timestamp":"2025-12-20T10:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"Please ignore this 2025 prompt"}}"#,
            // Q1 (January 2026): 3 polite prompts
            r#"{"timestamp":"2026-01-10T10:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"Could you please refactor src/auth.rs?"}}"#,
            r#"{"timestamp":"2026-01-10T10:01:00Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","usage":{"input_tokens":10000,"output_tokens":2000,"cache_read_input_tokens":5000},"content":[{"type":"text","text":"Sure! I will inspect and update it."},{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/work/alpha-app/src/auth.rs"}},{"type":"tool_use","id":"t2","name":"mcp__github__list_issues","input":{"repo":"alpha"}}]}}"#,
            r#"{"timestamp":"2026-01-10T10:02:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok","is_error":false}]}}"#,
            r#"{"timestamp":"2026-01-12T10:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"Thanks! Kindly add unit tests too."}}"#,
            r#"{"timestamp":"2026-01-14T10:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"Great job, appreciate the clean diff!"}}"#,
            // Q2 (May 2026): politeness dies -> 4 rage prompts + 1 ALL CAPS + sycophancy + 4x retry loop
            r#"{"timestamp":"2026-05-03T14:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"WTF you broke the login flow!"}}"#,
            r#"{"timestamp":"2026-05-03T14:01:00Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","usage":{"input_tokens":12000,"output_tokens":1500,"cache_read_input_tokens":4000},"content":[{"type":"text","text":"You're absolutely right, my mistake! Let me re-run tests."},{"type":"tool_use","id":"r1","name":"Bash","input":{"command":"cargo test --workspace"}}]}}"#,
            r#"{"timestamp":"2026-05-03T14:01:10Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"r1","content":"failed","is_error":true}]}}"#,
            r#"{"timestamp":"2026-05-03T14:01:20Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"You're absolutely right, I apologize for the failure."},{"type":"tool_use","id":"r2","name":"Bash","input":{"command":"cargo test --workspace"}}]}}"#,
            r#"{"timestamp":"2026-05-03T14:01:30Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"r2","content":"failed","is_error":true}]}}"#,
            r#"{"timestamp":"2026-05-03T14:01:40Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Good catch — trying once more."},{"type":"tool_use","id":"r3","name":"Bash","input":{"command":"cargo test --workspace"}}]}}"#,
            r#"{"timestamp":"2026-05-03T14:01:50Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"r3","content":"failed","is_error":true}]}}"#,
            r#"{"timestamp":"2026-05-03T14:02:00Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"You're absolutely right again."},{"type":"tool_use","id":"r4","name":"Bash","input":{"command":"cargo test --workspace"}}]}}"#,
            r#"{"timestamp":"2026-05-04T15:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"STOP HALLUCINATING FAKE APIS AND REVERT THIS"}}"#,
            r#"{"timestamp":"2026-05-05T16:00:00Z","cwd":"/work/alpha-app","type":"user","message":{"role":"user","content":"Nope, still broken. Not what I asked."}}"#,
            r#"{"timestamp":"2026-05-06T17:00:00Z","cwd":"/work/alpha-app","type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"e2","name":"Edit","input":{"file_path":"/work/alpha-app/src/auth.rs"}},{"type":"tool_use","id":"e3","name":"Write","input":{"file_path":"/work/alpha-app/src/auth.rs"}}]}}"#,
        ]
        .join("\n");
        write_text(&claude_log, &claude_jsonl);

        // 2. Codex CLI transcript (apply_patch edits + cumulative token usage + MCP tool call)
        let codex_log = home
            .join(".codex")
            .join("sessions")
            .join("2026")
            .join("rollout-1.jsonl");
        let codex_jsonl = [
            r#"{"timestamp":"2026-08-15T09:00:00Z","type":"session_meta","payload":{"id":"codex-1","cwd":"E:\\dev\\alpha-app","model":"gpt-5-codex"}}"#,
            r#"{"timestamp":"2026-08-15T09:00:05Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Please fix the parser bug"}]}}"#,
            r#"{"timestamp":"2026-08-15T09:00:10Z","type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"apply_patch","arguments":"{\"patch\":\"*** Begin Patch\\n*** Update File: src/auth.rs\\n*** End Patch\"}"}}"#,
            r#"{"timestamp":"2026-08-15T09:00:12Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"Success"}}"#,
            r#"{"timestamp":"2026-08-15T09:00:15Z","type":"response_item","payload":{"type":"function_call","call_id":"c2","name":"mcp__linear__list_issues","arguments":"{}"}}"#,
            r#"{"timestamp":"2026-08-15T09:00:20Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Sorry about that, fixed src/auth.rs!"}]}}"#,
            r#"{"timestamp":"2026-08-15T09:00:25Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":20000,"cached_input_tokens":5000,"output_tokens":3000,"reasoning_output_tokens":1000}}}}"#,
        ]
        .join("\n");
        write_text(&codex_log, &codex_jsonl);

        // 3. MCP Configs:
        //    - github (used in Claude) -> NOT zombie
        //    - linear (used in Codex) -> NOT zombie
        //    - jira (in repo .mcp.json, never used) -> ZOMBIE
        //    - slack (in ~/.codex/config.toml, never used) -> ZOMBIE
        //    - disabled-srv (disabled in config.toml) -> IGNORED
        write_text(
            &home.join(".claude.json"),
            r#"{
              "mcpServers": {
                "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] }
              }
            }"#,
        );
        write_text(
            &repo.join(".mcp.json"),
            r#"{
              "mcpServers": {
                "jira": { "command": "npx", "args": ["-y", "mcp-jira"] }
              }
            }"#,
        );
        write_text(
            &home.join(".codex").join("config.toml"),
            r#"
[mcp_servers.linear]
command = "npx"
args = ["-y", "linear-mcp"]

[mcp_servers.slack]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-slack"]

[mcp_servers.disabled-srv]
command = "npx"
enabled = false
"#,
        );

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            dev_roots: vec![dev_root],
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);

        assert!(act.available);
        assert_eq!(act.sessions_scanned, 2);
        assert_eq!(
            act.agents_detected,
            vec!["Claude Code".to_string(), "Codex CLI".to_string()]
        );

        // User prompts: 3 (Jan) + 3 (May) + 1 (Aug) = 7 (2025 prompt & tool_result-only messages excluded)
        assert_eq!(act.total_user_prompts, 7);
        assert_eq!(act.polite_prompts, 4); // 3 in Jan + 1 in Aug
        assert_eq!(act.rage_prompts, 3); // 3 in May
        assert_eq!(act.all_caps_prompts, 1);

        // Politeness decay curve
        assert_eq!(act.politeness_by_quarter.len(), 4);
        assert_eq!(act.politeness_by_quarter[0].quarter, "Q1");
        assert_eq!(act.politeness_by_quarter[0].prompts, 3);
        assert!((act.politeness_by_quarter[0].polite_rate_pct - 100.0).abs() < 0.1);
        assert_eq!(act.politeness_by_quarter[1].quarter, "Q2");
        assert_eq!(act.politeness_by_quarter[1].prompts, 3);
        assert!((act.politeness_by_quarter[1].polite_rate_pct - 0.0).abs() < 0.1);
        assert!((act.politeness_by_quarter[1].rage_rate_pct - 100.0).abs() < 0.1);
        // 3 prompts a month is far too little data to name the month politeness died.
        assert_eq!(act.month_politeness_died, None);
        assert_eq!(act.politeness_by_month.len(), 12);
        assert_eq!(act.politeness_by_month[0].month, "Jan");
        assert_eq!(act.politeness_by_month[0].prompts, 3);
        assert_eq!(act.politeness_by_month[4].prompts, 3);
        assert!(!act.sampled);

        // Sycophancy: 3x "You're absolutely right", 1x "My mistake", 1x "I apologize", 1x "Good catch", 1x "Sorry about that" = 7
        assert_eq!(act.sycophancy_count, 7);
        assert_eq!(act.top_apology_phrase, "You're absolutely right");

        // Longest retry loop: 3 failed `cargo test --workspace` runs (4th has no result yet)
        let retry = act
            .longest_retry_loop
            .as_ref()
            .expect("expected retry loop");
        assert_eq!(retry.agent, "Claude Code");
        assert_eq!(retry.streak, 3);
        assert_eq!(retry.command_or_tool, "cargo test");

        // Most fought-over files: src/auth.rs edited 3x in Claude + 1x via apply_patch in Codex = 4
        assert_eq!(act.most_fought_over_files.len(), 1);
        assert_eq!(act.most_fought_over_files[0].name, "src/auth.rs");
        assert_eq!(act.most_fought_over_files[0].count, 4);

        // Zombie MCPs: jira & slack (github & linear were called; disabled-srv disabled)
        let zombie_names: Vec<&str> = act
            .zombie_mcp_servers
            .iter()
            .map(|z| z.server_name.as_str())
            .collect();
        assert_eq!(zombie_names, vec!["jira", "slack"]);
        assert!(act.zombie_mcp_estimated_tokens > 0);
        assert!(act.zombie_mcp_estimated_usd > 0.0);

        // Tokens & spend
        // Claude: (10000+2000+5000) + (12000+1500+4000) = 34500
        // Codex: (20000-5000 input) + (3000+1000 output) + 5000 cache = 24000
        assert_eq!(act.total_tokens_reported, 58_500);
        assert!(act.estimated_spend_usd > 0.0);
        assert!(act.human_prompt_chars > 0);
        assert!(act.agent_output_chars > 0);
        assert!(!act.top_tools.is_empty());
        assert!(!act.roast_line.is_empty());
    }

    #[test]
    fn handles_empty_environment_and_redaction_cleanly() {
        let tmp = TempDir::new().unwrap();
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            redact: true,
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert!(!act.available);
        assert_eq!(act.sessions_scanned, 0);
        assert_eq!(act.politeness_by_quarter.len(), 4);
        assert!(act.month_politeness_died.is_none());
        assert!(act.longest_retry_loop.is_none());
        assert!(act.zombie_mcp_servers.is_empty());
        assert!(!act.roast_line.is_empty());
    }

    #[test]
    fn parses_gemini_antigravity_and_opencode_transcripts() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        // Gemini CLI chat JSON
        let gemini_chat = home
            .join(".gemini")
            .join("tmp")
            .join("proj1")
            .join("chats")
            .join("session-1.json");
        write_text(
            &gemini_chat,
            r#"{
              "sessionId": "gem-1",
              "projectName": "demo-gem",
              "startTime": "2026-03-10T10:00:00Z",
              "messages": [
                {"type": "user", "timestamp": "2026-03-10T10:00:00Z", "content": "Please check main.rs"},
                {
                  "type": "gemini",
                  "timestamp": "2026-03-10T10:01:00Z",
                  "content": "Great catch! Updating now.",
                  "tokens": {"input": 4000, "cached": 1000, "output": 500, "thoughts": 200},
                  "toolCalls": [
                    {"name": "replace_file_content", "args": {"TargetFile": "/repo/src/main.rs"}, "status": "ok"}
                  ]
                }
              ]
            }"#,
        );

        // Antigravity transcript JSONL
        let ag_log = home
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join("conv-12345678")
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let ag_jsonl = [
            r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","created_at":"2026-04-02T12:00:00Z","content":"system prompt"}"#,
            r#"{"step_index":1,"source":"USER","type":"USER_INPUT","created_at":"2026-04-02T12:00:05Z","content":"Could you fix the build?"}"#,
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-04-02T12:00:10Z","input_tokens":3000,"cache_read_tokens":500,"output_tokens":400,"content":"My apologies, fixing now.","tool_calls":[{"name":"edit_file","args":{"Path":"\"E:\\\\repo\\\\src\\\\main.rs\""}}]}"#,
            r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-04-02T12:00:12Z","content":"ok"}"#,
        ]
        .join("\n");
        write_text(&ag_log, &ag_jsonl);

        // OpenCode flat JSON
        let oc_log = home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("session-oc.json");
        write_text(
            &oc_log,
            r#"{
              "id": "oc-1",
              "cwd": "/repo",
              "createdAt": "2026-06-01T08:00:00Z",
              "messages": [
                {"role": "user", "content": "Thanks for helping!"},
                {
                  "role": "assistant",
                  "content": "You're right, let me write that.",
                  "tokens": {"input": 2000, "output": 300, "cache": {"read": 100, "write": 50}},
                  "parts": [
                    {"type": "tool", "tool": "write_file", "state": {"input": {"path": "src/main.rs"}, "status": "completed"}}
                  ]
                }
              ]
            }"#,
        );

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert!(act.available);
        assert_eq!(act.sessions_scanned, 3);
        assert_eq!(
            act.agents_detected,
            vec![
                "Antigravity".to_string(),
                "Gemini CLI".to_string(),
                "OpenCode".to_string()
            ]
        );
        assert_eq!(act.total_user_prompts, 3);
        assert_eq!(act.polite_prompts, 3);
        assert_eq!(act.sycophancy_count, 3);
        assert_eq!(act.most_fought_over_files[0].name, "src/main.rs");
        assert_eq!(act.most_fought_over_files[0].count, 3);
        // Gemini: (4000-1000)+1000+(500+200)=4700; AG: 3000+500+400=3900; OC: 2000+300+100+50=2450 => 11050
        assert_eq!(act.total_tokens_reported, 11_050);
    }

    #[test]
    fn excludes_tool_results_and_harness_wrappers_from_prompts_and_rage() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        // Claude Code transcript packed with tool_result records, <system-reminder>,
        // <SYSTEM_MESSAGE>, <command-message>, <local-command-stdout>, and [Request interrupted...]
        let claude_log = home
            .join(".claude")
            .join("projects")
            .join("noisy-app")
            .join("session-noise.jsonl");
        let claude_jsonl = [
            // Pure tool_result array with rage words inside -> MUST NOT count
            r#"{"timestamp":"2026-03-01T10:00:00Z","type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"Error: WTF wrong stop revert still broken"}]}}"#,
            // tool_result + sibling <system-reminder> -> MUST NOT count
            r#"{"timestamp":"2026-03-01T10:00:05Z","type":"user","toolUseResult":{"stdout":"failed"},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"exit 1"},{"type":"text","text":"<system-reminder>Do not stop or revert when something is wrong.</system-reminder>"}]}}"#,
            // Harness XML-only user message -> MUST NOT count
            r#"{"timestamp":"2026-03-01T10:00:10Z","type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>\n<command-message>clear</command-message>\n<local-command-stdout>stop wrong revert</local-command-stdout>"}}"#,
            // System message injection -> MUST NOT count
            r#"{"timestamp":"2026-03-01T10:00:15Z","type":"user","message":{"role":"user","content":"<SYSTEM_MESSAGE>Internal orchestration: stop and revert if wrong</SYSTEM_MESSAGE>"}}"#,
            // Interrupted marker only -> MUST NOT count
            r#"{"timestamp":"2026-03-01T10:00:20Z","type":"user","message":{"role":"user","content":"[Request interrupted by user for tool use]"}}"#,
            // Real polite human prompt with an injected <system-reminder> containing rage words -> counts ONCE as polite, ZERO rage!
            r#"{"timestamp":"2026-03-01T10:01:00Z","type":"user","message":{"role":"user","content":"Please add caching to the parser.\n<system-reminder>Never stop, never revert, check for wrong paths.</system-reminder>"}}"#,
            // Assistant reply (should produce healthy agent_output_chars > human_prompt_chars)
            r#"{"timestamp":"2026-03-01T10:01:30Z","type":"assistant","message":{"id":"msg_clean_1","role":"assistant","content":[{"type":"text","text":"I have added an LRU cache layer to the parser module along with thorough unit tests covering cache hits, evictions, and invalidation."}]}}"#,
        ]
        .join("\n");
        write_text(&claude_log, &claude_jsonl);

        // Codex CLI transcript with AGENTS.md + <environment_context> harness preamble (huge, contains rage cues)
        let codex_log = home
            .join(".codex")
            .join("sessions")
            .join("2026")
            .join("03")
            .join("01")
            .join("rollout-2026-03-01T10-00-00-noise.jsonl");
        let codex_jsonl = [
            r##"{"timestamp":"2026-03-01T11:00:00Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions for E:\\dev\\app\n<INSTRUCTIONS>\nNever stop halfway. Never revert user changes when wrong.\n</INSTRUCTIONS>"}]}}"##,
            r#"{"timestamp":"2026-03-01T11:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>\n<cwd>E:\\dev\\app</cwd>\n</environment_context>"}]}}"#,
            r#"{"timestamp":"2026-03-01T11:00:05Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Thanks, could you update the README?"}]}}"#,
            r#"{"timestamp":"2026-03-01T11:00:10Z","type":"event_msg","payload":{"type":"agent_message","message":"Good catch! Updated README.md with setup instructions and troubleshooting tips."}}"#,
        ]
        .join("\n");
        write_text(&codex_log, &codex_jsonl);

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert_eq!(act.total_user_prompts, 2);
        assert_eq!(act.polite_prompts, 2);
        assert_eq!(act.rage_prompts, 0);
        assert!(act.agent_output_chars > act.human_prompt_chars);
        assert_eq!(act.sycophancy_count, 1);
    }

    #[test]
    fn codex_cumulative_token_usage_is_never_double_counted() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        let codex_log = home
            .join(".codex")
            .join("archived_sessions")
            .join("rollout-2026-04-12T09-00-00-multi.jsonl");
        let codex_jsonl = [
            r#"{"timestamp":"2026-04-12T09:00:00Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Please optimize the query"}]}}"#,
            r#"{"timestamp":"2026-04-12T09:00:05Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":2000,"output_tokens":500,"reasoning_output_tokens":200,"total_tokens":10500},"last_token_usage":{"input_tokens":10000,"cached_input_tokens":2000,"output_tokens":500,"reasoning_output_tokens":200,"total_tokens":10500}}}}"#,
            r#"{"timestamp":"2026-04-12T09:00:10Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":25000,"cached_input_tokens":12000,"output_tokens":1200,"reasoning_output_tokens":400,"total_tokens":26200},"last_token_usage":{"input_tokens":15000,"cached_input_tokens":10000,"output_tokens":700,"reasoning_output_tokens":200,"total_tokens":15700}}}}"#,
            // Duplicate rate-limit token_count event with identical totals
            r#"{"timestamp":"2026-04-12T09:00:11Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":25000,"cached_input_tokens":12000,"output_tokens":1200,"reasoning_output_tokens":400,"total_tokens":26200},"last_token_usage":{"input_tokens":15000,"cached_input_tokens":10000,"output_tokens":700,"reasoning_output_tokens":200,"total_tokens":15700}}}}"#,
            r#"{"timestamp":"2026-04-12T09:00:20Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":40000,"cached_input_tokens":30000,"output_tokens":2000,"reasoning_output_tokens":600,"total_tokens":42000},"last_token_usage":{"input_tokens":15000,"cached_input_tokens":18000,"output_tokens":800,"reasoning_output_tokens":200,"total_tokens":15800}}}}"#,
            r#"{"timestamp":"2026-04-12T09:00:25Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Query optimized with a composite index."}]}}"#,
        ]
        .join("\n");
        write_text(&codex_log, &codex_jsonl);

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert_eq!(act.sessions_scanned, 1);
        // Must take high-water mark (40000 - 30000 uncached + 30000 cached + 2000 output = 42000),
        // NOT the sum of all cumulative snapshots (10500 + 26200 + 26200 + 42000 = 104900)!
        assert_eq!(act.total_tokens_reported, 42_000);
        assert!(act.agent_output_chars > 0);
    }

    #[test]
    fn claude_streaming_duplicate_message_ids_do_not_double_count_usage() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        let claude_log = home
            .join(".claude")
            .join("projects")
            .join("stream-app")
            .join("stream-1.jsonl");
        let claude_jsonl = [
            r#"{"timestamp":"2026-02-10T10:00:00Z","type":"user","message":{"role":"user","content":"Please inspect src/lib.rs"}}"#,
            // 3 streamed JSONL chunks sharing the exact same `message.id` ("msg_01stream")
            r#"{"timestamp":"2026-02-10T10:00:02Z","requestId":"req_1","type":"assistant","message":{"id":"msg_01stream","role":"assistant","usage":{"input_tokens":5000,"output_tokens":10,"cache_read_input_tokens":40000},"content":[{"type":"thinking","thinking":"let me check"}]}}"#,
            r#"{"timestamp":"2026-02-10T10:00:03Z","requestId":"req_1","type":"assistant","message":{"id":"msg_01stream","role":"assistant","usage":{"input_tokens":5000,"output_tokens":120,"cache_read_input_tokens":40000},"content":[{"type":"text","text":"Checking src/lib.rs now."}]}}"#,
            r#"{"timestamp":"2026-02-10T10:00:04Z","requestId":"req_1","type":"assistant","message":{"id":"msg_01stream","role":"assistant","usage":{"input_tokens":5000,"output_tokens":250,"cache_read_input_tokens":40000},"content":[{"type":"tool_use","id":"tu1","name":"Edit","input":{"file_path":"/repo/src/lib.rs"}}]}}"#,
            // Second distinct message ID
            r#"{"timestamp":"2026-02-10T10:00:10Z","requestId":"req_2","type":"assistant","message":{"id":"msg_02final","role":"assistant","usage":{"input_tokens":1000,"output_tokens":100,"cache_read_input_tokens":4000},"content":[{"type":"text","text":"All done!"}]}}"#,
        ]
        .join("\n");
        write_text(&claude_log, &claude_jsonl);

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        // msg_01stream max usage = 5000 + 250 + 40000 = 45250
        // msg_02final usage = 1000 + 100 + 4000 = 5100
        // Total = 50350 (NOT 45010 + 45120 + 45250 + 5100 = 140480!)
        assert_eq!(act.total_tokens_reported, 50_350);
        // Deduplicated assistant turns: 2 (NOT 4!)
        assert_eq!(act.total_assistant_turns, 2);
    }

    #[test]
    fn buckets_q1_to_q4_accurately_and_never_clobbers_prefix_lines_with_q4_mtime() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        // Session whose first prompt has NO timestamp (must inherit Q1 Feb timestamp from line 2,
        // NOT the file's current mtime!), followed by Unix-seconds Q2, Unix-millis Q3, and ISO Q4.
        let claude_log = home
            .join(".claude")
            .join("projects")
            .join("quarters")
            .join("all-year.jsonl");
        let claude_jsonl = [
            // Line 1 has NO timestamp -> must inherit 2026-02-14 (Q1!) from line 2
            r#"{"type":"user","message":{"role":"user","content":"Please start the Q1 refactor"}}"#,
            r#"{"timestamp":"2026-02-14T12:00:00Z","type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"Starting Q1 refactor."}]}}"#,
            // Q2 via Unix seconds (2026-05-15T00:00:00Z = 1778803200)
            r#"{"ts":1778803200,"type":"user","message":{"role":"user","content":"Could you check Q2 tests?"}}"#,
            // Q3 via Unix milliseconds (2026-08-20T00:00:00Z = 1787184000000)
            r#"{"createdAt":1787184000000,"type":"user","message":{"role":"user","content":"Thanks for Q3 help!"}}"#,
            // Q4 via RFC3339 string
            r#"{"timestamp":"2026-11-10T15:30:00Z","type":"user","message":{"role":"user","content":"WTF Q4 deploy broke"}}"#,
        ]
        .join("\n");
        write_text(&claude_log, &claude_jsonl);

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert_eq!(act.total_user_prompts, 4);
        assert_eq!(act.politeness_by_quarter[0].quarter, "Q1");
        assert_eq!(act.politeness_by_quarter[0].prompts, 1);
        assert_eq!(act.politeness_by_quarter[1].quarter, "Q2");
        assert_eq!(act.politeness_by_quarter[1].prompts, 1);
        assert_eq!(act.politeness_by_quarter[2].quarter, "Q3");
        assert_eq!(act.politeness_by_quarter[2].prompts, 1);
        assert_eq!(act.politeness_by_quarter[3].quarter, "Q4");
        assert_eq!(act.politeness_by_quarter[3].prompts, 1);
    }

    #[test]
    fn parses_aider_history_and_cline_roo_and_antigravity_ide_logs() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let dev_root = home.join("dev");
        let repo = dev_root.join("beta-cli");
        fs::create_dir_all(&repo).unwrap();

        // 1. Aider `.aider.chat.history.md` in a repo under dev_roots
        let aider_md = r#"
# aider chat started at 2025-11-01 09:00:00

#### Please ignore this 2025 prompt

Old response from 2025.

# aider chat started at 2026-02-20 14:15:00

> /add src/parser.rs

#### /add src/parser.rs

#### Please fix the panic in src/parser.rs

You're absolutely right, my mistake! Here is the fix.

> Applied edit to src/parser.rs
> Tokens: 3.5k sent, 650 received. Cost: $0.02 message, $0.02 session.

#### Thanks! Could you also edit /dev/null?

Sure, done.

> Applied edit to /dev/null
"#;
        write_text(&repo.join(".aider.chat.history.md"), aider_md);

        // 2. Cline task under VS Code globalStorage (macOS/Linux/Windows path layout)
        let cline_task = home
            .join(".config")
            .join("Code")
            .join("User")
            .join("globalStorage")
            .join("saoudrizwan.claude-dev")
            .join("tasks")
            .join("1775000000000");
        write_text(
            &cline_task.join("ui_messages.json"),
            r#"[
              {"ts": 1775000000000, "type": "say", "say": "task", "text": "Please wire up metrics"},
              {"ts": 1775000005000, "type": "say", "say": "api_req_started", "text": "{\"tokensIn\":3000,\"tokensOut\":400,\"cacheReads\":500,\"cacheWrites\":100}"}
            ]"#,
        );
        write_text(
            &cline_task.join("api_conversation_history.json"),
            r#"[
              {"role": "user", "content": [{"type": "text", "text": "<task>Please wire up metrics</task>\n<environment_details>VSCode Visible Files: wrong stop revert</environment_details>"}]},
              {"role": "assistant", "content": [{"type": "text", "text": "Good catch! Wiring metrics now."}, {"type": "tool_use", "name": "replace_in_file", "input": {"path": "src/parser.rs"}}]},
              {"role": "user", "content": [{"type": "text", "text": "[replace_in_file for 'src/parser.rs'] Result: File updated successfully"}]}
            ]"#,
        );

        // 3. Antigravity IDE (`~/.gemini/antigravity/brain/...`) with `notify_user` response
        let ag_ide_log = home
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join("ide-conv-999")
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let ag_ide_jsonl = [
            r#"{"step_index":0,"source":"USER","type":"USER_INPUT","created_at":"2026-07-04T10:00:00Z","content":"Could you review src/parser.rs?"}"#,
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-07-04T10:00:05Z","input_tokens":1000,"output_tokens":200,"tool_calls":[{"name":"notify_user","args":{"Message":"\"Great catch! Everything looks clean.\""}}]}"#,
        ]
        .join("\n");
        write_text(&ag_ide_log, &ag_ide_jsonl);

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            dev_roots: vec![dev_root],
            ..ScanConfig::default()
        };

        let act = collect_agent_therapy_act(&config);
        assert!(act.available);
        assert_eq!(act.sessions_scanned, 3);
        assert_eq!(
            act.agents_detected,
            vec![
                "Aider".to_string(),
                "Antigravity".to_string(),
                "Cline".to_string()
            ]
        );
        // Aider: 2 prompts (/add skipped, 2025 skipped); Cline: 1 prompt (Result: skipped); AG IDE: 1 prompt => 4
        assert_eq!(act.total_user_prompts, 4);
        assert_eq!(act.polite_prompts, 4);
        assert_eq!(act.rage_prompts, 0);
        // Sycophancy: Aider (You're absolutely right + My mistake = 2), Cline (Good catch = 1), AG IDE (Great catch = 1) => 4
        assert_eq!(act.sycophancy_count, 4);
        // `/dev/null` must be filtered out; only `src/parser.rs` (1 from Aider + 1 from Cline = 2) remains!
        assert_eq!(act.most_fought_over_files.len(), 1);
        assert_eq!(act.most_fought_over_files[0].name, "src/parser.rs");
        assert_eq!(act.most_fought_over_files[0].count, 2);
        // Tokens: Aider (3500+650=4150) + Cline (3000+400+500+100=4000) + AG IDE (1000+200=1200) = 9350
        assert_eq!(act.total_tokens_reported, 9_350);
    }

    fn set_mtime(path: &Path, year: i32, month: u32) {
        let dt = Utc.with_ymd_and_hms(year, month, 15, 12, 0, 0).unwrap();
        let st = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(dt.timestamp() as u64);
        let f = fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(st).unwrap();
    }

    #[test]
    fn only_human_typed_text_counts_as_prompts() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let proj = home.join(".claude").join("projects").join("app");
        let main = [
            // Human, typed.
            r#"{"timestamp":"2026-11-01T10:00:00Z","cwd":"/w/app","type":"user","origin":{"kind":"human"},"promptSource":"typed","entrypoint":"cli","userType":"external","message":{"role":"user","content":"please fix the flaky test"}}"#,
            // Background task notification injected as a user turn.
            r#"{"timestamp":"2026-11-01T10:01:00Z","cwd":"/w/app","type":"user","origin":{"kind":"task-notification"},"promptSource":"system","message":{"role":"user","content":"<task-notification>WTF build failed still broken</task-notification>"}}"#,
            // SDK automation driving Claude Code.
            r#"{"timestamp":"2026-11-01T10:02:00Z","cwd":"/w/app","type":"user","entrypoint":"sdk-cli","promptSource":"sdk","message":{"role":"user","content":"You are a helpful reviewer. Why did you stop? I told you so."}}"#,
            // Human prompt with a big paste: only the typed words count.
            r#"{"timestamp":"2026-11-01T10:03:00Z","cwd":"/w/app","type":"user","origin":{"kind":"human"},"promptSource":"typed","message":{"role":"user","content":"why is this failing\n<pasted_content>WTF ERROR ERROR ERROR stack trace stack trace stack trace</pasted_content>"}}"#,
            // `!` bash mode output.
            r#"{"timestamp":"2026-11-01T10:04:00Z","cwd":"/w/app","type":"user","message":{"role":"user","content":"<bash-input>cargo test</bash-input><bash-stdout>test failed, you broke it</bash-stdout>"}}"#,
            r#"{"timestamp":"2026-11-01T10:05:00Z","cwd":"/w/app","type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"Looking into the flaky test now; it races on a shared temp dir."}]}}"#,
        ]
        .join("\n");
        write_text(&proj.join("s1.jsonl"), &main);
        // Subagent transcript: its "user" turn is the parent agent's brief.
        let sub = [
            r#"{"timestamp":"2026-11-01T10:06:00Z","cwd":"/w/app","isSidechain":true,"agentId":"a1","type":"user","message":{"role":"user","content":"Stop. Why did you break it? Investigate the useless failing test and report back with a very long brief."}}"#,
            r#"{"timestamp":"2026-11-01T10:07:00Z","cwd":"/w/app","isSidechain":true,"agentId":"a1","type":"assistant","message":{"id":"m2","role":"assistant","usage":{"input_tokens":100,"output_tokens":50},"content":[{"type":"text","text":"Found it."}]}}"#,
        ]
        .join("\n");
        write_text(
            &proj.join("s1").join("subagents").join("agent-a1.jsonl"),
            &sub,
        );

        // Codex guardian subagent + exec automation sessions: prompts not human.
        let codex = home.join(".codex").join("sessions");
        write_text(
            &codex.join("rollout-2026-11-02T10-00-00-g.jsonl"),
            &[
                r#"{"timestamp":"2026-11-02T10:00:00Z","type":"session_meta","payload":{"cwd":"/w/app","originator":"codex-tui","source":{"subagent":{"other":"guardian"}}}}"#,
                r#"{"timestamp":"2026-11-02T10:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"The following is the Codex agent history. WTF why did you"}]}}"#,
            ]
            .join("\n"),
        );
        write_text(
            &codex.join("rollout-2026-11-02T11-00-00-e.jsonl"),
            &[
                r#"{"timestamp":"2026-11-02T11:00:00Z","type":"session_meta","payload":{"cwd":"/w/app","originator":"codex_exec","source":"exec"}}"#,
                r#"{"timestamp":"2026-11-02T11:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Write a product spec. I told you twice."}]}}"#,
            ]
            .join("\n"),
        );
        // Antigravity: only <USER_REQUEST> is typed.
        write_text(
            &home
                .join(".gemini")
                .join("antigravity")
                .join("brain")
                .join("c1")
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl"),
            r#"{"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":"2026-11-03T09:00:00Z","content":"<USER_REQUEST>\nthanks, ship it\n</USER_REQUEST>\n<ADDITIONAL_METADATA>The user's OS is windows. Active doc: wtf.rs still broken</ADDITIONAL_METADATA>"}"#,
        );

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };
        let act = collect_agent_therapy_act(&config);
        // "please fix the flaky test", "why is this failing", "thanks, ship it"
        assert_eq!(act.total_user_prompts, 3, "{:?}", act.notes);
        assert_eq!(act.rage_prompts, 0);
        assert_eq!(act.polite_prompts, 2);
        let typed = "please fix the flaky test".len()
            + "why is this failing".len()
            + "thanks, ship it".len();
        assert_eq!(act.human_prompt_chars, typed as u64);
        // Subagent work still counts as agent activity and tokens.
        assert_eq!(act.total_tokens_reported, 150);
        assert!(act.agent_output_chars > act.human_prompt_chars);
    }

    #[test]
    fn retry_loop_counts_only_identical_failures_and_ignores_polls() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let mut lines = vec![];
        let mut n = 0;
        let mut call = |cmd: &str, err: bool, lines: &mut Vec<String>| {
            n += 1;
            let cmd_json = serde_json::to_string(cmd).unwrap();
            lines.push(format!(
                r#"{{"timestamp":"2026-11-05T10:{:02}:00Z","cwd":"/w/app","type":"assistant","message":{{"id":"m{n}","role":"assistant","content":[{{"type":"tool_use","id":"t{n}","name":"Bash","input":{{"command":{cmd_json}}}}}]}}}}"#,
                n % 60
            ));
            lines.push(format!(
                r#"{{"timestamp":"2026-11-05T10:{:02}:01Z","cwd":"/w/app","type":"user","toolUseResult":{{}},"message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t{n}","content":"x","is_error":{err}}}]}}}}"#,
                n % 60
            ));
        };
        // A 10x polling loop (failing while waiting) must not count.
        for _ in 0..10 {
            call("timeout 170 bash -c 'until [ -s /c/Users/someone/AppData/Local/Temp/out.txt ]; do sleep 5; done'", true, &mut lines);
        }
        // 3 identical failures of a real command.
        for _ in 0..3 {
            call(
                "cd /c/Users/someone/dev/app && npm run build -- --verbose",
                true,
                &mut lines,
            );
        }
        // Same command succeeding resets; identical calls that succeed don't count.
        for _ in 0..6 {
            call("cargo check", false, &mut lines);
        }
        // Alternating failures of different commands never form a streak.
        for i in 0..6 {
            call(
                if i % 2 == 0 {
                    "cargo test"
                } else {
                    "cargo clippy"
                },
                true,
                &mut lines,
            );
        }
        write_text(
            &home
                .join(".claude")
                .join("projects")
                .join("app")
                .join("s.jsonl"),
            &lines.join("\n"),
        );
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };
        let act = collect_agent_therapy_act(&config);
        let rec = act.longest_retry_loop.expect("retry loop");
        assert_eq!(rec.streak, 3);
        assert_eq!(rec.command_or_tool, "npm run build");
        assert!(!rec.command_or_tool.contains("Users"));
    }

    #[test]
    fn command_labels_are_short_and_path_free() {
        assert_eq!(
            command_label("cargo test --workspace").as_deref(),
            Some("cargo test")
        );
        assert_eq!(
            command_label("cd E:/dev/app && npm run build").as_deref(),
            Some("npm run build")
        );
        assert_eq!(
            command_label("RUST_LOG=debug cargo run --release").as_deref(),
            Some("cargo run")
        );
        assert_eq!(
            command_label("python /home/x/scripts/migrate.py --dry").as_deref(),
            Some("python migrate.py")
        );
        assert_eq!(
            command_label("/usr/bin/git push -f origin main").as_deref(),
            Some("git push")
        );
        assert_eq!(command_label("pnpm test").as_deref(), Some("pnpm test"));
        assert_eq!(
            retry_label("Edit", "/c/Users/someone/dev/app/src/app.ts"),
            "Edit: src/app.ts"
        );
        assert_eq!(
            retry_label("mcp__github__create_pr", "x"),
            "github: create_pr"
        );
        assert!(is_wait_or_poll("Bash", "sleep 30 && gh run view 123"));
        assert!(is_wait_or_poll(
            "Bash",
            "until curl -sf http://localhost:3000/health; do sleep 1; done"
        ));
        assert!(is_wait_or_poll("BashOutput", ""));
        assert!(!is_wait_or_poll("Bash", "cargo test"));
        assert!(output_indicates_error(
            r#"{"output":"boom","metadata":{"exit_code":101}}"#
        ));
        assert!(!output_indicates_error(
            r#"{"output":"ok","metadata":{"exit_code":0}}"#
        ));
        assert!(output_indicates_error("Exit code: 2\nWall time: 1s"));
    }

    #[test]
    fn rage_classifier_ignores_plain_instructions() {
        let mut m = SessionMetrics::default();
        for p in [
            "stop the dev server and revert the migration",
            "undo the last change, the import path is wrong",
            "what did i say about the config? use the env var",
        ] {
            record_user_prompt(&mut m, p, None);
        }
        assert_eq!(m.rage_prompts, 0);
        for p in [
            "wtf, still broken",
            "why did you delete my tests?!",
            "I told you three times!!!",
        ] {
            record_user_prompt(&mut m, p, None);
        }
        assert_eq!(m.rage_prompts, 3);
    }

    #[test]
    fn month_politeness_died_needs_real_data_and_a_real_drop() {
        let mk = |p: u64, pol: u64, rage: u64| MonthBucket {
            prompts: p,
            polite: pol,
            rage,
        };
        let mut months: [MonthBucket; 12] = std::array::from_fn(|_| MonthBucket::default());
        // Thin data: never claim a month.
        months[0] = mk(10, 8, 0);
        months[1] = mk(10, 0, 9);
        assert_eq!(compute_month_politeness_died(&months, 2026), None);
        // Crossover with enough prompts.
        months[2] = mk(100, 40, 10);
        months[3] = mk(100, 30, 20);
        months[4] = mk(100, 10, 35);
        assert_eq!(
            compute_month_politeness_died(&months, 2026).as_deref(),
            Some("May 2026")
        );
        // No crossover: sharpest meaningful drop wins.
        let mut m2: [MonthBucket; 12] = std::array::from_fn(|_| MonthBucket::default());
        m2[5] = mk(50, 30, 1);
        m2[6] = mk(50, 28, 1);
        m2[7] = mk(50, 10, 2);
        assert_eq!(
            compute_month_politeness_died(&m2, 2026).as_deref(),
            Some("August 2026")
        );
        // Flat curve: None.
        let mut m3: [MonthBucket; 12] = std::array::from_fn(|_| MonthBucket::default());
        m3[8] = mk(50, 20, 1);
        m3[9] = mk(50, 19, 1);
        assert_eq!(compute_month_politeness_died(&m3, 2026), None);
    }

    #[test]
    fn samples_sessions_across_months_not_newest_n() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let proj = home.join(".claude").join("projects").join("app");
        // 4 sessions in every month (48), each with 2 prompts stamped in that month.
        for month in 1..=12u32 {
            for k in 0..4 {
                let path = proj.join(format!("m{month:02}-{k}.jsonl"));
                let body = [
                    format!(r#"{{"timestamp":"2026-{month:02}-10T10:00:00Z","cwd":"/w/app","type":"user","message":{{"role":"user","content":"please add a test"}}}}"#),
                    format!(r#"{{"timestamp":"2026-{month:02}-10T10:05:00Z","cwd":"/w/app","type":"user","message":{{"role":"user","content":"looks good"}}}}"#),
                ]
                .join("\n");
                write_text(&path, &body);
                set_mtime(&path, 2026, month);
            }
        }
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            max_agent_sessions: 12,
            ..ScanConfig::default()
        };
        let act = collect_agent_therapy_act(&config);
        assert!(act.sampled);
        assert_eq!(act.sessions_scanned, 12);
        assert_eq!(act.politeness_by_month.len(), 12);
        for m in &act.politeness_by_month {
            // 1 of 4 sessions read per month, scaled back up: 2 prompts * 4.
            assert_eq!(m.prompts, 8, "{}", m.month);
            assert!((m.polite_rate_pct - 50.0).abs() < 0.1);
        }
        assert_eq!(act.total_user_prompts, 96);
        assert!(
            act.notes.iter().any(|n| n.contains("read 12 of 48")),
            "{:?}",
            act.notes
        );
    }

    #[test]
    fn deadline_returns_partial_results() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let proj = home.join(".claude").join("projects").join("app");
        for k in 0..20 {
            write_text(
                &proj.join(format!("s{k}.jsonl")),
                r#"{"timestamp":"2026-11-10T10:00:00Z","cwd":"/w/app","type":"user","message":{"role":"user","content":"hi"}}"#,
            );
        }
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            deadline: Some(Instant::now()),
            ..ScanConfig::default()
        };
        let t = Instant::now();
        let act = collect_agent_therapy_act(&config);
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        assert!(act.sampled);
        assert!(
            act.notes.iter().any(|n| n.contains("time budget hit")),
            "{:?}",
            act.notes
        );
    }

    #[test]
    fn resumed_sessions_do_not_double_count_copied_records() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let proj = home.join(".claude").join("projects").join("app");
        let shared = [
            r#"{"uuid":"u1","timestamp":"2026-11-01T10:00:00Z","cwd":"/w/app","type":"user","message":{"role":"user","content":"please fix it"}}"#,
            r#"{"uuid":"a1","timestamp":"2026-11-01T10:00:05Z","cwd":"/w/app","type":"assistant","message":{"id":"msg_1","role":"assistant","usage":{"input_tokens":100,"output_tokens":10},"content":[{"type":"text","text":"Fixed."}]}}"#,
        ];
        write_text(&proj.join("orig.jsonl"), &shared.join("\n"));
        let mut resumed: Vec<&str> = shared.to_vec();
        resumed.push(r#"{"uuid":"u2","timestamp":"2026-11-02T10:00:00Z","cwd":"/w/app","type":"user","message":{"role":"user","content":"thanks, now add docs"}}"#);
        write_text(&proj.join("resumed.jsonl"), &resumed.join("\n"));
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            ..ScanConfig::default()
        };
        let act = collect_agent_therapy_act(&config);
        assert_eq!(act.total_user_prompts, 2);
        assert_eq!(act.total_tokens_reported, 110);
        assert_eq!(act.total_assistant_turns, 1);
    }

    /// Real-machine timing check: `cargo test --lib quick_mode_real_machine -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn quick_mode_real_machine() {
        let config = ScanConfig {
            quick: true,
            deadline: Some(Instant::now() + std::time::Duration::from_secs(8)),
            ..ScanConfig::default()
        };
        let t = Instant::now();
        let act = collect_agent_therapy_act(&config);
        eprintln!(
            "quick agents: {:?} sessions={} prompts={} sampled={} notes={:?}",
            t.elapsed(),
            act.sessions_scanned,
            act.total_user_prompts,
            act.sampled,
            act.notes
        );
        assert!(t.elapsed() < std::time::Duration::from_secs(8));
    }
}
