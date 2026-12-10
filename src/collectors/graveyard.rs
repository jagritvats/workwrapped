use crate::model::{DeadRepoDisk, DevGraveyardAct, NamedCount, ScanConfig, StashFossil};
use crate::scrub::scrub_paths;
use crate::text::{group, plural};
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike, Utc};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".git",
    ".cargo",
    ".cache",
    "AppData",
    "Library",
];

const ARTIFACT_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".venv",
    "venv",
    "dist",
    ".next",
    "build",
];

const MAX_ARTIFACT_WALK_ENTRIES: usize = 25_000;
const QUICK_ARTIFACT_WALK_ENTRIES: usize = 3_000;
const MAX_COMMITS_PER_REPO: &str = "5000";
const QUICK_COMMITS_PER_REPO: &str = "1500";
/// Longest message (chars) that can be shown as "madness" unless it contains a swear.
const MADNESS_MAX_CHARS: usize = 40;
const MADNESS_SWEAR_MAX_CHARS: usize = 72;

const LOW_EFFORT_MESSAGES: &[&str] = &[
    "wip",
    "fix",
    "fixes",
    "fixed",
    "fix2",
    "fix3",
    "fix it",
    "fix again",
    "fix fix",
    "fixed it",
    "test",
    "testing",
    "asdf",
    "asd",
    "qwe",
    "tmp",
    "temp",
    "update",
    "updates",
    "misc",
    "changes",
    "stuff",
    "things",
    "pls",
    "plz",
    "please",
    "pls work",
    "please work",
    "plz work",
    "work pls",
    "work please",
    "idk",
    "oops",
    "lol",
    "lmao",
    "ok",
    "okay",
    "k",
    "hmm",
    "hm",
    "meh",
    "again",
    "try again",
    "one more time",
    "final",
    "final fix",
    "final final",
    "actually fix",
    "real fix",
    "maybe",
    "maybe this",
    "maybe now",
    "now",
    "save",
    "commit",
    "push",
    "done",
    "yolo",
    "ugh",
    "aaa",
    "aaaa",
    "foo",
    "bar",
    "x",
    "xx",
    "xxx",
    ".",
    "..",
    "...",
    "-",
    "?",
    "!",
];

/// Messages that are funny on their own (bonus when ranking samples).
const MADNESS_GEMS: &[&str] = &[
    "asdf",
    "pls work",
    "please work",
    "plz work",
    "work pls",
    "ugh",
    "yolo",
    "idk",
    "oops",
    "why",
    "fix again",
    "try again",
    "one more time",
    "final final",
    "actually fix",
    "maybe now",
    "maybe this",
    "aaa",
    "aaaa",
    "lol",
    "lmao",
    "help",
    "hmm",
];

const CLASSIC_TYPOS: &[&str] = &[
    "gti",
    "got",
    "igt",
    "gut",
    "gitt",
    "tgi",
    "sl",
    "cd..",
    "cd-",
    "ls-la",
    "pytohn",
    "pyhton",
    "ptyhon",
    "pyton",
    "pytho",
    "carg",
    "carog",
    "crago",
    "cagro",
    "dcoker",
    "dokcer",
    "docekr",
    "kubeclt",
    "kubetcl",
    "npmi",
    "nmp",
    "nom",
    "npx.",
    "npmx",
    "clea",
    "claer",
    "clera",
    "cler",
    "celar",
    "exi",
    "eixt",
    "exti",
    "quti",
    "grpe",
    "gerp",
    "pnmp",
    "ppnm",
    "yran",
    "yanr",
    "mkdri",
    "mkidr",
    "tch",
    "suod",
    "sduo",
    "sudp",
    "vmi",
    "nvmi",
    "nvao",
    "code.",
    "cd~",
    "sl-la",
    "lsl",
    "gitst",
    "gits",
    "gitstatus",
];

/// Real commands that must never be reported as typos even if they are 1-2 edits away from
/// a more frequent command (`npx` vs `npm`, `ls` vs `cd`, ...).
const KNOWN_COMMANDS: &[&str] = &[
    "ls",
    "ll",
    "la",
    "cd",
    "cp",
    "mv",
    "rm",
    "ln",
    "du",
    "df",
    "ps",
    "top",
    "htop",
    "kill",
    "git",
    "gh",
    "glab",
    "go",
    "npm",
    "npx",
    "pnpm",
    "pnpx",
    "yarn",
    "bun",
    "bunx",
    "node",
    "deno",
    "cargo",
    "rustc",
    "rustup",
    "python",
    "python3",
    "py",
    "pip",
    "pip3",
    "uv",
    "uvx",
    "pipx",
    "poetry",
    "conda",
    "code",
    "cat",
    "less",
    "more",
    "man",
    "ssh",
    "scp",
    "sftp",
    "make",
    "cmake",
    "curl",
    "wget",
    "docker",
    "podman",
    "kubectl",
    "k9s",
    "helm",
    "vim",
    "nvim",
    "vi",
    "nano",
    "emacs",
    "echo",
    "set",
    "get",
    "dir",
    "cls",
    "clear",
    "exit",
    "where",
    "which",
    "type",
    "sort",
    "tar",
    "zip",
    "unzip",
    "sed",
    "awk",
    "grep",
    "rg",
    "fd",
    "bat",
    "fzf",
    "tmux",
    "jq",
    "yq",
    "sudo",
    "su",
    "env",
    "export",
    "source",
    "history",
    "tree",
    "mkdir",
    "rmdir",
    "rd",
    "md",
    "touch",
    "chmod",
    "chown",
    "ping",
    "pwsh",
    "powershell",
    "cmd",
    "wsl",
    "winget",
    "choco",
    "scoop",
    "brew",
    "apt",
    "apt-get",
    "dnf",
    "yum",
    "pacman",
    "open",
    "start",
    "explorer",
    "claude",
    "codex",
    "gemini",
    "agy",
    "aider",
    "cursor",
    "opencode",
    "ollama",
    "hf",
    "java",
    "javac",
    "mvn",
    "gradle",
    "dotnet",
    "ruby",
    "gem",
    "rails",
    "php",
    "composer",
    "terraform",
    "tf",
    "aws",
    "gcloud",
    "az",
    "fly",
    "flyctl",
    "vercel",
    "netlify",
    "wrangler",
    "firebase",
    "supabase",
    "psql",
    "mysql",
    "sqlite3",
    "redis-cli",
    "mongo",
    "mongosh",
    "gpg",
    "openssl",
    "nslookup",
    "ipconfig",
    "ifconfig",
    "netstat",
    "tasklist",
    "taskkill",
    "head",
    "tail",
    "diff",
    "wc",
    "xargs",
    "find",
    "time",
    "date",
    "whoami",
    "hostname",
    "alias",
    "unset",
    "bash",
    "zsh",
    "sh",
    "fish",
    "nu",
    "exec",
    "eval",
    "test",
    "true",
    "false",
    "nvm",
    "fnm",
    "volta",
    "tsc",
    "tsx",
    "vite",
    "next",
    "jest",
    "vitest",
    "pytest",
    "black",
    "ruff",
    "mypy",
    "eslint",
    "prettier",
    "lsof",
    "fg",
    "bg",
    "jobs",
    "wait",
    "watch",
    "z",
    "zi",
    "j",
    "ni",
    "nr",
    "ri",
    "gi",
    "gl",
    "gp",
    "gc",
    "gs",
    "gd",
    "ga",
    "gco",
    "gcm",
    "gst",
    "pip3.12",
    "cls.",
    "start-process",
];

/// Substrings that mark a commit as written / co-written by a coding agent.
/// (needle, agent label). Checked against lowercased author/committer/trailers/body.
/// Needles are agent-specific emails, bot handles or product phrases, never bare first
/// names ("Claude", "Jules", "Devin" are also people), so human co-authors never match.
const AGENT_SIGNATURES: &[(&str, &str)] = &[
    ("copilot@users.noreply.github.com", "Copilot"),
    ("noreply@aider.chat", "Aider"),
    ("noreply@anthropic.com", "Claude"),
    ("claude code", "Claude"),
    ("claude.ai/code", "Claude"),
    ("claude[bot]", "Claude"),
    ("chatgpt-codex-connector", "Codex"),
    ("codex@openai.com", "Codex"),
    ("openai codex", "Codex"),
    ("copilot-swe-agent", "Copilot"),
    ("github copilot", "Copilot"),
    ("copilot[bot]", "Copilot"),
    ("cursoragent@cursor.com", "Cursor"),
    ("cursor[bot]", "Cursor"),
    ("gemini-code-assist", "Gemini"),
    ("gemini cli", "Gemini"),
    ("google-labs-jules", "Jules"),
    ("jules[bot]", "Jules"),
    ("devin-ai-integration", "Devin"),
    ("(aider)", "Aider"),
    ("ampcode.com", "Amp"),
    ("factory-droid", "Factory Droid"),
    ("droid@factory.ai", "Factory Droid"),
    ("opencode.ai", "OpenCode"),
    ("windsurf", "Windsurf"),
    ("codeium", "Windsurf"),
    ("sweep-ai", "Sweep"),
    ("coderabbit", "CodeRabbit"),
];

#[derive(Debug, Clone, Default)]
struct GitUserIdentity {
    emails: HashSet<String>,
    names: HashSet<String>,
    primary_email: Option<String>,
    primary_name: Option<String>,
}

impl GitUserIdentity {
    fn add_email(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        self.primary_email = Some(trimmed.to_string());
        self.emails.insert(trimmed.to_lowercase());
    }

    fn add_name(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        self.primary_name = Some(trimmed.to_string());
        self.names.insert(trimmed.to_lowercase());
    }

    fn is_empty(&self) -> bool {
        self.emails.is_empty() && self.names.is_empty()
    }

    fn display_label(&self) -> Option<&str> {
        self.primary_email
            .as_deref()
            .or(self.primary_name.as_deref())
    }

    fn matches(&self, author_email: &str, author_name: &str) -> bool {
        let email = author_email.trim().to_lowercase();
        if !email.is_empty() && self.emails.contains(&email) {
            return true;
        }
        let name = author_name.trim().to_lowercase();
        !name.is_empty() && self.names.contains(&name)
    }
}

#[derive(Debug, Default)]
struct RepoReport {
    repo_name: String,
    commits_in_year: u64,
    weekend_abandoned: bool,
    stash_count: u64,
    oldest_stash: Option<RawStash>,
    low_effort_commits: u64,
    swear_commits: u64,
    late_night_commits: u64,
    revert_commits: u64,
    madness_candidates: Vec<MadnessCandidate>,
    total_artifact_bytes: u64,
    dead_disk: Option<DeadRepoDisk>,
    agent_commits: u64,
    agent_signers: HashMap<String, u64>,
    /// True when the deadline cut this repo's analysis short.
    partial: bool,
}

#[derive(Debug, Clone)]
struct RawStash {
    repo_name: String,
    message: String,
    timestamp: i64,
}

#[derive(Debug, Clone)]
struct MadnessCandidate {
    message: String,
    is_swear: bool,
    is_low_effort: bool,
    is_interjection: bool,
    small_hours: bool,
    all_caps: bool,
}

/// One parsed commit from the year log.
#[derive(Debug, Clone, Default)]
struct CommitRecord {
    ts: i64,
    author_email: String,
    author_name: String,
    committer_email: String,
    committer_name: String,
    subject: String,
    agents: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct ShellForensics {
    histories_scanned: Vec<String>,
    total_commands: u64,
    command_counts: HashMap<String, u64>,
    typo_counts: HashMap<String, u64>,
    force_push_count: u64,
    rm_rf_count: u64,
    kill_9_count: u64,
    files_parsed: usize,
    cut_short: bool,
}

/// Collect Act III ("Dev Graveyard — Local .git + Shell History").
pub fn collect_dev_graveyard_act(config: &ScanConfig) -> DevGraveyardAct {
    collect_dev_graveyard_act_with_status(config).0
}

/// Like [`collect_dev_graveyard_act`]; the flag is true when the time budget cut any
/// part of the act short (repo discovery, repo analysis or shell history parsing).
pub fn collect_dev_graveyard_act_with_status(config: &ScanConfig) -> (DevGraveyardAct, bool) {
    let mut act = DevGraveyardAct::default();
    let now_ts = Utc::now().timestamp();

    let max_depth = if config.quick {
        config.max_repo_depth.min(2)
    } else {
        config.max_repo_depth
    };
    let scan_roots = discover_scan_roots(config);
    let git_available = is_git_available();
    let global_identity = if git_available {
        detect_global_git_identity(config)
    } else {
        GitUserIdentity::default()
    };

    // Shell history forensics start right away, alongside repo discovery + analysis:
    // they are cheap, and a huge (or slow, e.g. /mnt/c under WSL) dev root must not
    // eat the whole time budget before they get a turn.
    let history_paths = discover_shell_histories(config);
    let ((repos, discovery_cut, repo_reports), shell): (
        (Vec<PathBuf>, bool, Vec<RepoReport>),
        ShellForensics,
    ) = rayon::join(
        || {
            let (repos, cut) = discover_git_repos(&scan_roots, max_depth, config);
            let reports =
                analyze_all_repos(&repos, config, now_ts, git_available, &global_identity);
            (repos, cut, reports)
        },
        || analyze_shell_histories_with_budget(&history_paths, config),
    );

    if !scan_roots.is_empty() {
        act.notes.push(format!(
            "Scanned {} (max depth {max_depth}): found {}.",
            plural(scan_roots.len() as u64, "dev root", "dev roots"),
            plural(repos.len() as u64, "local git repo", "local git repos"),
        ));
    } else {
        act.notes
            .push("No existing dev root directories found to scan for git repos.".to_string());
    }
    if discovery_cut {
        act.notes
            .push("time budget hit: repo discovery stopped early".to_string());
    }

    if !repos.is_empty() && !git_available {
        act.notes.push(
            "Local git repositories were found, but `git` executable is unavailable in PATH."
                .to_string(),
        );
    } else if !repos.is_empty() && git_available {
        if global_identity.display_label().is_some() {
            act.notes.push(
                "Filtered commits to your configured git author identity (plus agent commits in your repos)."
                    .to_string(),
            );
        } else {
            act.notes.push(
                "No global git user identity configured; falling back to per-repo git config or all commits."
                    .to_string(),
            );
        }
    }

    let analyzed_count = repo_reports.len();
    let partial_repos = repo_reports.iter().filter(|r| r.partial).count();
    let analysis_cut = analyzed_count < repos.len() || partial_repos > 0;
    let cut_short = discovery_cut || analysis_cut || shell.cut_short;
    if analysis_cut {
        act.notes.push(format!(
            "time budget hit: analyzed {} of {} repos",
            group((analyzed_count - partial_repos) as u64),
            group(repos.len() as u64)
        ));
    }
    act.repos_scanned = repo_reports.len() as u64;
    let mut abandoned_names: Vec<String> = Vec::new();
    let mut oldest_raw_stash: Option<RawStash> = None;
    let mut madness_pool: Vec<MadnessCandidate> = Vec::new();
    let mut dead_repos: Vec<DeadRepoDisk> = Vec::new();
    let mut signers: HashMap<String, u64> = HashMap::new();
    for report in repo_reports {
        act.total_commits_in_year += report.commits_in_year;
        act.total_stashes += report.stash_count;
        act.low_effort_commits += report.low_effort_commits;
        act.swear_commits += report.swear_commits;
        act.late_night_commits += report.late_night_commits;
        act.revert_commits += report.revert_commits;
        act.agent_authored_commits += report.agent_commits;
        for (agent, cnt) in report.agent_signers {
            *signers.entry(agent).or_insert(0) += cnt;
        }
        act.total_artifact_bytes = act
            .total_artifact_bytes
            .saturating_add(report.total_artifact_bytes);

        if report.weekend_abandoned {
            act.weekend_startups_abandoned += 1;
            abandoned_names.push(scrub_paths(&report.repo_name));
        }
        if let Some(stash) = report.oldest_stash {
            let replace = match &oldest_raw_stash {
                None => true,
                Some(current) => {
                    stash.timestamp < current.timestamp
                        || (stash.timestamp == current.timestamp
                            && stash.repo_name < current.repo_name)
                }
            };
            if replace {
                oldest_raw_stash = Some(stash);
            }
        }
        madness_pool.extend(report.madness_candidates);
        if let Some(mut dead) = report.dead_disk {
            dead.repo_name = scrub_paths(&dead.repo_name);
            act.dead_artifact_bytes = act.dead_artifact_bytes.saturating_add(dead.bytes);
            dead_repos.push(dead);
        }
    }

    act.agent_commit_signers = top_named_counts(signers, 10);

    abandoned_names.sort();
    abandoned_names.truncate(10);
    act.abandoned_repo_names = abandoned_names;

    if let Some(stash) = oldest_raw_stash {
        let ref_ts = reference_timestamp_for_age(config.year, now_ts, stash.timestamp);
        let age_days = ((ref_ts - stash.timestamp) / 86_400).max(0);
        let date_str = DateTime::from_timestamp(stash.timestamp, 0)
            .map(|dt| dt.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "unknown".to_string());
        act.oldest_stash = Some(StashFossil {
            repo_name: scrub_paths(&stash.repo_name),
            message: truncate_chars(&scrub_paths(&stash.message), 100),
            age_days,
            date_str,
        });
    }

    act.commit_madness_samples = select_madness_samples(madness_pool, 6);

    dead_repos.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| a.repo_name.cmp(&b.repo_name))
    });
    dead_repos.truncate(5);
    act.heaviest_dead_repos = dead_repos;

    // Shell history forensics (computed concurrently above)
    if shell.cut_short {
        act.notes.push(format!(
            "time budget hit: parsed {} of {} shell histories",
            group(shell.files_parsed as u64),
            group(history_paths.len() as u64)
        ));
    }
    let typos = finalize_typos(&shell.command_counts, &shell.typo_counts);
    act.shell_histories_scanned = shell
        .histories_scanned
        .iter()
        .map(|h| scrub_paths(h))
        .collect();
    act.total_shell_commands = shell.total_commands;
    act.top_commands = top_named_counts(shell.command_counts, 8);
    for item in &mut act.top_commands {
        item.name = scrub_paths(&item.name);
    }
    act.typo_hall_of_fame = typos;
    for item in &mut act.typo_hall_of_fame {
        item.name = scrub_paths(&item.name);
    }
    act.force_push_count = shell.force_push_count;
    act.rm_rf_count = shell.rm_rf_count;
    act.kill_9_count = shell.kill_9_count;
    if !act.shell_histories_scanned.is_empty() {
        act.notes.push(format!(
            "Parsed {}: {}.",
            plural(
                act.shell_histories_scanned.len() as u64,
                "shell history file",
                "shell history files"
            ),
            plural(act.total_shell_commands, "command", "commands")
        ));
    }
    if config.redact {
        apply_redaction(&mut act);
    }
    act.available = act.repos_scanned > 0 || act.total_shell_commands > 0;
    act.roast_line = if !act.available && cut_short {
        // Nothing found *yet*: don't claim the graveyard is empty.
        "Ran out of time before the shovels hit anything. Run `workwrapped scan` for the full dig."
            .to_string()
    } else {
        scrub_paths(&build_roast_line(&act, config.year))
    };
    act.notes = act.notes.iter().map(|n| scrub_paths(n)).collect();
    (act, cut_short)
}

fn discover_scan_roots(config: &ScanConfig) -> Vec<PathBuf> {
    let candidates: Vec<PathBuf> = if !config.dev_roots.is_empty() {
        config.dev_roots.clone()
    } else {
        crate::collectors::discover_dev_roots(config.resolved_home().as_deref())
    };
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for path in candidates {
        if !path.is_dir() {
            continue;
        }
        let key = normalized_path_key(&path);
        if seen.insert(key) {
            roots.push(path);
        }
    }
    roots
}
/// True when there is not enough time left to *start* another unit of work (a repo, a
/// history file). Leaves a margin so in-flight git calls finish before the hard deadline.
fn near_deadline(config: &ScanConfig) -> bool {
    let margin = if config.quick {
        std::time::Duration::from_millis(900)
    } else {
        std::time::Duration::from_millis(250)
    };
    config.time_left().is_some_and(|left| left <= margin)
}

fn analyze_all_repos(
    repos: &[PathBuf],
    config: &ScanConfig,
    now_ts: i64,
    git_available: bool,
    global_identity: &GitUserIdentity,
) -> Vec<RepoReport> {
    repos
        .par_iter()
        .filter_map(|repo| {
            if near_deadline(config) {
                return None;
            }
            Some(analyze_repo(
                repo,
                config,
                now_ts,
                git_available,
                global_identity,
            ))
        })
        .collect()
}

/// Share of the remaining time budget repo discovery may use; the rest is left for
/// analyzing what it found.
const DISCOVERY_BUDGET_SHARE: f64 = 0.6;

/// Returns (repos, cut_short_by_deadline).
///
/// Roots under the home folder are walked first. With a deadline, discovery gets
/// [`DISCOVERY_BUDGET_SHARE`] of the remaining time, split evenly across the roots
/// still to walk (time a root doesn't use rolls over to the next one), so one huge or
/// slow root (a whole drive, a `/mnt/c` mount under WSL) can't starve the others or
/// leave nothing for repo analysis.
fn discover_git_repos(
    roots: &[PathBuf],
    max_depth: usize,
    config: &ScanConfig,
) -> (Vec<PathBuf>, bool) {
    let mut seen = HashSet::new();
    let mut repos = Vec::new();
    let mut cut = false;

    let roots = home_roots_first(roots, config.resolved_home().as_deref());
    let discovery_end = config
        .time_left()
        .map(|left| std::time::Instant::now() + left.mul_f64(DISCOVERY_BUDGET_SHARE));
    for (i, root) in roots.iter().enumerate() {
        if near_deadline(config) {
            cut = true;
            break;
        }
        let stop = discovery_end.map(|end| {
            let now = std::time::Instant::now();
            let roots_left = (roots.len() - i) as u32;
            now + end.saturating_duration_since(now) / roots_left
        });
        discover_repos_recursive(
            root, 0, max_depth, config, stop, &mut seen, &mut repos, &mut cut,
        );
    }

    repos.sort();
    (repos, cut)
}

/// Stable reorder: roots inside `home` first, everything else after.
fn home_roots_first(roots: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let home_key = home.map(normalized_path_key);
    let (mut inside, outside): (Vec<PathBuf>, Vec<PathBuf>) =
        roots.iter().cloned().partition(|root| {
            home_key.as_ref().is_some_and(|h| {
                let key = normalized_path_key(root);
                let sep = if cfg!(windows) { '\\' } else { '/' };
                key == *h || key.starts_with(&format!("{}{sep}", h.trim_end_matches(sep)))
            })
        });
    inside.extend(outside);
    inside
}

#[allow(clippy::too_many_arguments)]
fn discover_repos_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    config: &ScanConfig,
    stop: Option<std::time::Instant>,
    seen: &mut HashSet<String>,
    out: &mut Vec<PathBuf>,
    cut: &mut bool,
) {
    if dir.join(".git").exists() {
        let key = normalized_path_key(dir);
        if seen.insert(key) {
            out.push(dir.to_path_buf());
        }
        return;
    }
    // Past the depth budget, keep descending (up to 2 extra levels) only through pure
    // container folders (`projects/`, `work/clients/`...) so a root like `D:\\dev` still
    // reaches `D:\\dev\\projects\\group\\repo`; stop at anything that looks like a project.
    if depth >= max_depth && (depth >= max_depth + 2 || !is_container_dir(dir)) {
        return;
    }
    if near_deadline(config) || stop.is_some_and(|s| std::time::Instant::now() >= s) {
        *cut = true;
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        // Skip symlinks and non-directories to avoid loops and irrelevant files.
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if should_skip_dir(&name_str) {
            continue;
        }
        discover_repos_recursive(
            &entry.path(),
            depth + 1,
            max_depth,
            config,
            stop,
            seen,
            out,
            cut,
        );
    }
}

/// A folder that only groups other folders: no project manifest or source files.
fn is_container_dir(dir: &Path) -> bool {
    const PROJECT_MARKERS: &[&str] = &[
        "cargo.toml",
        "package.json",
        "pyproject.toml",
        "setup.py",
        "go.mod",
        "pom.xml",
        "build.gradle",
        "makefile",
        "cmakelists.txt",
        "gemfile",
        "composer.json",
        "readme.md",
        "readme",
        "src",
        "lib",
        "requirements.txt",
        "deno.json",
        "mix.exs",
        ".hg",
        ".svn",
    ];
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut subdirs = 0usize;
    for (i, entry) in entries.flatten().enumerate() {
        if i > 400 {
            return false;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if PROJECT_MARKERS.contains(&name.as_str()) {
            return false;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            subdirs += 1;
        } else if name.ends_with(".rs")
            || name.ends_with(".py")
            || name.ends_with(".ts")
            || name.ends_with(".js")
            || name.ends_with(".go")
            || name.ends_with(".java")
            || name.ends_with(".c")
            || name.ends_with(".cpp")
            || name.ends_with(".sln")
            || name.ends_with(".csproj")
        {
            return false;
        }
    }
    subdirs > 0
}

fn should_skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|skip| skip.eq_ignore_ascii_case(name))
}

fn normalized_path_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy().to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

fn is_git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
/// `git` with settings a scanned repo's own `.git/config` could otherwise use to run
/// programs (signature verification, fsmonitor, hooks, pagers). We only read history.
fn git_command() -> Command {
    let null_dev = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut cmd = Command::new("git");
    cmd.args(["-c", "log.showSignature=false"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "core.untrackedCache=false"])
        .args(["-c", &format!("core.hooksPath={null_dev}")])
        .args(["-c", "core.pager=cat"])
        .args(["-c", "gpg.program=false"])
        .args(["-c", "gpg.ssh.program=false"])
        .args(["-c", "gpg.x509.program=false"])
        .env("GIT_PAGER", "cat")
        .env_remove("GIT_EXTERNAL_DIFF")
        .stdin(std::process::Stdio::null());
    cmd
}

fn configure_git_env(cmd: &mut Command, config: &ScanConfig) {
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if let Some(ref home) = config.home_dir {
        cmd.env("HOME", home)
            .env("USERPROFILE", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env_remove("GIT_CONFIG_GLOBAL");
    }
}
fn run_git_global_stdout(config: &ScanConfig, args: &[&str]) -> Option<String> {
    let mut cmd = git_command();
    cmd.args(args);
    configure_git_env(&mut cmd, config);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn detect_global_git_identity(config: &ScanConfig) -> GitUserIdentity {
    let mut identity = GitUserIdentity::default();
    if let Some(emails) =
        run_git_global_stdout(config, &["config", "--global", "--get-all", "user.email"])
            .or_else(|| run_git_global_stdout(config, &["config", "--global", "user.email"]))
    {
        for line in emails.lines() {
            identity.add_email(line);
        }
    }
    if let Some(names) =
        run_git_global_stdout(config, &["config", "--global", "--get-all", "user.name"])
            .or_else(|| run_git_global_stdout(config, &["config", "--global", "user.name"]))
    {
        for line in names.lines() {
            identity.add_name(line);
        }
    }
    identity
}

fn effective_repo_identity(
    repo: &Path,
    config: &ScanConfig,
    global_identity: &GitUserIdentity,
) -> GitUserIdentity {
    let mut identity = global_identity.clone();
    if let Some(stdout) = run_git_stdout(
        repo,
        config,
        &["config", "--get-regexp", r"^user\.(email|name)$"],
    ) {
        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some((key, value)) = trimmed.split_once(char::is_whitespace) {
                if key.eq_ignore_ascii_case("user.email") {
                    identity.add_email(value);
                } else if key.eq_ignore_ascii_case("user.name") {
                    identity.add_name(value);
                }
            }
        }
    }
    identity
}
fn run_git_stdout(repo: &Path, config: &ScanConfig, args: &[&str]) -> Option<String> {
    let mut cmd = git_command();
    cmd.arg("-C").arg(repo).args(args);
    configure_git_env(&mut cmd, config);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn analyze_repo(
    repo: &Path,
    config: &ScanConfig,
    now_ts: i64,
    git_available: bool,
    global_identity: &GitUserIdentity,
) -> RepoReport {
    let repo_name = repo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| repo.to_string_lossy().into_owned());
    let mut report = RepoReport {
        repo_name: repo_name.clone(),
        ..Default::default()
    };

    let mut latest_commit_ts: Option<i64> = None;

    if git_available {
        let repo_identity = effective_repo_identity(repo, config, global_identity);
        // 1. Target-year commit log (with bodies for agent trailers) for commit counts & madness.
        let since = format!("{}-01-01 00:00:00", config.year);
        let until = format!("{}-12-31 23:59:59", config.year);
        let max_commits = if config.quick {
            QUICK_COMMITS_PER_REPO
        } else {
            MAX_COMMITS_PER_REPO
        };
        if let Some(stdout) = run_git_stdout(
            repo,
            config,
            &[
                "log",
                "--exclude=refs/stash",
                "--all",
                &format!("--since={since}"),
                &format!("--until={until}"),
                "--format=%x1e%ct%x1f%ae%x1f%an%x1f%ce%x1f%cn%x1f%s%x1f%b",
                "-n",
                max_commits,
            ],
        ) {
            let commits = parse_commit_log(&stdout);
            for c in select_user_commits(commits, &repo_identity) {
                tally_commit(&mut report, &c);
            }
        }
        if near_deadline(config) {
            report.partial = true;
            return report;
        }

        // 2. Total commits (up to 20) & first/last commit timestamps for Weekend Startups Abandoned + dead check.
        if let Some(stdout) = run_git_stdout(
            repo,
            config,
            &[
                "log",
                "--exclude=refs/stash",
                "--all",
                "--format=%ct%x1f%ae%x1f%an",
                "-n",
                "20",
            ],
        ) {
            let mut timestamps: Vec<i64> = Vec::new();
            let mut has_user_commit = repo_identity.is_empty();

            for line in stdout.lines() {
                let mut parts = line.splitn(3, '\x1f');
                let Some(ts_str) = parts.next() else {
                    continue;
                };
                let Ok(ts) = ts_str.trim().parse::<i64>() else {
                    continue;
                };
                let author_email = parts.next().unwrap_or("");
                let author_name = parts.next().unwrap_or("");
                timestamps.push(ts);
                if !has_user_commit && repo_identity.matches(author_email, author_name) {
                    has_user_commit = true;
                }
            }
            if !timestamps.is_empty() {
                let first_ts = *timestamps.iter().min().unwrap();
                let last_ts = *timestamps.iter().max().unwrap();
                latest_commit_ts = Some(last_ts);

                let first_in_year = DateTime::from_timestamp(first_ts, 0)
                    .map(|dt| dt.year() == config.year)
                    .unwrap_or(false);
                let span_secs = last_ts.saturating_sub(first_ts);
                let dec_3_ts = date_to_utc_ts(config.year, 12, 3, 0, 0, 0);
                let is_abandoned_age = (now_ts - last_ts >= 7 * 86_400) || (last_ts < dec_3_ts);
                if has_user_commit
                    && first_in_year
                    && timestamps.len() <= 5
                    && span_secs <= 72 * 3_600
                    && is_abandoned_age
                {
                    report.weekend_abandoned = true;
                }
            }
        }

        // 3. Stash archaeology.
        if near_deadline(config) {
            report.partial = true;
            return report;
        }
        if let Some(stdout) =
            run_git_stdout(repo, config, &["stash", "list", "--format=%ct%x1f%gs"])
        {
            for line in stdout.lines() {
                let Some((ts_str, msg)) = line.split_once('\x1f') else {
                    continue;
                };
                let Ok(ts) = ts_str.trim().parse::<i64>() else {
                    continue;
                };
                report.stash_count += 1;
                let replace = match &report.oldest_stash {
                    None => true,
                    Some(prev) => ts < prev.timestamp,
                };
                if replace {
                    report.oldest_stash = Some(RawStash {
                        repo_name: repo_name.clone(),
                        message: msg.trim().to_string(),
                        timestamp: ts,
                    });
                }
            }
        }
    }
    // 4. Disk Tax of Dead Dreams (top-level heavy artifact directories).
    let mut total_bytes: u64 = 0;
    let mut heaviest_kind: Option<(&str, u64)> = None;
    let walk_cap = if config.quick {
        QUICK_ARTIFACT_WALK_ENTRIES
    } else {
        MAX_ARTIFACT_WALK_ENTRIES
    };

    for &artifact in ARTIFACT_DIRS {
        if near_deadline(config) {
            report.partial = true;
            break;
        }
        let artifact_path = repo.join(artifact);
        if artifact_path.is_dir() {
            let bytes = dir_size_bounded(&artifact_path, walk_cap, config);
            if bytes > 0 {
                total_bytes = total_bytes.saturating_add(bytes);
                let replace = match heaviest_kind {
                    None => true,
                    Some((_, prev_bytes)) => bytes > prev_bytes,
                };
                if replace {
                    heaviest_kind = Some((artifact, bytes));
                }
            }
        }
    }
    report.total_artifact_bytes = total_bytes;
    if total_bytes > 0 {
        let effective_last_ts = latest_commit_ts.or_else(|| {
            fs::metadata(repo.join(".git"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|st| st.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
        });

        if let Some(last_ts) = effective_last_ts {
            let ref_ts = reference_timestamp_for_dead_check(config.year, now_ts, last_ts);
            let days_untouched = (ref_ts - last_ts) / 86_400;
            if days_untouched > 45 {
                let artifact_kind = heaviest_kind
                    .map(|(k, _)| k.to_string())
                    .unwrap_or_else(|| "artifacts".to_string());
                report.dead_disk = Some(DeadRepoDisk {
                    repo_name,
                    artifact_kind,
                    bytes: total_bytes,
                    days_untouched,
                });
            }
        }
    }
    report
}

/// Parse `git log --format=%x1e%ct%x1f%ae%x1f%an%x1f%ce%x1f%cn%x1f%s%x1f%b` output.
fn parse_commit_log(stdout: &str) -> Vec<CommitRecord> {
    let mut out = Vec::new();
    for record in stdout.split('\x1e') {
        let record = record.trim_start_matches(['\n', '\r']);
        if record.trim().is_empty() {
            continue;
        }
        let mut parts = record.splitn(7, '\x1f');
        let Some(ts) = parts.next().and_then(|t| t.trim().parse::<i64>().ok()) else {
            continue;
        };
        let author_email = parts.next().unwrap_or("").trim().to_string();
        let author_name = parts.next().unwrap_or("").trim().to_string();
        let committer_email = parts.next().unwrap_or("").trim().to_string();
        let committer_name = parts.next().unwrap_or("").trim().to_string();
        let subject = parts.next().unwrap_or("").trim().to_string();
        let body = parts.next().unwrap_or("");
        let agents = detect_commit_agents(
            &author_name,
            &author_email,
            &committer_name,
            &committer_email,
            body,
        );
        out.push(CommitRecord {
            ts,
            author_email,
            author_name,
            committer_email,
            committer_name,
            subject,
            agents,
        });
    }
    out
}

/// Which coding agents signed a commit (author/committer identity, Co-Authored-By /
/// Made-with trailers, "Generated with ..." footers). Empty = no agent signature.
fn detect_commit_agents(
    author_name: &str,
    author_email: &str,
    committer_name: &str,
    committer_email: &str,
    body: &str,
) -> Vec<&'static str> {
    let mut hay: Vec<String> = vec![
        format!("{author_name} <{author_email}>").to_lowercase(),
        format!("{committer_name} <{committer_email}>").to_lowercase(),
    ];
    for line in body.lines() {
        let l = line.trim().to_lowercase();
        if l.starts_with("co-authored-by:")
            || l.starts_with("co-developed-by:")
            || l.starts_with("made-with:")
            || l.starts_with("generated-by:")
            || l.contains("generated with")
            || l.contains("generated by")
        {
            hay.push(l);
        }
    }
    let mut found: Vec<&'static str> = Vec::new();
    for h in &hay {
        for (needle, agent) in AGENT_SIGNATURES {
            if h.contains(needle) && !found.contains(agent) {
                found.push(agent);
            }
        }
    }
    found
}

/// Keep the user's own commits plus agent commits that clearly belong to the user:
/// committed by the user, or in a repo where the only human author is the user.
fn select_user_commits(
    commits: Vec<CommitRecord>,
    identity: &GitUserIdentity,
) -> Vec<CommitRecord> {
    if identity.is_empty() {
        return commits;
    }
    let mut user_has_commit = false;
    let mut foreign_human = false;
    for c in &commits {
        if identity.matches(&c.author_email, &c.author_name) {
            user_has_commit = true;
        } else if !is_bot_identity(&c.author_name, &c.author_email)
            && detect_commit_agents(&c.author_name, &c.author_email, "", "", "").is_empty()
        {
            foreign_human = true;
        }
    }
    commits
        .into_iter()
        .filter(|c| {
            if identity.matches(&c.author_email, &c.author_name) {
                return true;
            }
            if c.agents.is_empty() {
                return false;
            }
            identity.matches(&c.committer_email, &c.committer_name)
                || (user_has_commit && !foreign_human)
        })
        .collect()
}

fn is_bot_identity(name: &str, email: &str) -> bool {
    let n = name.to_lowercase();
    let e = email.to_lowercase();
    n.ends_with("[bot]") || e.contains("[bot]") || n.contains("github-actions") || n == "web-flow"
}

fn tally_commit(report: &mut RepoReport, c: &CommitRecord) {
    report.commits_in_year += 1;
    if !c.agents.is_empty() {
        report.agent_commits += 1;
        for agent in &c.agents {
            *report
                .agent_signers
                .entry((*agent).to_string())
                .or_insert(0) += 1;
        }
    }
    let local_hour = DateTime::from_timestamp(c.ts, 0).map(|dt| dt.with_timezone(&Local).hour());
    let is_late_night = local_hour.is_some_and(|h| h < 5);
    if is_late_night {
        report.late_night_commits += 1;
    }
    let cls = classify_commit_message(&c.subject);
    if cls.is_low_effort {
        report.low_effort_commits += 1;
    }
    if cls.is_swear {
        report.swear_commits += 1;
    }
    if cls.is_revert {
        report.revert_commits += 1;
    }

    // Samples come from human-written messages only (agent commits still count above).
    if c.agents.is_empty() {
        let small_hours = local_hour.is_some_and(|h| (3..6).contains(&h));
        if let Some(cand) = madness_candidate(&c.subject, &cls, small_hours) {
            report.madness_candidates.push(cand);
        }
    }
}
fn date_to_utc_ts(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
    NaiveDate::from_ymd_opt(year, month, day)
        .and_then(|d| d.and_hms_opt(hour, min, sec))
        .map(|dt| dt.and_utc().timestamp())
        .unwrap_or(0)
}

fn reference_timestamp_for_dead_check(year: i32, now_ts: i64, latest_ts: i64) -> i64 {
    let year_start_ts = date_to_utc_ts(year, 1, 1, 0, 0, 0);
    let dec_10_ts = date_to_utc_ts(year, 12, 10, 23, 59, 59);
    let year_end_ts = date_to_utc_ts(year, 12, 31, 23, 59, 59);
    if now_ts >= year_start_ts && now_ts <= dec_10_ts {
        if latest_ts > now_ts {
            dec_10_ts
        } else {
            now_ts
        }
    } else if now_ts > dec_10_ts && now_ts <= year_end_ts {
        now_ts
    } else {
        dec_10_ts
    }
}

fn reference_timestamp_for_age(year: i32, now_ts: i64, event_ts: i64) -> i64 {
    let dec_10_ts = date_to_utc_ts(year, 12, 10, 23, 59, 59);
    if now_ts >= event_ts {
        now_ts
    } else {
        dec_10_ts.max(event_ts)
    }
}
#[derive(Debug, Default)]
struct CommitClassification {
    is_low_effort: bool,
    is_swear: bool,
    is_revert: bool,
    is_interjection: bool,
}
const INTERJECTION_WORDS: &[&str] = &[
    "ugh",
    "ughh",
    "ughhh",
    "argh",
    "arghh",
    "ok",
    "okay",
    "okk",
    "hmm",
    "hmmm",
    "hm",
    "pls",
    "plz",
    "please",
    "why",
    "help",
    "oops",
    "whoops",
    "lol",
    "lmao",
    "omg",
    "yay",
    "finally",
    "again",
    "maybe",
    "idk",
    "bruh",
    "nope",
    "yes",
    "no",
    "sigh",
    "meh",
    "welp",
    "work",
    "works",
    "now",
    "this",
    "time",
    "god",
    "dear",
    "lord",
    "fine",
    "whatever",
    "done",
    "it",
    "wip",
    "fix",
    "pray",
    "hopefully",
    "ffs",
    "wtf",
    "yolo",
    "ahh",
    "ahhh",
    "aaa",
    "aaaa",
];
/// Collapse whitespace, lowercase, strip trailing punctuation.
fn normalize_message(subject: &str) -> String {
    let collapsed = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_lowercase();
    let stripped = lower.trim_end_matches(['!', '.', '?']).trim().to_string();
    if stripped.is_empty() {
        lower
    } else {
        stripped
    }
}
fn looks_like_version(s: &str) -> bool {
    let t = s.trim_start_matches(['v', 'V']);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn classify_commit_message(subject: &str) -> CommitClassification {
    let trimmed = subject.trim();
    let lower = trimmed.to_lowercase();
    let normalized = normalize_message(trimmed);
    let char_count = trimmed.chars().count();

    let is_low_effort = !trimmed.is_empty()
        && ((char_count <= 4 && !looks_like_version(trimmed))
            || LOW_EFFORT_MESSAGES.contains(&lower.as_str())
            || LOW_EFFORT_MESSAGES.contains(&normalized.as_str()));
    let is_swear = has_swear_or_frustration(&lower);
    let is_revert = lower.starts_with("revert") || lower.contains("rollback");

    let words: Vec<&str> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has_upper = trimmed.chars().any(|c| c.is_uppercase());
    let is_interjection = !has_upper
        && !words.is_empty()
        && words.len() <= 4
        && char_count <= 24
        && !trimmed.contains(':')
        && (words
            .iter()
            .all(|w| INTERJECTION_WORDS.contains(w) || is_keyboard_mash(w))
            || matches!(
                words[0],
                "ugh"
                    | "argh"
                    | "omg"
                    | "pls"
                    | "plz"
                    | "please"
                    | "why"
                    | "sigh"
                    | "bruh"
                    | "welp"
                    | "finally"
                    | "ffs"
                    | "wtf"
            ));
    CommitClassification {
        is_low_effort,
        is_swear,
        is_revert,
        is_interjection,
    }
}
/// `asdf`, `aaaa`, `jkjkjk`, `qwerty`-style keyboard mashing.
fn is_keyboard_mash(word: &str) -> bool {
    let w = word.to_lowercase();
    if w.len() < 3 {
        return false;
    }
    let distinct: HashSet<char> = w.chars().collect();
    w.starts_with("asdf")
        || w.starts_with("qwer")
        || w.starts_with("zxcv")
        || w.starts_with("jkl")
        || (w.len() >= 4 && distinct.len() <= 2)
}
fn has_swear_or_frustration(lower: &str) -> bool {
    for token in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        if token.contains("fuck")
            || token.contains("shit")
            || matches!(
                token,
                "damn"
                    | "damned"
                    | "dammit"
                    | "damnit"
                    | "goddamn"
                    | "goddammit"
                    | "wtf"
                    | "ffs"
                    | "fml"
                    | "jfc"
                    | "hell"
                    | "crap"
                    | "crappy"
                    | "ugh"
                    | "ughh"
                    | "ughhh"
                    | "argh"
                    | "arghh"
                    | "screaming"
                    | "bloody"
                    | "bollocks"
                    | "stupid"
                    | "idiot"
                    | "dumb"
                    | "hate"
                    | "sucks"
            )
        {
            return true;
        }
    }
    false
}

/// Default / mechanical messages that are never "madness" even when repeated.
fn is_mechanical_message(normalized: &str) -> bool {
    normalized.starts_with("merge ")
        || normalized.starts_with("bump ")
        || normalized.starts_with("release")
        || normalized.starts_with("chore(release")
        || normalized.starts_with("revert \"")
        || looks_like_version(normalized)
        || matches!(
            normalized,
            "initial commit"
                | "first commit"
                | "init"
                | "initial"
                | "first"
                | "initial import"
                | "init commit"
                | "initial version"
        )
}
fn madness_candidate(
    subject: &str,
    cls: &CommitClassification,
    small_hours: bool,
) -> Option<MadnessCandidate> {
    let trimmed = subject.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = normalize_message(trimmed);
    if is_mechanical_message(&normalized) {
        return None;
    }
    let chars = trimmed.chars().count();
    let words = trimmed.split_whitespace().count();
    let alpha: usize = trimmed.chars().filter(|c| c.is_alphabetic()).count();
    let upper: usize = trimmed.chars().filter(|c| c.is_uppercase()).count();
    let all_caps = alpha >= 4 && upper * 10 >= alpha * 9 && chars <= MADNESS_MAX_CHARS;

    let keep = if cls.is_swear {
        chars <= MADNESS_SWEAR_MAX_CHARS
    } else {
        // Short messages are kept so repeated ones can be detected after aggregation.
        chars <= MADNESS_MAX_CHARS
            && (words <= 4 || cls.is_low_effort || cls.is_interjection || all_caps)
    };
    if !keep {
        return None;
    }
    Some(MadnessCandidate {
        message: trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
        is_swear: cls.is_swear,
        is_low_effort: cls.is_low_effort,
        is_interjection: cls.is_interjection,
        small_hours: small_hours && chars <= 20 && words <= 3,
        all_caps,
    })
}
struct MadnessGroup {
    display: String,
    count: u64,
    is_swear: bool,
    is_low_effort: bool,
    is_interjection: bool,
    small_hours: bool,
    all_caps: bool,
}
fn madness_score(g: &MadnessGroup) -> u32 {
    let norm = normalize_message(&g.display);
    let mut score = 0;
    if g.is_swear {
        score += 8;
    }
    if MADNESS_GEMS.contains(&norm.as_str()) || norm.split_whitespace().any(is_keyboard_mash) {
        score += 4;
    }
    if g.display
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .count()
        <= 1
    {
        score += 3; // ".", "-", "x"
    }
    if g.is_low_effort {
        score += 2;
    }
    if g.is_interjection {
        score += 2;
    }
    if g.small_hours {
        score += 2;
    }
    if g.all_caps {
        score += 2;
    }
    if g.count >= 3 {
        score += 2 + (g.count.min(12) as u32) / 3;
    }
    if g.display.contains("!!") || g.display.contains("??") || g.display.contains("...") {
        score += 1;
    }
    score
}

fn select_madness_samples(pool: Vec<MadnessCandidate>, limit: usize) -> Vec<String> {
    let mut groups: HashMap<String, MadnessGroup> = HashMap::new();
    for cand in pool {
        let key = normalize_message(&cand.message);
        let g = groups.entry(key).or_insert_with(|| MadnessGroup {
            display: cand.message.clone(),
            count: 0,
            is_swear: false,
            is_low_effort: false,
            is_interjection: false,
            small_hours: false,
            all_caps: false,
        });
        g.count += 1;
        g.is_swear |= cand.is_swear;
        g.is_low_effort |= cand.is_low_effort;
        g.is_interjection |= cand.is_interjection;
        g.small_hours |= cand.small_hours;
        g.all_caps |= cand.all_caps;
    }
    let mut ranked: Vec<(u32, MadnessGroup)> = groups
        .into_values()
        .filter(|g| {
            g.is_swear
                || g.is_low_effort
                || g.is_interjection
                || g.small_hours
                || g.all_caps
                // Repetition alone only counts for tiny, informal messages ("deploy" x4),
                // not structured ones ("State: Phase 1 complete" x12).
                || (g.count >= 3
                    && !g.display.contains(':')
                    && g.display.split_whitespace().count() <= 2
                    && g.display.chars().count() <= 16)
        })
        .map(|g| (madness_score(&g), g))
        .collect();
    ranked.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.display.len().cmp(&b.display.len()))
            .then_with(|| a.display.cmp(&b.display))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, g)| {
            let base = truncate_chars(&scrub_paths(&g.display), MADNESS_SWEAR_MAX_CHARS);
            if g.count >= 3 {
                format!("{base} ×{}", group(g.count))
            } else {
                base
            }
        })
        .collect()
}
fn dir_size_bounded(path: &Path, max_entries: usize, config: &ScanConfig) -> u64 {
    let mut total: u64 = 0;
    for (idx, entry) in WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .take(max_entries)
        .enumerate()
    {
        if idx % 512 == 0 && near_deadline(config) {
            break;
        }
        if let Ok(ent) = entry {
            if ent.file_type().is_file() {
                if let Ok(meta) = ent.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}
fn discover_shell_histories(config: &ScanConfig) -> Vec<PathBuf> {
    let candidates: Vec<PathBuf> = if !config.shell_history_paths.is_empty() {
        config.shell_history_paths.clone()
    } else {
        let mut defaults = Vec::new();
        let use_host_env = config.home_dir.is_none();

        // Respect explicit $HISTFILE when scanning the real host environment.
        if use_host_env {
            if let Some(histfile) = std::env::var_os("HISTFILE").filter(|v| !v.is_empty()) {
                defaults.push(PathBuf::from(histfile));
            }
        }
        let resolved_home = config.resolved_home();
        // Resolve Windows AppData / LocalAppData directories (either relative to overridden home or from env).
        let mut appdata_dirs: Vec<PathBuf> = Vec::new();
        let mut local_appdata_dirs: Vec<PathBuf> = Vec::new();
        if let Some(ref home) = config.home_dir {
            appdata_dirs.push(home.join("AppData").join("Roaming"));
            local_appdata_dirs.push(home.join("AppData").join("Local"));
        } else {
            if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
                appdata_dirs.push(PathBuf::from(appdata));
            }
            if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
            {
                local_appdata_dirs.push(PathBuf::from(local_appdata));
            }
            if let Some(ref home) = resolved_home {
                appdata_dirs.push(home.join("AppData").join("Roaming"));
                local_appdata_dirs.push(home.join("AppData").join("Local"));
            }
        }
        // Windows PowerShell 5 & 7 PSReadLine (ConsoleHost + VS Code integrated terminal) & Nushell.
        for appdata in &appdata_dirs {
            let ps_dir = appdata
                .join("Microsoft")
                .join("Windows")
                .join("PowerShell")
                .join("PSReadLine");
            defaults.push(ps_dir.join("ConsoleHost_history.txt"));
            defaults.push(ps_dir.join("Visual Studio Code Host_history.txt"));
            defaults.push(appdata.join("nushell").join("history.txt"));
        }
        // Windows Clink / Cmd & fast local-only WSL1 rootfs histories (never touch UNC \\wsl.localhost).
        for local_appdata in &local_appdata_dirs {
            defaults.push(local_appdata.join("clink").join(".history"));
            defaults.extend(discover_wsl_local_histories(local_appdata));
        }
        // Cross-platform home-directory shell histories (Git Bash / MSYS2 / Cygwin / macOS / Linux).
        if let Some(ref home) = resolved_home {
            defaults.push(home.join(".zsh_history"));
            defaults.push(home.join(".zhistory"));
            defaults.push(
                home.join(".local")
                    .join("share")
                    .join("zsh")
                    .join("history"),
            );
            defaults.push(home.join(".bash_history"));
            defaults.push(home.join(".history"));
            defaults.push(home.join(".mintty_history"));
            defaults.push(
                home.join(".local")
                    .join("share")
                    .join("fish")
                    .join("fish_history"),
            );
            defaults.push(home.join(".config").join("nushell").join("history.txt"));
        }

        // XDG overrides on Linux / macOS when scanning host environment.
        if use_host_env {
            if let Some(xdg_data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
                let xdg_data = PathBuf::from(xdg_data);
                defaults.push(xdg_data.join("fish").join("fish_history"));
                defaults.push(xdg_data.join("zsh").join("history"));
            }
            if let Some(xdg_config) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty())
            {
                let xdg_config = PathBuf::from(xdg_config);
                defaults.push(xdg_config.join("nushell").join("history.txt"));
            }
        }

        defaults
    };
    let mut seen = HashSet::new();
    let mut existing = Vec::new();
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let key = normalized_path_key(&path);
        if seen.insert(key) {
            existing.push(path);
        }
    }
    existing
}
fn discover_wsl_local_histories(local_appdata: &Path) -> Vec<PathBuf> {
    const WSL_DISTRO_MARKERS: &[&str] = &[
        "ubuntu",
        "debian",
        "canonical",
        "kali",
        "opensuse",
        "suse",
        "alpine",
        "fedora",
        "arch",
        "wsl",
    ];
    const WSL_HISTORY_FILES: &[&[&str]] = &[
        &[".bash_history"],
        &[".zsh_history"],
        &[".zhistory"],
        &[".local", "share", "fish", "fish_history"],
    ];
    let packages_dir = local_appdata.join("Packages");
    let Ok(entries) = fs::read_dir(&packages_dir) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for entry in entries.flatten() {
        let pkg_name = entry.file_name().to_string_lossy().to_lowercase();
        if !WSL_DISTRO_MARKERS.iter().any(|m| pkg_name.contains(m)) {
            continue;
        }
        // Only inspect local NTFS `LocalState/rootfs` (WSL1); skips WSL2 VHDX and avoids UNC stalls.
        let rootfs = entry.path().join("LocalState").join("rootfs");
        if !rootfs.is_dir() {
            continue;
        }
        let mut user_homes = Vec::new();
        if let Ok(homes) = fs::read_dir(rootfs.join("home")) {
            for home_entry in homes.flatten() {
                if home_entry
                    .file_type()
                    .map(|ft| ft.is_dir())
                    .unwrap_or(false)
                {
                    user_homes.push(home_entry.path());
                }
            }
        }
        let root_home = rootfs.join("root");
        if root_home.is_dir() {
            user_homes.push(root_home);
        }

        for user_home in user_homes {
            for rel in WSL_HISTORY_FILES {
                let mut candidate = user_home.clone();
                for part in *rel {
                    candidate.push(part);
                }
                if candidate.is_file() {
                    found.push(candidate);
                }
            }
        }
    }
    found
}

fn shell_label_for_path(path: &Path) -> String {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let full_normalized = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let is_wsl = full_normalized.contains("/localstate/rootfs/");

    if file_name.contains("visual studio code") {
        "PowerShell (VS Code)".to_string()
    } else if file_name.contains("consolehost") || file_name.contains("powershell") {
        "PowerShell".to_string()
    } else if file_name.contains("zsh")
        || file_name == ".zhistory"
        || full_normalized.contains("/zsh/")
    {
        if is_wsl {
            "WSL Zsh".to_string()
        } else {
            "Zsh".to_string()
        }
    } else if file_name.contains("bash") {
        if is_wsl {
            "WSL Bash".to_string()
        } else {
            "Bash".to_string()
        }
    } else if file_name.contains("fish") {
        if is_wsl {
            "WSL Fish".to_string()
        } else {
            "Fish".to_string()
        }
    } else if full_normalized.contains("/nushell/") {
        "Nushell".to_string()
    } else if full_normalized.contains("/clink/") {
        "Clink".to_string()
    } else if file_name.contains("mintty") {
        "Mintty".to_string()
    } else if !file_name.is_empty() {
        file_name
    } else {
        "Shell".to_string()
    }
}

#[cfg(test)]
fn analyze_shell_histories(paths: &[PathBuf]) -> ShellForensics {
    analyze_shell_histories_with_budget(paths, &ScanConfig::default())
}
fn analyze_shell_histories_with_budget(paths: &[PathBuf], config: &ScanConfig) -> ShellForensics {
    let mut forensics = ShellForensics::default();
    let mut seen_labels = HashSet::new();
    for path in paths {
        if near_deadline(config) {
            forensics.cut_short = true;
            break;
        }
        forensics.files_parsed += 1;
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let content = String::from_utf8_lossy(&bytes);
        let label = shell_label_for_path(path);
        let commands = parse_history_commands(&content, &label);
        if seen_labels.insert(label.clone()) {
            forensics.histories_scanned.push(label);
        } else {
            forensics.histories_scanned.push(
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(label),
            );
        }
        for (idx, cmd) in commands.iter().enumerate() {
            if idx % 4096 == 4095 && near_deadline(config) {
                forensics.cut_short = true;
                break;
            }
            let trimmed = cmd.trim();
            if trimmed.is_empty() {
                continue;
            }
            forensics.total_commands += 1;

            if let Some(base) = extract_base_command(trimmed) {
                *forensics.command_counts.entry(base.clone()).or_insert(0) += 1;
                if CLASSIC_TYPOS.contains(&base.as_str()) {
                    *forensics.typo_counts.entry(base).or_insert(0) += 1;
                }
            }
            if is_force_push(trimmed) {
                forensics.force_push_count += 1;
            }
            if is_rm_rf(trimmed) {
                forensics.rm_rf_count += 1;
            }
            if is_kill_9(trimmed) {
                forensics.kill_9_count += 1;
            }
        }
    }
    forensics
}

fn parse_history_commands(content: &str, label: &str) -> Vec<String> {
    let label_lower = label.to_lowercase();
    let is_fish = label_lower.contains("fish")
        || content
            .lines()
            .take(20)
            .any(|l| l.trim_start().starts_with("- cmd: "));

    if is_fish {
        return content
            .lines()
            .filter_map(|line| {
                let stripped = line.trim_start().strip_prefix("- cmd: ")?;
                let cmd = stripped.trim().replace("\\n", " ");
                if cmd.is_empty() {
                    None
                } else {
                    Some(cmd)
                }
            })
            .collect();
    }
    let is_powershell = label_lower.contains("powershell");
    let is_nushell = label_lower.contains("nushell");
    let raw_lines: Vec<&str> = content.lines().collect();
    let mut commands = Vec::new();
    let mut i = 0;
    while i < raw_lines.len() {
        let raw = raw_lines[i].trim();
        if raw.is_empty() || is_bash_timestamp_line(raw) {
            i += 1;
            continue;
        }

        let mut combined = strip_zsh_extended_prefix(raw).trim().to_string();

        while i + 1 < raw_lines.len() {
            let next_raw = raw_lines[i + 1];
            let next_trimmed = next_raw.trim();

            if next_trimmed.is_empty()
                || is_bash_timestamp_line(next_trimmed)
                || has_zsh_extended_prefix(next_trimmed)
            {
                break;
            }
            if (is_powershell && combined.ends_with('`'))
                || is_backslash_continuation(&combined, next_raw)
            {
                combined.pop();
                let trimmed_end = combined.trim_end().len();
                combined.truncate(trimmed_end);
                if !combined.is_empty() {
                    combined.push(' ');
                }
                combined.push_str(next_trimmed);
                i += 1;
            } else {
                break;
            }
        }

        if is_nushell && combined.contains("<\\n>") {
            combined = combined.replace("<\\n>", " ");
        }

        let final_cmd = combined.trim();
        if !final_cmd.is_empty() {
            commands.push(final_cmd.to_string());
        }
        i += 1;
    }
    commands
}

fn is_bash_timestamp_line(line: &str) -> bool {
    if let Some(rest) = line.strip_prefix('#') {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}
fn has_zsh_extended_prefix(line: &str) -> bool {
    strip_zsh_extended_prefix(line).len() != line.len()
}
fn is_backslash_continuation(current: &str, next_raw: &str) -> bool {
    let trailing_bs = current.bytes().rev().take_while(|&b| b == b'\\').count();
    if trailing_bs % 2 == 0 {
        return false;
    }
    let before_bs = &current[..current.len() - 1];
    if before_bs.is_empty() || before_bs.ends_with(char::is_whitespace) {
        return true;
    }

    let next_trimmed = next_raw.trim_start();
    if next_raw.starts_with(char::is_whitespace)
        || next_trimmed.starts_with('-')
        || next_trimmed.starts_with('|')
        || next_trimmed.starts_with("&&")
        || next_trimmed.starts_with("||")
    {
        return true;
    }

    // Do not merge a standalone command that merely ends with a Windows path (e.g., `cd C:\dev\`).
    let last_token = current.split_whitespace().last().unwrap_or("");
    let looks_like_windows_path = last_token.contains(":\\")
        || last_token.starts_with(".\\")
        || last_token.starts_with("..\\")
        || (last_token.len() > 1 && last_token[..last_token.len() - 1].contains('\\'));
    !looks_like_windows_path
}

fn strip_zsh_extended_prefix(line: &str) -> &str {
    let Some(after_prefix) = line.strip_prefix(": ") else {
        return line;
    };
    let Some((meta, cmd)) = after_prefix.split_once(';') else {
        return line;
    };
    let Some((ts_part, dur_part)) = meta.split_once(':') else {
        return line;
    };
    let ts_ok = !ts_part.is_empty() && ts_part.chars().all(|c| c.is_ascii_digit());
    let dur_ok = !dur_part.is_empty() && dur_part.chars().all(|c| c.is_ascii_digit());
    if ts_ok && dur_ok {
        cmd
    } else {
        line
    }
}
fn extract_base_command(cmd: &str) -> Option<String> {
    let mut first_non_empty: Option<&str> = None;
    for token in cmd.split_whitespace() {
        if first_non_empty.is_none() {
            first_non_empty = Some(token);
        }
        // Skip leading inline environment assignments like `RUST_LOG=debug cargo test`.
        if is_env_assignment(token) {
            continue;
        }
        let cleaned = token.trim_matches(&['"', '\'', '(', '{'][..]);
        if cleaned.is_empty() || cleaned.starts_with('#') {
            return None;
        }
        return Some(cleaned.to_lowercase());
    }

    first_non_empty.map(|t| t.to_lowercase())
}
fn is_env_assignment(token: &str) -> bool {
    let Some((key, _)) = token.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.chars().next().unwrap_or('0').is_ascii_digit()
}

fn split_command_segments(cmd: &str) -> Vec<Vec<String>> {
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();

    for raw in cmd.split_whitespace() {
        let lower = raw.to_lowercase();
        if matches!(lower.as_str(), "&&" | "||" | ";" | "|") {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            continue;
        }
        if lower.contains(';') {
            let parts: Vec<&str> = lower.split(';').collect();
            for (idx, part) in parts.iter().enumerate() {
                if !part.is_empty() {
                    current.push((*part).to_string());
                }
                if idx + 1 < parts.len() && !current.is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            }
            continue;
        }

        current.push(lower);
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

fn is_force_push(cmd: &str) -> bool {
    for tokens in split_command_segments(cmd) {
        let Some(git_idx) = tokens.iter().position(|t| {
            t == "git" || t == "git.exe" || t.ends_with("/git") || t.ends_with("\\git.exe")
        }) else {
            continue;
        };

        let after_git = &tokens[git_idx + 1..];
        let Some(push_idx) = after_git.iter().position(|t| t == "push") else {
            continue;
        };
        let matched = after_git[push_idx + 1..].iter().any(|t| {
            t == "-f"
                || t == "--force"
                || t == "--force-with-lease"
                || t.starts_with("--force-with-lease=")
                || t == "+main"
                || t == "+master"
                || t.starts_with("+main:")
                || t.starts_with("+master:")
                || (t.starts_with('+') && (t.ends_with(":main") || t.ends_with(":master")))
                || (t.starts_with('-')
                    && !t.starts_with("--")
                    && t.len() > 1
                    && t[1..].chars().all(|c| c.is_ascii_alphabetic())
                    && t.contains('f'))
        });

        if matched {
            return true;
        }
    }
    false
}

fn is_rm_rf(cmd: &str) -> bool {
    for tokens in split_command_segments(cmd) {
        // Unix `rm` (or PowerShell `rm` alias) with both recursive and force flags (`rm -rf`, `rm -fr`, `rm -r -f`, `rm -r -fo`).
        if let Some(rm_idx) = tokens
            .iter()
            .position(|t| t == "rm" || t == "rm.exe" || t.ends_with("/rm"))
        {
            let mut has_r = false;
            let mut has_f = false;
            for tok in &tokens[rm_idx + 1..] {
                if tok == "--" {
                    break;
                }
                if tok == "--recursive" || tok == "-recurse" || tok == "-rec" {
                    has_r = true;
                } else if tok == "--force" || tok == "-force" || tok == "-fo" {
                    has_f = true;
                } else if tok.starts_with('-')
                    && !tok.starts_with("--")
                    && tok.len() > 1
                    && tok.len() <= 6
                    && tok[1..]
                        .chars()
                        .all(|c| matches!(c, 'r' | 'f' | 'v' | 'd' | 'p' | 'i'))
                {
                    if tok[1..].contains('r') {
                        has_r = true;
                    }
                    if tok[1..].contains('f') {
                        has_f = true;
                    }
                }
            }
            if has_r && has_f {
                return true;
            }
        }

        // PowerShell `Remove-Item` (and aliases) with `-Recurse`/`-r` and `-Force`/`-fo`/`-f`.
        if let Some(ri_idx) = tokens.iter().position(|t| {
            matches!(
                t.as_str(),
                "remove-item" | "ri" | "del" | "erase" | "rd" | "rmdir"
            )
        }) {
            let mut has_recurse = false;
            let mut has_force = false;
            for tok in &tokens[ri_idx + 1..] {
                if matches!(tok.as_str(), "-recurse" | "-rec" | "-r") {
                    has_recurse = true;
                } else if matches!(tok.as_str(), "-force" | "-fo" | "-f") {
                    has_force = true;
                }
            }
            if has_recurse && has_force {
                return true;
            }
        }
        // Windows CMD `rd /s /q` and `rmdir /s /q`.
        if let Some(rd_idx) = tokens
            .iter()
            .position(|t| matches!(t.as_str(), "rd" | "rmdir" | "rd.exe" | "rmdir.exe"))
        {
            let mut has_s = false;
            let mut has_q = false;
            for tok in &tokens[rd_idx + 1..] {
                if tok == "/s" || tok == "-s" {
                    has_s = true;
                } else if tok == "/q" || tok == "-q" {
                    has_q = true;
                } else if tok == "/s/q" || tok == "/q/s" {
                    has_s = true;
                    has_q = true;
                }
            }
            if has_s && has_q {
                return true;
            }
        }
    }

    false
}
fn is_kill_9(cmd: &str) -> bool {
    for tokens in split_command_segments(cmd) {
        // `kill -9`, `kill -KILL`, `kill -SIGKILL`, `kill -s 9`, `pkill -9`, `killall -9`
        if let Some(kill_idx) = tokens.iter().position(|t| {
            t == "kill"
                || t == "pkill"
                || t == "killall"
                || t.ends_with("/kill")
                || t.ends_with("/pkill")
                || t.ends_with("/killall")
        }) {
            let args = &tokens[kill_idx + 1..];
            for (i, tok) in args.iter().enumerate() {
                if matches!(
                    tok.as_str(),
                    "-9" | "-kill"
                        | "-sigkill"
                        | "-s9"
                        | "--signal=9"
                        | "--signal=kill"
                        | "--signal=sigkill"
                        | "-force"
                        | "-fo"
                ) {
                    return true;
                }
                if (tok == "-s" || tok == "--signal")
                    && args
                        .get(i + 1)
                        .map(|next| next == "9" || next == "kill" || next == "sigkill")
                        .unwrap_or(false)
                {
                    return true;
                }
            }
        }

        // Windows `taskkill /F`
        if let Some(tk_idx) = tokens
            .iter()
            .position(|t| t == "taskkill" || t == "taskkill.exe" || t.ends_with("\\taskkill.exe"))
        {
            if tokens[tk_idx + 1..].iter().any(|t| t == "/f" || t == "-f") {
                return true;
            }
        }

        // PowerShell `Stop-Process -Force`
        if let Some(sp_idx) = tokens
            .iter()
            .position(|t| t == "stop-process" || t == "spps")
        {
            if tokens[sp_idx + 1..]
                .iter()
                .any(|t| t == "-force" || t == "-fo")
            {
                return true;
            }
        }
    }

    false
}
/// Optimal-string-alignment (Damerau) edit distance; transpositions cost 1.
fn damerau_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[n][m]
}

fn is_plausible_command_token(tok: &str) -> bool {
    !tok.is_empty()
        && tok
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'))
        && tok.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

/// Build the typo hall of fame: known classic typos plus rare tokens 1-2 edits away from a
/// frequently used command. Only typos made at least twice are reported.
fn finalize_typos(
    command_counts: &HashMap<String, u64>,
    classic_counts: &HashMap<String, u64>,
) -> Vec<NamedCount> {
    let mut top: Vec<(&String, &u64)> = command_counts.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let top_names: HashSet<&str> = top.iter().take(8).map(|(n, _)| n.as_str()).collect();
    let frequent: Vec<(&str, u64)> = top
        .iter()
        .filter(|(_, c)| **c >= 5)
        .take(60)
        .map(|(n, c)| (n.as_str(), **c))
        .collect();

    let mut typos: HashMap<String, u64> = HashMap::new();
    for (name, cnt) in classic_counts {
        if *cnt >= 2 && !KNOWN_COMMANDS.contains(&name.as_str()) {
            typos.insert(name.clone(), *cnt);
        }
    }
    for (tok, cnt) in command_counts {
        let cnt = *cnt;
        if cnt < 2 || typos.contains_key(tok) || top_names.contains(tok.as_str()) {
            continue;
        }
        if tok.chars().count() < 3
            || !is_plausible_command_token(tok)
            || KNOWN_COMMANDS.contains(&tok.as_str())
        {
            continue;
        }
        let hit = frequent.iter().any(|(target, tcount)| {
            if *target == tok.as_str() || *tcount < cnt.saturating_mul(3) {
                return false;
            }
            let dist = damerau_distance(tok, target);
            let max_dist = if target.chars().count() >= 5 { 2 } else { 1 };
            // A prefix of a longer command (`clea` -> `clear`) or a close misspelling.
            dist >= 1 && dist <= max_dist && !target.starts_with(&format!("{tok}-"))
        });
        if hit {
            typos.insert(tok.clone(), cnt);
        }
    }

    top_named_counts(typos, 8)
}
fn top_named_counts(counts: HashMap<String, u64>, limit: usize) -> Vec<NamedCount> {
    let mut items: Vec<NamedCount> = counts
        .into_iter()
        .map(|(name, count)| NamedCount { name, count })
        .collect();
    items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    items.truncate(limit);
    items
}
fn truncate_chars(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_string();
    }
    if max_chars <= 3 {
        return input.chars().take(max_chars).collect();
    }
    let prefix: String = input.chars().take(max_chars - 3).collect();
    format!("{prefix}...")
}
fn apply_redaction(act: &mut DevGraveyardAct) {
    let mut repo_map: HashMap<String, String> = HashMap::new();
    let mut next_id: usize = 1;
    let mut alias = |name: &str| -> String {
        if let Some(existing) = repo_map.get(name) {
            return existing.clone();
        }
        let label = format!("repo-{next_id:02}");
        next_id += 1;
        repo_map.insert(name.to_string(), label.clone());
        label
    };

    for name in &mut act.abandoned_repo_names {
        *name = alias(name);
    }
    if let Some(ref mut stash) = act.oldest_stash {
        stash.repo_name = alias(&stash.repo_name);
        stash.message = "[redacted stash message]".to_string();
    }
    for dead in &mut act.heaviest_dead_repos {
        dead.repo_name = alias(&dead.repo_name);
    }
    if !act.commit_madness_samples.is_empty() {
        act.commit_madness_samples = act
            .commit_madness_samples
            .iter()
            .enumerate()
            .map(|(idx, _)| format!("[redacted chaotic commit #{}]", idx + 1))
            .collect();
    }
}

fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
fn build_roast_line(act: &DevGraveyardAct, year: i32) -> String {
    if !act.available {
        return format!(
            "Either your {year} dev graveyard is spotless, or you buried the bodies somewhere else."
        );
    }

    let mut clauses: Vec<String> = Vec::new();

    if act.weekend_startups_abandoned > 0 {
        clauses.push(format!(
            "You birthed and abandoned {} in {year}",
            plural(
                act.weekend_startups_abandoned,
                "weekend startup",
                "weekend startups"
            )
        ));
    } else if act.repos_scanned > 0 && act.total_commits_in_year > 0 {
        clauses.push(format!(
            "You logged {} across {} in {year}",
            plural(act.total_commits_in_year, "commit", "commits"),
            plural(act.repos_scanned, "local repo", "local repos")
        ));
    }
    if let Some(ref stash) = act.oldest_stash {
        if stash.age_days >= 7 {
            clauses.push(format!(
                "left a git stash fossilizing in `{}` for {}",
                stash.repo_name,
                plural(stash.age_days.max(0) as u64, "day", "days")
            ));
        }
    }
    if act.dead_artifact_bytes >= 50 * 1024 * 1024 {
        clauses.push(format!(
            "donated {} of SSD real estate to dead build artifacts",
            format_bytes_human(act.dead_artifact_bytes)
        ));
    }

    if act.force_push_count > 0 {
        clauses.push(format!(
            "hit `git push --force` {} like history is a suggestion",
            plural(act.force_push_count, "time", "times")
        ));
    } else if let Some(top_typo) = act.typo_hall_of_fame.first() {
        clauses.push(format!(
            "typed `{}` {} hoping the shell would understand",
            top_typo.name,
            plural(top_typo.count, "time", "times")
        ));
    } else if act.swear_commits > 0 {
        clauses.push(format!(
            "vented into {}",
            plural(act.swear_commits, "commit message", "commit messages")
        ));
    } else if act.low_effort_commits > 0 {
        clauses.push(format!(
            "phoned in {}",
            plural(
                act.low_effort_commits,
                "low-effort commit message",
                "low-effort commit messages"
            )
        ));
    }
    if clauses.is_empty() {
        if act.total_shell_commands > 0 {
            return format!(
                "You ran {} in {year} and somehow left the evidence behind.",
                plural(act.total_shell_commands, "shell command", "shell commands")
            );
        }
        return format!("Your {year} dev graveyard is suspiciously tidy.");
    }
    if clauses.len() == 1 {
        format!("{}.", clauses[0])
    } else {
        let last = clauses.pop().unwrap();
        format!("{}, and {}.", clauses.join(", "), last)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::TempDir;
    fn run_git_as(
        dir: &Path,
        args: &[&str],
        date_override: Option<&str>,
        author_name: &str,
        author_email: &str,
    ) {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", author_name)
            .env("GIT_AUTHOR_EMAIL", author_email)
            .env("GIT_COMMITTER_NAME", author_name)
            .env("GIT_COMMITTER_EMAIL", author_email);
        if let Some(date) = date_override {
            cmd.env("GIT_AUTHOR_DATE", date)
                .env("GIT_COMMITTER_DATE", date);
        }
        let output = cmd.output().expect("git command should spawn");
        assert!(
            output.status.success(),
            "git {:?} failed in {:?}: stdout={} stderr={}",
            args,
            dir,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn run_git(dir: &Path, args: &[&str], date_override: Option<&str>) {
        run_git_as(dir, args, date_override, "Test Dev", "dev@example.com");
    }

    fn git_commit_file(dir: &Path, filename: &str, content: &str, msg: &str, date: &str) {
        fs::write(dir.join(filename), content).expect("write file");
        run_git(dir, &["add", filename], Some(date));
        run_git(dir, &["commit", "-m", msg], Some(date));
    }

    fn git_commit_file_as(
        dir: &Path,
        filename: &str,
        content: &str,
        msg: &str,
        date: &str,
        author_name: &str,
        author_email: &str,
    ) {
        fs::write(dir.join(filename), content).expect("write file");
        run_git_as(
            dir,
            &["add", filename],
            Some(date),
            author_name,
            author_email,
        );
        run_git_as(
            dir,
            &["commit", "-m", msg],
            Some(date),
            author_name,
            author_email,
        );
    }

    fn write_test_gitconfig(home: &Path, name: &str, email: &str) {
        fs::write(
            home.join(".gitconfig"),
            format!("[user]\n\tname = {name}\n\temail = {email}\n"),
        )
        .expect("write .gitconfig");
    }

    fn local_timestamp_git_date(year: i32, month: u32, day: u32, hour: u32, min: u32) -> String {
        let local_dt = Local
            .with_ymd_and_hms(year, month, day, hour, min, 0)
            .single()
            .expect("valid local datetime");
        format!("@{} +0000", local_dt.timestamp())
    }

    #[test]
    fn end_to_end_graveyard_git_and_shells() {
        let tmp = TempDir::new().expect("tempdir");
        write_test_gitconfig(tmp.path(), "Test Dev", "dev@example.com");
        let dev_root = tmp.path().join("dev");
        fs::create_dir_all(&dev_root).expect("create dev_root");
        // --- Repo 1: active-chaos (active repo, 7 commits, oldest stash, live artifact dir) ---
        let active_repo = dev_root.join("active-chaos");
        fs::create_dir_all(&active_repo).expect("create active_repo");
        run_git(&active_repo, &["init"], None);

        let daytime_mar = local_timestamp_git_date(2026, 3, 10, 14, 0);
        let daytime_apr = local_timestamp_git_date(2026, 4, 10, 15, 0);
        let late_night_jun = local_timestamp_git_date(2026, 6, 15, 2, 30);
        let daytime_jul = local_timestamp_git_date(2026, 7, 1, 11, 0);
        let daytime_aug = local_timestamp_git_date(2026, 8, 12, 16, 0);
        let daytime_sep = local_timestamp_git_date(2026, 9, 5, 13, 0);
        let recent_dec = local_timestamp_git_date(2026, 12, 9, 14, 0);

        git_commit_file(&active_repo, "a.txt", "1", "initial setup", &daytime_mar);
        git_commit_file(&active_repo, "a.txt", "2", "wip", &daytime_apr);
        git_commit_file(&active_repo, "a.txt", "3", "fix", &daytime_jul);
        git_commit_file(
            &active_repo,
            "a.txt",
            "4",
            "wtf why is this broken at 2am",
            &late_night_jun,
        );
        git_commit_file(
            &active_repo,
            "a.txt",
            "5",
            "Revert \"broken migration\"",
            &daytime_aug,
        );
        git_commit_file(
            &active_repo,
            "a.txt",
            "6",
            "rollback auth change fucking hell",
            &daytime_sep,
        );
        git_commit_file(
            &active_repo,
            "a.txt",
            "7",
            "ship clean feature",
            &recent_dec,
        );

        // Create oldest stash (dated 2026-01-05).
        fs::write(active_repo.join("a.txt"), "stashed draft").expect("modify tracked file");
        run_git(
            &active_repo,
            &["stash", "push", "-m", "old auth refactor"],
            Some("2026-01-05T10:00:00Z"),
        );

        // Live repo artifact dir (counts in total_artifact_bytes, NOT dead_artifact_bytes).
        fs::create_dir_all(active_repo.join("target")).expect("create target dir");
        fs::write(
            active_repo.join("target").join("debug.bin"),
            vec![0u8; 1024],
        )
        .expect("write target bin");
        // --- Repo 2: weekend-ai-saas (abandoned weekend startup + dead node_modules + newer stash) ---
        let dead_repo = dev_root.join("weekend-ai-saas");
        fs::create_dir_all(&dead_repo).expect("create dead_repo");
        run_git(&dead_repo, &["init"], None);

        let jan_sat = local_timestamp_git_date(2026, 1, 10, 10, 0);
        let jan_sun = local_timestamp_git_date(2026, 1, 11, 18, 0);
        git_commit_file(
            &dead_repo,
            "README.md",
            "# Unicorn",
            "init weekend unicorn",
            &jan_sat,
        );
        git_commit_file(
            &dead_repo,
            "index.html",
            "<h1>Soon</h1>",
            "add landing page",
            &jan_sun,
        );

        // Newer stash (dated 2026-03-01) so we verify oldest_stash picks Repo 1.
        fs::write(dead_repo.join("README.md"), "# Pivoted").expect("modify README");
        run_git(
            &dead_repo,
            &["stash", "push", "-m", "newer pivot"],
            Some("2026-03-01T10:00:00Z"),
        );

        // Heavy fake node_modules in dead repo -> counts in dead_artifact_bytes & heaviest_dead_repos.
        fs::create_dir_all(dead_repo.join("node_modules").join("left-pad"))
            .expect("create node_modules");
        fs::write(
            dead_repo
                .join("node_modules")
                .join("left-pad")
                .join("bundle.js"),
            vec![42u8; 8192],
        )
        .expect("write bundle");

        // --- Nested repo inside skipped `node_modules` directory (must be ignored!) ---
        let skipped_nested = dev_root.join("node_modules").join("ignored-pkg");
        fs::create_dir_all(&skipped_nested).expect("create skipped nested");
        run_git(&skipped_nested, &["init"], None);
        // --- Synthetic shell histories: Zsh, PowerShell, Fish ---
        let zsh_path = tmp.path().join(".zsh_history");
        fs::write(
            &zsh_path,
            concat!(
                ": 1700000000:0;git status\n",
                ": 1700000010:0;gti status\n",
                ": 1700000020:0;git push --force origin main\n",
                ": 1700000030:0;rm -rf ./dist\n",
                ": 1700000040:0;kill -9 4321\n",
            ),
        )
        .expect("write zsh_history");
        let ps_path = tmp.path().join("ConsoleHost_history.txt");
        fs::write(
            &ps_path,
            concat!(
                "cargo test\n",
                "Remove-Item -Recurse -Force ./build\n",
                "Stop-Process -Name node -Force\n",
                "taskkill /F /PID 999\n",
                "cd..\n",
                "carog build\n",
            ),
        )
        .expect("write ConsoleHost_history.txt");
        let fish_path = tmp.path().join("fish_history");
        fs::write(
            &fish_path,
            concat!(
                "- cmd: git push -f\n",
                "  when: 1700000100\n",
                "- cmd: gti commit -m \"oops\"\n",
                "  when: 1700000200\n",
                "- cmd: sl\n",
                "  when: 1700000300\n",
            ),
        )
        .expect("write fish_history");
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            dev_roots: vec![dev_root],
            shell_history_paths: vec![zsh_path, ps_path, fish_path],
            max_repo_depth: 3,
            ..Default::default()
        };

        let act = collect_dev_graveyard_act(&config);

        assert!(act.available);
        assert_eq!(act.repos_scanned, 2);
        assert_eq!(act.total_commits_in_year, 9);
        assert_eq!(act.weekend_startups_abandoned, 1);
        assert_eq!(act.abandoned_repo_names, vec!["weekend-ai-saas"]);
        assert!(act
            .notes
            .iter()
            .any(|n| n.contains("Filtered commits to your configured git author")));
        assert!(!act.notes.iter().any(|n| n.contains("dev@example.com")));
        // Stash fossil checks
        assert_eq!(act.total_stashes, 2);
        let fossil = act.oldest_stash.as_ref().expect("oldest_stash present");
        assert_eq!(fossil.repo_name, "active-chaos");
        assert_eq!(fossil.date_str, "2026-01-05");
        assert!(fossil.message.contains("old auth refactor"));
        assert!(fossil.age_days > 0);
        // Commit message descent into madness
        assert_eq!(act.low_effort_commits, 2);
        assert_eq!(act.swear_commits, 2);
        assert_eq!(act.late_night_commits, 1);
        assert_eq!(act.revert_commits, 2);
        assert!(!act.commit_madness_samples.is_empty());
        assert!(act.commit_madness_samples.len() <= 6);
        assert!(act
            .commit_madness_samples
            .iter()
            .any(|s| s.contains("wtf why is this broken")));
        // Disk tax of dead dreams
        assert_eq!(act.total_artifact_bytes, 1024 + 8192);
        assert_eq!(act.dead_artifact_bytes, 8192);
        assert_eq!(act.heaviest_dead_repos.len(), 1);
        let dead = &act.heaviest_dead_repos[0];
        assert_eq!(dead.repo_name, "weekend-ai-saas");
        assert_eq!(dead.artifact_kind, "node_modules");
        assert_eq!(dead.bytes, 8192);
        assert!(dead.days_untouched > 45);
        // Shell history forensics
        assert_eq!(
            act.shell_histories_scanned,
            vec!["Zsh", "PowerShell", "Fish"]
        );
        assert_eq!(act.total_shell_commands, 14);
        assert!(!act.top_commands.is_empty());
        assert_eq!(act.top_commands[0].name, "git");
        assert_eq!(act.top_commands[0].count, 3);

        let typo_map: HashMap<&str, u64> = act
            .typo_hall_of_fame
            .iter()
            .map(|t| (t.name.as_str(), t.count))
            .collect();
        // Only typos made at least twice make the hall of fame.
        assert_eq!(typo_map.get("gti"), Some(&2));
        assert_eq!(typo_map.get("cd.."), None);
        assert_eq!(typo_map.get("carog"), None);
        assert_eq!(typo_map.get("sl"), None);
        assert!(!act.roast_line.contains("(s)"));

        assert_eq!(act.force_push_count, 2);
        assert_eq!(act.rm_rf_count, 2);
        assert_eq!(act.kill_9_count, 3);
        assert!(!act.roast_line.is_empty());
        // Redaction check
        let mut redacted_cfg = config;
        redacted_cfg.redact = true;
        let redacted_act = collect_dev_graveyard_act(&redacted_cfg);
        assert_eq!(redacted_act.abandoned_repo_names, vec!["repo-01"]);
        assert_eq!(
            redacted_act
                .oldest_stash
                .as_ref()
                .expect("redacted stash")
                .message,
            "[redacted stash message]"
        );
        assert!(redacted_act
            .heaviest_dead_repos
            .iter()
            .all(|r| r.repo_name.starts_with("repo-")));
        assert!(!redacted_act
            .notes
            .iter()
            .any(|n| n.contains("dev@example.com")));
    }

    #[test]
    fn upstream_oss_commits_excluded_and_foreign_clone_not_abandoned() {
        let tmp = TempDir::new().expect("tempdir");
        write_test_gitconfig(tmp.path(), "Alice Dev", "alice@example.com");
        let dev_root = tmp.path().join("dev");
        fs::create_dir_all(&dev_root).expect("create dev_root");
        // 1. Cloned upstream OSS repo: 8 commits by upstream maintainers + 2 by Alice (one uppercase email).
        let oss_repo = dev_root.join("oss-kafka");
        fs::create_dir_all(&oss_repo).expect("create oss_repo");
        run_git(&oss_repo, &["init"], None);

        for idx in 1..=8 {
            let date = local_timestamp_git_date(2026, 2, idx, 12, 0);
            git_commit_file_as(
                &oss_repo,
                "upstream.txt",
                &format!("upstream-{idx}"),
                "wip",
                &date,
                "Apache Committer",
                "committer@apache.org",
            );
        }
        let alice_d1 = local_timestamp_git_date(2026, 3, 10, 14, 0);
        let alice_d2 = local_timestamp_git_date(2026, 3, 11, 15, 0);
        git_commit_file_as(
            &oss_repo,
            "patch.txt",
            "1",
            "fix kafka consumer offset",
            &alice_d1,
            "Alice Dev",
            "alice@example.com",
        );
        git_commit_file_as(
            &oss_repo,
            "patch.txt",
            "2",
            "follow-up patch",
            &alice_d2,
            "Alice",
            "ALICE@EXAMPLE.COM",
        );
        // 2. Downloaded/cloned small repo with <= 5 commits, ALL by a foreign author -> must NOT be abandoned startup.
        let foreign_clone = dev_root.join("autoresearch-master");
        fs::create_dir_all(&foreign_clone).expect("create foreign_clone");
        run_git(&foreign_clone, &["init"], None);
        for idx in 1..=3 {
            let date = local_timestamp_git_date(2026, 1, 10 + idx / 2, 10 + idx, 0);
            git_commit_file_as(
                &foreign_clone,
                "train.py",
                &format!("v{idx}"),
                "research iteration",
                &date,
                "Other Researcher",
                "other@research.org",
            );
        }

        // 3. Work repo with local `user.email` override: 2 commits by Alice's work email + 1 by coworker (total 3 <= 5).
        let work_repo = dev_root.join("work-override-repo");
        fs::create_dir_all(&work_repo).expect("create work_repo");
        run_git(&work_repo, &["init"], None);
        run_git(
            &work_repo,
            &["config", "user.email", "alice@acme.corp"],
            None,
        );
        let feb_1 = local_timestamp_git_date(2026, 2, 1, 10, 0);
        let feb_2 = local_timestamp_git_date(2026, 2, 1, 15, 0);
        let feb_3 = local_timestamp_git_date(2026, 2, 2, 9, 0);
        git_commit_file_as(
            &work_repo,
            "app.rs",
            "1",
            "bootstrap prototype",
            &feb_1,
            "Alice Work",
            "alice@acme.corp",
        );
        git_commit_file_as(
            &work_repo,
            "app.rs",
            "2",
            "coworker tweak",
            &feb_2,
            "Bob Coworker",
            "bob@acme.corp",
        );
        git_commit_file_as(
            &work_repo,
            "app.rs",
            "3",
            "second attempt",
            &feb_3,
            "Alice Work",
            "alice@acme.corp",
        );

        let missing_history = tmp.path().join("no_history");
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            dev_roots: vec![dev_root.clone()],
            shell_history_paths: vec![missing_history.clone()],
            max_repo_depth: 3,
            ..Default::default()
        };

        let act = collect_dev_graveyard_act(&config);
        assert_eq!(act.repos_scanned, 3);
        // Only Alice's 2 OSS commits + 2 local-override work commits = 4 (12 foreign commits excluded).
        assert_eq!(act.total_commits_in_year, 4);
        assert_eq!(act.low_effort_commits, 0);
        // Only `work-override-repo` qualifies (<= 5 total commits AND >= 1 commit authored by Alice).
        assert_eq!(act.weekend_startups_abandoned, 1);
        assert_eq!(act.abandoned_repo_names, vec!["work-override-repo"]);
        assert!(act
            .notes
            .iter()
            .any(|n| n.contains("Filtered commits to your configured git author")));
        // Verify fallback when NO git identity is configured globally (only `work-override-repo` has local config).
        let empty_home = TempDir::new().expect("empty home");
        let fallback_cfg = ScanConfig {
            year: 2026,
            home_dir: Some(empty_home.path().to_path_buf()),
            dev_roots: vec![dev_root],
            shell_history_paths: vec![missing_history],
            max_repo_depth: 3,
            ..Default::default()
        };
        let fallback_act = collect_dev_graveyard_act(&fallback_cfg);
        // oss-kafka: 10 (no local config -> all counted), autoresearch-master: 3 (all counted), work-override-repo: 2 (local config filters bob out).
        assert_eq!(fallback_act.total_commits_in_year, 15);
    }

    #[test]
    fn expanded_shell_history_discovery_and_destructive_detectors() {
        let tmp = TempDir::new().expect("tempdir");
        let home = tmp.path();
        let empty_dev_root = home.join("empty_dev");
        fs::create_dir_all(&empty_dev_root).expect("create empty_dev");
        // Windows PowerShell ConsoleHost (with PSReadLine multi-line `\` and backtick continuations + Windows path ending in `\`).
        let ps_dir = home
            .join("AppData")
            .join("Roaming")
            .join("Microsoft")
            .join("Windows")
            .join("PowerShell")
            .join("PSReadLine");
        fs::create_dir_all(&ps_dir).expect("create PSReadLine dir");
        fs::write(
            ps_dir.join("ConsoleHost_history.txt"),
            concat!(
                "Remove-Item \\\n",
                "  -Recurse \\\n",
                "  -Force ./old_build\n",
                "git push`\n",
                "  --force-with-lease origin main\n",
                "cd C:\\dev\\\n",
                "taskkill /F /PID 4242\n",
                "Remove-Item -r -fo ./temp\n",
                "rd /s /q .\\dist\n",
                "code.\n",
                "suod ls\n",
            ),
        )
        .expect("write ConsoleHost_history.txt");

        // Windows PowerShell VS Code integrated terminal host.
        fs::write(
            ps_dir.join("Visual Studio Code Host_history.txt"),
            concat!("Stop-Process -Name cargo -Force\n", "crago test\n",),
        )
        .expect("write VS Code PSReadLine history");
        // Windows Nushell.
        let win_nu_dir = home.join("AppData").join("Roaming").join("nushell");
        fs::create_dir_all(&win_nu_dir).expect("create win nushell dir");
        fs::write(
            win_nu_dir.join("history.txt"),
            concat!("git push origin +main\n", "rmdir /s /q build\n",),
        )
        .expect("write win nushell history");

        // Windows Clink.
        let clink_dir = home.join("AppData").join("Local").join("clink");
        fs::create_dir_all(&clink_dir).expect("create clink dir");
        fs::write(
            clink_dir.join(".history"),
            concat!("nvmi src/main.rs\n", "cd-\n",),
        )
        .expect("write clink history");
        // Windows Git Bash / Mintty.
        fs::write(home.join(".mintty_history"), "gut status\n").expect("write mintty history");

        // Fast local WSL1 rootfs history under %LOCALAPPDATA%\Packages.
        let wsl_home = home
            .join("AppData")
            .join("Local")
            .join("Packages")
            .join("CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc")
            .join("LocalState")
            .join("rootfs")
            .join("home")
            .join("alice");
        fs::create_dir_all(&wsl_home).expect("create wsl home");
        fs::write(wsl_home.join(".bash_history"), "vmi README.md\n")
            .expect("write wsl bash history");
        // macOS / Linux Zsh alt locations (`.zhistory` and `.local/share/zsh/history`).
        fs::write(
            home.join(".zhistory"),
            ": 1700000000:0;git push origin +master\n",
        )
        .expect("write .zhistory");
        let zsh_xdg_dir = home.join(".local").join("share").join("zsh");
        fs::create_dir_all(&zsh_xdg_dir).expect("create zsh share dir");
        fs::write(
            zsh_xdg_dir.join("history"),
            concat!(": 1700000010:0;pkill -9 python\n", ": 1700000020:0;ls-la\n",),
        )
        .expect("write xdg zsh history");
        // macOS / Linux generic `.history`.
        fs::write(
            home.join(".history"),
            concat!("killall -9 node\n", "kill -KILL 777\n", "ptyhon app.py\n",),
        )
        .expect("write .history");

        // macOS / Linux Fish.
        let fish_dir = home.join(".local").join("share").join("fish");
        fs::create_dir_all(&fish_dir).expect("create fish dir");
        fs::write(
            fish_dir.join("fish_history"),
            concat!(
                "- cmd: rm -fr ./cache\n",
                "  when: 1700000100\n",
                "- cmd: gitt push\n",
                "  when: 1700000200\n",
            ),
        )
        .expect("write fish_history");

        // macOS / Linux Nushell.
        let unix_nu_dir = home.join(".config").join("nushell");
        fs::create_dir_all(&unix_nu_dir).expect("create unix nushell dir");
        fs::write(unix_nu_dir.join("history.txt"), "rm -r -f ./tmp\n")
            .expect("write unix nushell history");

        let config = ScanConfig {
            year: 2026,
            home_dir: Some(home.to_path_buf()),
            dev_roots: vec![empty_dev_root],
            shell_history_paths: Vec::new(),
            ..Default::default()
        };

        let act = collect_dev_graveyard_act(&config);
        assert!(act.available);
        assert_eq!(act.shell_histories_scanned.len(), 11);
        assert!(act
            .shell_histories_scanned
            .iter()
            .any(|h| h == "PowerShell"));
        assert!(act
            .shell_histories_scanned
            .iter()
            .any(|h| h == "PowerShell (VS Code)"));
        assert!(act.shell_histories_scanned.iter().any(|h| h == "WSL Bash"));

        // Force pushes: `--force-with-lease` (multiline), `+main`, `+master` = 3
        assert_eq!(act.force_push_count, 3);
        // Destructive deletes: multiline Remove-Item -Recurse -Force, Remove-Item -r -fo, rd /s /q, rmdir /s /q, rm -fr, rm -r -f = 6
        assert_eq!(act.rm_rf_count, 6);
        // Force kills: taskkill /F, Stop-Process -Force, pkill -9, killall -9, kill -KILL = 5
        assert_eq!(act.kill_9_count, 5);
        // Total commands: 8 (PS ConsoleHost, with multiline joined & `cd C:\dev\` kept separate) + 2 + 2 + 2 + 1 + 1 + 1 + 2 + 3 + 2 + 1 = 25
        assert_eq!(act.total_shell_commands, 25);

        // Verify expanded typos were captured.
        let history_paths = discover_shell_histories(&config);
        let forensics = analyze_shell_histories(&history_paths);
        for expected_typo in [
            "code.", "suod", "crago", "nvmi", "cd-", "gut", "vmi", "ls-la", "ptyhon", "gitt",
        ] {
            assert_eq!(
                forensics.typo_counts.get(expected_typo),
                Some(&1),
                "expected typo `{expected_typo}` to be counted"
            );
        }
    }

    #[test]
    fn commit_classifier_avoids_false_positives() {
        let benign = classify_commit_message("hello world shell scraper refactor");
        assert!(!benign.is_low_effort);
        assert!(!benign.is_swear);
        assert!(!benign.is_revert);
        let chaotic = classify_commit_message("Revert: what the hell fucking finally");
        assert!(chaotic.is_swear);
        assert!(chaotic.is_revert);
        assert!(!chaotic.is_low_effort);

        let short = classify_commit_message("...");
        assert!(short.is_low_effort);
        let low = classify_commit_message("WIP!");
        assert!(low.is_low_effort);
    }
    #[test]
    fn shell_parsers_and_detectors_handle_edge_cases() {
        assert_eq!(
            strip_zsh_extended_prefix(": 1700000000:0;git status"),
            "git status"
        );
        assert_eq!(
            strip_zsh_extended_prefix(": not_a_ts;echo hi"),
            ": not_a_ts;echo hi"
        );
        let bash_cmds = parse_history_commands("#1700000000\nRUST_LOG=debug cargo test\n", "Bash");
        assert_eq!(bash_cmds, vec!["RUST_LOG=debug cargo test"]);
        assert_eq!(
            extract_base_command("RUST_LOG=debug cargo test"),
            Some("cargo".to_string())
        );

        assert!(is_force_push("git push -f origin main"));
        assert!(is_force_push("git -C repo push --force"));
        assert!(is_force_push("git push --force-with-lease origin main"));
        assert!(is_force_push(
            "git push --force-with-lease=main:abc123 origin"
        ));
        assert!(is_force_push("git push origin +main"));
        assert!(is_force_push("git push origin +master"));
        assert!(is_force_push("git push origin +HEAD:main"));
        assert!(is_force_push("git add . && git push -f"));
        assert!(!is_force_push("git push origin feature-force"));
        assert!(!is_force_push("git push origin main && rm -rf ./dist"));
        assert!(is_rm_rf("sudo rm -rf /tmp/foo"));
        assert!(is_rm_rf("rm -fr ./cache"));
        assert!(is_rm_rf("rm -r -f ./target"));
        assert!(is_rm_rf("Remove-Item ./dist -Force -Recurse"));
        assert!(is_rm_rf("Remove-Item -r -fo ./dist"));
        assert!(is_rm_rf("rd /s /q build"));
        assert!(is_rm_rf("rmdir /Q /S dist"));
        assert!(!is_rm_rf("rm file.txt"));
        assert!(!is_rm_rf("rm -r -filter *.log"));
        assert!(is_kill_9("kill -9 1234"));
        assert!(is_kill_9("kill -KILL 1234"));
        assert!(is_kill_9("pkill -9 node"));
        assert!(is_kill_9("killall -9 python"));
        assert!(is_kill_9("kill -s SIGKILL 1234"));
        assert!(is_kill_9("taskkill /f /im node.exe"));
        assert!(is_kill_9("Stop-Process -Id 42 -Force"));
        assert!(!is_kill_9("kill -15 1234"));

        // Multi-line PSReadLine escaping vs Windows path ending in `\`.
        let ps_cmds = parse_history_commands(
            "Remove-Item \\\n  -Recurse \\\n  -Force ./out\ncd C:\\dev\\\ngit status\n",
            "PowerShell",
        );
        assert_eq!(
            ps_cmds,
            vec![
                "Remove-Item -Recurse -Force ./out",
                "cd C:\\dev\\",
                "git status",
            ]
        );

        // Deduplication of duplicate history paths by canonical path.
        let tmp = TempDir::new().expect("tempdir");
        let hist = tmp.path().join(".zsh_history");
        fs::write(&hist, "git status\n").expect("write hist");
        let dup_cfg = ScanConfig {
            shell_history_paths: vec![hist.clone(), tmp.path().join(".").join(".zsh_history")],
            ..Default::default()
        };
        assert_eq!(discover_shell_histories(&dup_cfg).len(), 1);
    }
    #[test]
    fn empty_workspace_sets_available_false() {
        let tmp = TempDir::new().expect("tempdir");
        let missing_history = tmp.path().join("does_not_exist_history");
        let config = ScanConfig {
            year: 2026,
            dev_roots: vec![tmp.path().to_path_buf()],
            shell_history_paths: vec![missing_history],
            ..Default::default()
        };
        let act = collect_dev_graveyard_act(&config);
        assert!(!act.available);
        assert_eq!(act.repos_scanned, 0);
        assert_eq!(act.total_shell_commands, 0);
        assert!(!act.roast_line.is_empty());
    }

    #[test]
    fn detects_agent_signatures_in_commits() {
        let claude = detect_commit_agents(
            "Jane",
            "jane@example.com",
            "Jane",
            "jane@example.com",
            "Add parser\n\n🤖 Generated with [Claude Code](https://claude.com/claude-code)\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
        );
        assert_eq!(claude, vec!["Claude"]);
        let copilot = detect_commit_agents(
            "Copilot",
            "198982749+Copilot@users.noreply.github.com",
            "GitHub",
            "noreply@github.com",
            "",
        );
        assert_eq!(copilot, vec!["Copilot"]);
        assert_eq!(
            detect_commit_agents(
                "devin-ai-integration[bot]",
                "158243242+devin-ai-integration[bot]@users.noreply.github.com",
                "x",
                "y",
                ""
            ),
            vec!["Devin"]
        );
        assert_eq!(
            detect_commit_agents(
                "Jane (aider)",
                "jane@example.com",
                "Jane",
                "jane@example.com",
                ""
            ),
            vec!["Aider"]
        );
        assert_eq!(
            detect_commit_agents(
                "Jane",
                "j@x.com",
                "Jane",
                "j@x.com",
                "Co-authored-by: Cursor Agent <cursoragent@cursor.com>"
            ),
            vec!["Cursor"]
        );
        let codex_and_claude = detect_commit_agents(
            "Jane",
            "j@x.com",
            "Jane",
            "j@x.com",
            "Co-authored-by: Codex <codex@openai.com>\nCo-Authored-By: Claude <noreply@anthropic.com>",
        );
        assert_eq!(codex_and_claude, vec!["Codex", "Claude"]);
        // Mentioning an agent in prose is not a signature; dependabot is not a coding agent.
        assert!(detect_commit_agents(
            "Jane",
            "j@x.com",
            "Jane",
            "j@x.com",
            "update claude code settings docs"
        )
        .is_empty());
        assert!(detect_commit_agents(
            "dependabot[bot]",
            "49699333+dependabot[bot]@users.noreply.github.com",
            "GitHub",
            "noreply@github.com",
            ""
        )
        .is_empty());
    }
    #[test]
    fn agent_commits_counted_in_personal_repos_but_not_team_repos() {
        let mut identity = GitUserIdentity::default();
        identity.add_email("me@example.com");
        identity.add_name("Me");
        let mk = |name: &str, email: &str, body: &str| {
            let agents = detect_commit_agents(name, email, name, email, body);
            CommitRecord {
                ts: 1_770_000_000,
                author_email: email.to_string(),
                author_name: name.to_string(),
                committer_email: email.to_string(),
                committer_name: name.to_string(),
                subject: "work".to_string(),
                agents,
            }
        };
        // Personal repo: me + Claude-authored commits -> all count, agent commits included.
        let personal = vec![
            mk("Me", "me@example.com", ""),
            mk(
                "Me",
                "me@example.com",
                "Co-Authored-By: Claude <noreply@anthropic.com>",
            ),
            mk("Claude", "noreply@anthropic.com", ""),
            mk(
                "copilot-swe-agent[bot]",
                "198982749+Copilot@users.noreply.github.com",
                "",
            ),
        ];
        let kept = select_user_commits(personal, &identity);
        assert_eq!(kept.len(), 4);
        assert_eq!(kept.iter().filter(|c| !c.agents.is_empty()).count(), 3);
        // Team repo with another human: bot commits are theirs too, so only mine count.
        let team = vec![
            mk(
                "Me",
                "me@example.com",
                "Co-Authored-By: Claude <noreply@anthropic.com>",
            ),
            mk(
                "Bob",
                "bob@example.com",
                "Co-Authored-By: Claude <noreply@anthropic.com>",
            ),
            mk(
                "devin-ai-integration[bot]",
                "1+devin-ai-integration[bot]@users.noreply.github.com",
                "",
            ),
        ];
        let kept = select_user_commits(team, &identity);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].author_name, "Me");
        let mut report = RepoReport::default();
        for c in &kept {
            tally_commit(&mut report, c);
        }
        assert_eq!(report.commits_in_year, 1);
        assert_eq!(report.agent_commits, 1);
        assert_eq!(report.agent_signers.get("Claude"), Some(&1));
    }

    #[test]
    fn madness_samples_are_short_mad_and_deduped() {
        let subjects = [
            (
                "Say why the room-routes test catches a recompute without the router: details",
                false,
            ),
            (
                "Flatten the poison check and say why one rescue is allowed",
                false,
            ),
            ("Refactor the scheduler to use a binary heap", false),
            ("wip", false),
            ("WIP", false),
            ("wip", false),
            ("pls work", false),
            ("asdf", false),
            (".", false),
            ("ugh", false),
            ("fix the fucking build", false),
            ("Initial commit", false),
            ("Initial commit", false),
            ("Initial commit", false),
            ("Merge branch 'main'", false),
            ("Merge branch 'main'", false),
            ("Merge branch 'main'", false),
            ("ok", true),
            ("Add tests", false),
        ];
        let mut pool = Vec::new();
        for (subj, small) in subjects {
            let cls = classify_commit_message(subj);
            if let Some(c) = madness_candidate(subj, &cls, small) {
                pool.push(c);
            }
        }
        let samples = select_madness_samples(pool, 6);
        assert!(samples.len() <= 6);
        assert!(samples
            .iter()
            .all(|s| !s.contains("Say why") && !s.contains("Flatten")));
        assert!(samples
            .iter()
            .all(|s| !s.to_lowercase().contains("initial commit")));
        assert!(samples.iter().all(|s| !s.starts_with("Merge")));
        assert!(!samples.iter().any(|s| s.contains("Add tests")));
        assert_eq!(samples[0], "ugh");
        assert!(samples.iter().any(|s| s == "fix the fucking build"));
        assert!(samples.iter().any(|s| s == "wip ×3"));
        let lower: HashSet<String> = samples.iter().map(|s| s.to_lowercase()).collect();
        assert_eq!(lower.len(), samples.len());

        let why = classify_commit_message("deploy: say why a host-key scan came back empty");
        assert!(!why.is_swear);
        assert!(!why.is_low_effort);
        assert!(!classify_commit_message("v1.2").is_low_effort);
        assert!(classify_commit_message("pls work").is_low_effort);
        assert!(classify_commit_message("ugh finally").is_interjection);
        assert!(!classify_commit_message("add readme").is_interjection);
    }
    #[test]
    fn typo_hall_of_fame_uses_edit_distance_and_min_count() {
        assert_eq!(damerau_distance("gti", "git"), 1);
        assert_eq!(damerau_distance("clea", "clear"), 1);
        assert_eq!(damerau_distance("pyhton", "python"), 1);
        assert_eq!(damerau_distance("crago", "cargo"), 1);

        let mut cmds: HashMap<String, u64> = HashMap::new();
        for (k, v) in [
            ("git", 300u64),
            ("cargo", 120),
            ("npm", 90),
            ("npx", 40),
            ("clear", 30),
            ("cd", 200),
            ("ls", 100),
            ("carog", 3),
            ("clea", 2),
            ("gti", 4),
            ("sl", 1),
            ("ccargo", 1),
            ("myscript", 5),
        ] {
            cmds.insert(k.to_string(), v);
        }
        let mut classic: HashMap<String, u64> = HashMap::new();
        classic.insert("gti".to_string(), 4);
        classic.insert("carog".to_string(), 3);
        classic.insert("sl".to_string(), 1);
        let typos = finalize_typos(&cmds, &classic);
        let names: Vec<&str> = typos.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"gti"));
        assert!(names.contains(&"carog"));
        assert!(names.contains(&"clea"));
        assert!(!names.contains(&"sl"), "count 1 is not a hall-of-fame typo");
        assert!(!names.contains(&"ccargo"));
        assert!(!names.contains(&"npx"), "real commands are never typos");
        assert!(!names.contains(&"myscript"));
        assert!(typos.iter().all(|t| t.count >= 2));
    }

    #[test]
    fn expired_deadline_returns_quickly_with_note() {
        let tmp = TempDir::new().expect("tempdir");
        let dev_root = tmp.path().join("dev");
        fs::create_dir_all(dev_root.join("a").join("b")).expect("mk");
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            dev_roots: vec![dev_root],
            shell_history_paths: vec![tmp.path().join("none")],
            quick: true,
            deadline: Some(std::time::Instant::now()),
            ..Default::default()
        };
        let (act, cut_short) = collect_dev_graveyard_act_with_status(&config);
        assert_eq!(act.repos_scanned, 0);
        assert!(!act.roast_line.contains("(s)"));
        assert!(cut_short, "a budget-cut act must say so");
        assert!(!act.available);
        assert!(
            act.roast_line.contains("out of time"),
            "an empty, cut-short act must not claim the graveyard is empty: {}",
            act.roast_line
        );
    }

    #[test]
    fn unhurried_scan_is_not_cut_short() {
        let tmp = TempDir::new().expect("tempdir");
        let hist = tmp.path().join(".bash_history");
        fs::write(&hist, "git status\nls\n").expect("write hist");
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            dev_roots: vec![tmp.path().to_path_buf()],
            shell_history_paths: vec![hist],
            ..Default::default()
        };
        let (act, cut_short) = collect_dev_graveyard_act_with_status(&config);
        assert!(!cut_short);
        assert!(act.available);
        assert_eq!(act.total_shell_commands, 2);
    }

    #[test]
    fn home_roots_are_walked_before_other_roots() {
        let tmp = TempDir::new().expect("tempdir");
        let home = tmp.path().join("home");
        let mnt = tmp.path().join("mnt").join("dev");
        let home_dev = home.join("dev");
        fs::create_dir_all(&home_dev).expect("mk");
        fs::create_dir_all(&mnt).expect("mk");
        let ordered = home_roots_first(&[mnt.clone(), home_dev.clone(), home.clone()], Some(&home));
        assert_eq!(ordered, vec![home_dev, home.clone(), mnt.clone()]);
        // A sibling whose name merely starts with the home path is not inside it.
        let homey = tmp.path().join("home2");
        fs::create_dir_all(&homey).expect("mk");
        let ordered = home_roots_first(&[homey.clone(), mnt.clone()], Some(&home));
        assert_eq!(ordered, vec![homey, mnt]);
    }
    /// Real-machine timing check: `cargo test --lib quick_mode_real_machine -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn quick_mode_real_machine() {
        let start = std::time::Instant::now();
        let config = ScanConfig {
            quick: true,
            deadline: Some(start + std::time::Duration::from_secs(8)),
            dev_roots: vec![PathBuf::from(r"E:\dev"), PathBuf::from(r"D:\dev\projects")],
            ..Default::default()
        };
        let act = collect_dev_graveyard_act(&config);
        println!(
            "elapsed={:?} repos={} commits={} agent_commits={} signers={} samples={} typos={} notes={}",
            start.elapsed(),
            act.repos_scanned,
            act.total_commits_in_year,
            act.agent_authored_commits,
            act.agent_commit_signers.len(),
            act.commit_madness_samples.len(),
            act.typo_hall_of_fame.len(),
            act.notes.len()
        );
        assert!(start.elapsed() < std::time::Duration::from_secs(9));
    }
}
