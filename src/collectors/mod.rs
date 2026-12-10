pub mod agents;
pub mod browser_db;
pub mod graveyard;
pub mod laptop;
pub mod torture;

use crate::archetype::{apply_redaction, finalize_report, synthesize_finale};
use crate::model::{
    ActTimingsMs, AgentTherapyAct, DevGraveyardAct, EnabledActs, LaptopAct, ScanConfig,
    TortureAndCalendarAct, WrappedReport,
};
use crate::text::group;
use chrono::Utc;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime};

/// How long past `ScanConfig::deadline` we keep waiting for collectors that are
/// wrapping up (deadline-aware collectors return partial data right at the deadline).
pub const DEADLINE_GRACE: Duration = Duration::from_millis(700);

/// The four acts, in story order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActId {
    Laptop,
    Agents,
    Graveyard,
    Torture,
}

impl ActId {
    pub const ALL: [ActId; 4] = [
        ActId::Laptop,
        ActId::Agents,
        ActId::Graveyard,
        ActId::Torture,
    ];

    /// Stable machine key (used in `WrappedReport::partial_acts`).
    pub fn key(self) -> &'static str {
        match self {
            ActId::Laptop => "laptop",
            ActId::Agents => "agents",
            ActId::Graveyard => "graveyard",
            ActId::Torture => "torture",
        }
    }

    pub fn numeral(self) -> &'static str {
        match self {
            ActId::Laptop => "I",
            ActId::Agents => "II",
            ActId::Graveyard => "III",
            ActId::Torture => "IV",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ActId::Laptop => "Laptop Forensics",
            ActId::Agents => "Agent Therapy",
            ActId::Graveyard => "Dev Graveyard",
            ActId::Torture => "Hardware Torture",
        }
    }

    pub fn is_enabled(self, enabled: &EnabledActs) -> bool {
        match self {
            ActId::Laptop => enabled.laptop,
            ActId::Agents => enabled.agents,
            ActId::Graveyard => enabled.graveyard,
            ActId::Torture => enabled.torture,
        }
    }

    pub fn enabled_list(enabled: &EnabledActs) -> Vec<ActId> {
        Self::ALL
            .into_iter()
            .filter(|a| a.is_enabled(enabled))
            .collect()
    }
}

/// Progress events emitted while a scan runs (for the terminal loader).
/// Teasers are built from numbers only, never names.
#[derive(Debug, Clone)]
pub enum ScanEvent {
    ActStarted {
        act: ActId,
    },
    /// `ms` = wall time since the scan started.
    ActFinished {
        act: ActId,
        ms: u64,
        teaser: String,
    },
    /// The act missed the deadline (+ grace), or came back empty because the time
    /// budget cut it short; the report carries an empty act for it.
    ActTimedOut {
        act: ActId,
    },
    /// The act's collector crashed; the report carries an empty act for it.
    ActFailed {
        act: ActId,
    },
    Finalizing,
}

enum ActOutput {
    Laptop(LaptopAct),
    Agents(AgentTherapyAct),
    Graveyard(DevGraveyardAct),
    Torture(TortureAndCalendarAct),
}

impl ActOutput {
    fn act(&self) -> ActId {
        match self {
            ActOutput::Laptop(_) => ActId::Laptop,
            ActOutput::Agents(_) => ActId::Agents,
            ActOutput::Graveyard(_) => ActId::Graveyard,
            ActOutput::Torture(_) => ActId::Torture,
        }
    }

    fn available(&self) -> bool {
        match self {
            ActOutput::Laptop(a) => a.available,
            ActOutput::Agents(a) => a.available,
            ActOutput::Graveyard(a) => a.available,
            ActOutput::Torture(a) => a.available,
        }
    }
}

struct ActDone {
    output: ActOutput,
    act_ms: u64,
    /// The collector stopped early because of the time budget (it may still have
    /// returned before the deadline itself: collectors keep a safety margin).
    cut_short: bool,
}

/// Collectors without an explicit flag report budget cuts as "time budget hit: ..." notes.
fn notes_say_cut(notes: &[String]) -> bool {
    notes.iter().any(|n| n.starts_with("time budget hit"))
}

/// Runs all enabled acts in parallel and assembles a complete `WrappedReport`.
pub fn collect_wrapped_report(config: &ScanConfig) -> WrappedReport {
    collect_wrapped_report_with_progress(config, |_| {})
}

/// Like [`collect_wrapped_report`], reporting progress through `on_event`.
///
/// Each act runs on its own thread. Without a deadline every act is awaited. With
/// `config.deadline`, we wait until deadline + [`DEADLINE_GRACE`] and then build the
/// report from whatever finished: late acts become empty (`available = false`) acts
/// with a note, and are listed in `report.partial_acts`. Their threads are abandoned
/// (they die with the process). `on_event` is only called from the calling thread.
pub fn collect_wrapped_report_with_progress<F>(config: &ScanConfig, on_event: F) -> WrappedReport
where
    F: Fn(ScanEvent) + Send + Sync,
{
    let total_start = Instant::now();
    let enabled = config.enabled_acts;
    let cfg = Arc::new(config.clone());
    let (tx, rx) = mpsc::channel::<ActDone>();

    // Branch A: shared browser SQLite dump -> Act I (Laptop) + Act IV (Torture) in parallel.
    if enabled.laptop || enabled.torture {
        let cfg = Arc::clone(&cfg);
        let tx = tx.clone();
        spawn_act("ww-browser", move || {
            let dump = Arc::new(browser_db::collect_browser_dump(&cfg));
            if enabled.laptop {
                let (cfg, tx, dump) = (Arc::clone(&cfg), tx.clone(), Arc::clone(&dump));
                spawn_act("ww-laptop", move || {
                    let t = Instant::now();
                    let act = laptop::collect_laptop_act(&cfg, &dump);
                    let cut_short = notes_say_cut(&act.notes) || notes_say_cut(&dump.notes);
                    let _ = tx.send(ActDone {
                        output: ActOutput::Laptop(act),
                        act_ms: t.elapsed().as_millis() as u64,
                        cut_short,
                    });
                });
            }
            if enabled.torture {
                let (cfg, tx, dump) = (Arc::clone(&cfg), tx.clone(), Arc::clone(&dump));
                spawn_act("ww-torture", move || {
                    let t = Instant::now();
                    let act = torture::collect_torture_and_calendar_act(&cfg, &dump);
                    let cut_short = notes_say_cut(&act.notes);
                    let _ = tx.send(ActDone {
                        output: ActOutput::Torture(act),
                        act_ms: t.elapsed().as_millis() as u64,
                        cut_short,
                    });
                });
            }
        });
    }

    // Branch B: Act II (Agent Therapy, parallel across sessions via rayon).
    if enabled.agents {
        let cfg = Arc::clone(&cfg);
        let tx = tx.clone();
        spawn_act("ww-agents", move || {
            let t = Instant::now();
            let act = in_own_pool("ww-agents", || agents::collect_agent_therapy_act(&cfg));
            let cut_short = notes_say_cut(&act.notes);
            let _ = tx.send(ActDone {
                output: ActOutput::Agents(act),
                act_ms: t.elapsed().as_millis() as u64,
                cut_short,
            });
        });
    }

    // Branch C: Act III (Dev Graveyard, parallel across git repos via rayon).
    if enabled.graveyard {
        let cfg = Arc::clone(&cfg);
        let tx = tx.clone();
        spawn_act("ww-graveyard", move || {
            let t = Instant::now();
            let (act, cut_short) = in_own_pool("ww-graveyard", || {
                graveyard::collect_dev_graveyard_act_with_status(&cfg)
            });
            let _ = tx.send(ActDone {
                output: ActOutput::Graveyard(act),
                act_ms: t.elapsed().as_millis() as u64,
                cut_short,
            });
        });
    }
    drop(tx);

    let mut pending = ActId::enabled_list(&enabled);
    for &act in &pending {
        on_event(ScanEvent::ActStarted { act });
    }

    let hard_stop = config.deadline.map(|d| d + DEADLINE_GRACE);
    let mut act1_laptop = LaptopAct::default();
    let mut act2_agents = AgentTherapyAct::default();
    let mut act3_graveyard = DevGraveyardAct::default();
    let mut act4_torture = TortureAndCalendarAct::default();
    let mut timings = ActTimingsMs::default();
    let mut partial_acts: Vec<String> = Vec::new();
    let mut crashed = false;

    while !pending.is_empty() {
        let received = match hard_stop {
            Some(stop) => {
                let now = Instant::now();
                if now >= stop {
                    break;
                }
                match rx.recv_timeout(stop - now) {
                    Ok(done) => done,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        crashed = true;
                        break;
                    }
                }
            }
            None => match rx.recv() {
                Ok(done) => done,
                Err(_) => {
                    crashed = true;
                    break;
                }
            },
        };

        let act = received.output.act();
        pending.retain(|a| *a != act);
        // Finished after the deadline, or the collector itself says the budget cut it
        // short (deadline-aware collectors bail out with a margin before the deadline).
        let late = config.out_of_time() || received.cut_short;
        // Cut short with nothing to show: that's "out of time", not "nothing found".
        let timed_out_empty = late && !received.output.available();
        let mut teaser = teaser_for(&received.output);
        if late {
            partial_acts.push(act.key().to_string());
            teaser.push_str(" (partial)");
        }
        let late_note = "Quick scan hit its time budget here: numbers are a lower bound. \
                         Run `workwrapped scan` for the full picture."
            .to_string();
        match received.output {
            ActOutput::Laptop(mut a) => {
                if late {
                    a.notes.push(late_note);
                }
                timings.laptop_ms = received.act_ms;
                act1_laptop = a;
            }
            ActOutput::Agents(mut a) => {
                if late {
                    a.notes.push(late_note);
                }
                timings.agents_ms = received.act_ms;
                act2_agents = a;
            }
            ActOutput::Graveyard(mut a) => {
                if late {
                    a.notes.push(late_note);
                }
                timings.graveyard_ms = received.act_ms;
                act3_graveyard = a;
            }
            ActOutput::Torture(mut a) => {
                if late {
                    a.notes.push(late_note);
                }
                timings.torture_ms = received.act_ms;
                act4_torture = a;
            }
        }
        if timed_out_empty {
            on_event(ScanEvent::ActTimedOut { act });
        } else {
            on_event(ScanEvent::ActFinished {
                act,
                ms: total_start.elapsed().as_millis() as u64,
                teaser,
            });
        }
    }

    // Whatever is still pending either ran out of time or crashed.
    for act in pending {
        let note = if crashed {
            on_event(ScanEvent::ActFailed { act });
            "This act's collector crashed, so it was skipped.".to_string()
        } else {
            on_event(ScanEvent::ActTimedOut { act });
            let budget = config
                .deadline
                .map(|d| d.saturating_duration_since(total_start).as_secs_f64())
                .unwrap_or_default();
            format!(
                "Skipped: still scanning when the {budget:.1}s scan budget ran out. \
                 Run `workwrapped scan` (no time limit) to include it."
            )
        };
        partial_acts.push(act.key().to_string());
        let elapsed = total_start.elapsed().as_millis() as u64;
        match act {
            ActId::Laptop => {
                act1_laptop.notes.push(note);
                timings.laptop_ms = elapsed;
            }
            ActId::Agents => {
                act2_agents.notes.push(note);
                timings.agents_ms = elapsed;
            }
            ActId::Graveyard => {
                act3_graveyard.notes.push(note);
                timings.graveyard_ms = elapsed;
            }
            ActId::Torture => {
                act4_torture.notes.push(note);
                timings.torture_ms = elapsed;
            }
        }
    }
    // Keep story order for stable output.
    partial_acts.sort_by_key(|k| ActId::ALL.iter().position(|a| a.key() == k));
    partial_acts.dedup();

    on_event(ScanEvent::Finalizing);

    let finale = synthesize_finale(&act1_laptop, &act2_agents, &act3_graveyard, &act4_torture);

    let host_name = sysinfo::System::host_name().unwrap_or_else(|| "local-machine".to_string());
    let host_os = format!(
        "{} {}",
        sysinfo::System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        sysinfo::System::os_version().unwrap_or_default()
    )
    .trim()
    .to_string();

    let mut report = WrappedReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        year: config.year,
        generated_at: Utc::now(),
        is_demo: false,
        redacted: false,
        host_os,
        host_name,
        scan_duration_ms: total_start.elapsed().as_millis() as u64,
        act_timings_ms: timings,
        act1_laptop,
        act2_agents,
        act3_graveyard,
        act4_torture,
        finale,
        quick_mode: config.quick,
        partial_acts,
        ..Default::default()
    };

    if config.redact {
        apply_redaction(&mut report);
    }
    // Derived share-facing fields (hooks, share payload, links) are computed from the
    // already-redacted acts so nothing sensitive can leak into them.
    finalize_report(&mut report, config.hook_template.as_deref());

    report
}

fn spawn_act<F: FnOnce() + Send + 'static>(name: &str, f: F) {
    // If the OS refuses a thread, the act simply never reports back and is treated as failed.
    let _ = std::thread::Builder::new().name(name.to_string()).spawn(f);
}

/// Runs `f` inside a dedicated rayon pool, so one act's parallel work (e.g. the
/// graveyard blocking on `git` subprocesses) can't starve another act's `par_iter`
/// in the shared global pool. Falls back to the global pool if the pool can't be built.
fn in_own_pool<R: Send>(name: &'static str, f: impl FnOnce() -> R + Send) -> R {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    match rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(move |i| format!("{name}-{i}"))
        .build()
    {
        // Dropping the pool afterwards doesn't block: workers wind down on their own.
        Ok(pool) => pool.install(f),
        Err(_) => f(),
    }
}

/// One-line, numbers-only teaser for the loader ("7,676 prompts · 2,188 angry").
fn teaser_for(output: &ActOutput) -> String {
    match output {
        ActOutput::Laptop(a) => {
            if !a.available {
                return "no browser history found".into();
            }
            let mut parts = vec![format!("{} visits", group(a.total_visits))];
            // Never tease job hunting / shopping here: terminal output gets screenshotted.
            if a.late_night_visits > 0 {
                parts.push(format!("{} after midnight", group(a.late_night_visits)));
            } else if a.unique_domains > 0 {
                parts.push(format!("{} domains", group(a.unique_domains)));
            }
            parts.join(" · ")
        }
        ActOutput::Agents(a) => {
            if !a.available {
                return "no agent transcripts found".into();
            }
            if a.total_user_prompts == 0 {
                return format!("{} sessions, no prompts yet", group(a.sessions_scanned));
            }
            let mut parts = vec![format!("{} prompts", group(a.total_user_prompts))];
            if a.rage_prompts > 0 {
                parts.push(format!("{} angry", group(a.rage_prompts)));
            } else if a.sycophancy_count > 0 {
                parts.push(format!(
                    "{} \"you're absolutely right\"",
                    group(a.sycophancy_count)
                ));
            } else {
                parts.push(format!("{} sessions", group(a.sessions_scanned)));
            }
            parts.join(" · ")
        }
        ActOutput::Graveyard(a) => {
            if !a.available {
                return "no repos or shell history found".into();
            }
            let mut parts = Vec::new();
            if a.repos_scanned > 0 {
                parts.push(format!("{} repos", group(a.repos_scanned)));
                parts.push(format!("{} commits", group(a.total_commits_in_year)));
            } else {
                parts.push(format!("{} shell commands", group(a.total_shell_commands)));
            }
            if a.weekend_startups_abandoned > 0 {
                parts.push(format!("{} abandoned", group(a.weekend_startups_abandoned)));
            } else if a.total_stashes > 0 {
                parts.push(format!("{} stashes", group(a.total_stashes)));
            }
            parts.join(" · ")
        }
        ActOutput::Torture(a) => {
            if !a.available {
                return "no power or search logs found".into();
            }
            let mut parts = Vec::new();
            let days = a
                .longest_uptime_streak_days
                .max(a.current_uptime_hours / 24.0);
            if days >= 1.0 {
                parts.push(format!("{days:.0}-day uptime streak"));
            }
            if a.unexpected_reboots_or_crashes > 0 {
                parts.push(format!(
                    "{} crashes",
                    group(a.unexpected_reboots_or_crashes)
                ));
            }
            if a.total_meetings > 0 {
                parts.push(format!("{} meetings", group(a.total_meetings)));
            }
            if parts.is_empty() {
                parts.push(format!(
                    "{} sleep/wake cycles",
                    group(a.total_sleep_wake_cycles)
                ));
            }
            parts.truncate(2);
            parts.join(" · ")
        }
    }
}

// ============================================================================
// QUICK-MODE SOURCE DISCOVERY (cheap existence checks only)
// ============================================================================

/// Home subfolders where people usually keep code.
const HOME_DEV_SUBDIRS: &[&str] = &[
    "dev",
    "Dev",
    "code",
    "Code",
    "projects",
    "Projects",
    "src",
    "repos",
    "Repos",
    "workspace",
    "work",
    "git",
    "github",
    "GitHub",
    "Developer",
    "Documents/GitHub",
    "source/repos",
    "go/src",
];

/// Drive-root folders checked on every fixed drive (Windows).
#[cfg(windows)]
const DRIVE_DEV_SUBDIRS: &[&str] = &["dev", "code", "projects", "src", "repos"];

/// Auto-discovers likely dev roots without walking anything: home subfolders,
/// `X:\dev`-style folders on fixed drives (Windows), and the current directory if
/// it is itself a git repo. Nested roots are collapsed into their ancestor.
pub fn discover_dev_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = home {
        for sub in HOME_DEV_SUBDIRS {
            candidates.push(home.join(sub));
        }
    }
    #[cfg(windows)]
    for drive in fixed_drives() {
        for sub in DRIVE_DEV_SUBDIRS {
            candidates.push(drive.join(sub));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join(".git").exists() {
            candidates.push(cwd);
        }
    }

    let mut roots: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter(|p| p.is_dir())
        .map(|p| {
            let p = std::fs::canonicalize(&p).map(strip_verbatim).unwrap_or(p);
            (path_key(&p), p)
        })
        .collect();
    // Shortest first, so ancestors are kept before their descendants.
    roots.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    for (key, path) in roots {
        let covered = kept
            .iter()
            .any(|(k, _)| key == *k || key.starts_with(&format!("{k}/")));
        if !covered {
            kept.push((key, path));
        }
    }
    // Repo walks are depth-capped, so `D:\dev\projects\org\app` can sit too deep below
    // `D:\dev`. Well-known container folders one level down become roots of their own
    // (the graveyard collector dedupes repos found twice).
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = kept.iter().map(|(k, _)| k.clone()).collect();
    for (_, root) in kept {
        out.push(root.clone());
        for sub in CONTAINER_SUBDIRS {
            let child = root.join(sub);
            if !child.is_dir() {
                continue;
            }
            let key = path_key(&child);
            if !seen.contains(&key) {
                seen.push(key);
                out.push(child);
            }
        }
    }
    out
}

/// Container folders inside a dev root that often hold repos one level deeper.
const CONTAINER_SUBDIRS: &[&str] = &[
    "projects", "repos", "code", "src", "work", "personal", "oss", "github", "clients",
];

/// Recent `.ics` exports sitting directly in Downloads (newest first, at most 10).
/// Empty = let the torture collector run its own default discovery.
pub fn discover_ics_files(home: Option<&Path>, downloads: Option<&Path>) -> Vec<PathBuf> {
    let dir = match (downloads, home) {
        (Some(d), _) => d.to_path_buf(),
        (None, Some(h)) => h.join("Downloads"),
        (None, None) => return Vec::new(),
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(400 * 24 * 3600))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut found: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let is_ics = p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("ics"));
            if !is_ics {
                return None;
            }
            let meta = e.metadata().ok()?;
            let modified = meta.modified().ok()?;
            (meta.is_file() && modified >= cutoff).then_some((modified, p))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.truncate(10);
    found.into_iter().map(|(_, p)| p).collect()
}

fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) || cfg!(target_os = "macos") {
        s.to_lowercase()
    } else {
        s
    }
}

fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

/// Fixed (non-removable, non-network) drive roots, via `GetLogicalDrives` +
/// `GetDriveTypeW`, so we never block on a sleeping network or optical drive.
#[cfg(windows)]
fn fixed_drives() -> Vec<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        if unsafe { GetDriveTypeW(wide.as_ptr()) } == DRIVE_FIXED {
            out.push(PathBuf::from(root));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_dev_roots_collapse_into_ancestor() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        std::fs::create_dir_all(home.join("dev").join("projects")).unwrap();
        std::fs::create_dir_all(home.join("code")).unwrap();
        std::fs::create_dir_all(home.join("source").join("repos")).unwrap();
        let roots = discover_dev_roots(Some(home));
        let keys: Vec<String> = roots.iter().map(|p| path_key(p)).collect();
        let home_key = path_key(&strip_verbatim(std::fs::canonicalize(home).unwrap()));
        assert!(keys.contains(&format!("{home_key}/dev")));
        assert!(keys.contains(&format!("{home_key}/code")));
        assert!(keys.contains(&format!("{home_key}/source/repos")));
        // dev/projects is not a candidate by itself, but `dev` and `Dev` must dedupe
        // on case-insensitive filesystems.
        let devs = keys.iter().filter(|k| k.ends_with("/dev")).count();
        assert!(devs >= 1);
        assert!(!keys.iter().any(|k| k.contains("/source/repos/")));
        // Container folders inside a root are added as roots of their own.
        assert!(keys.contains(&format!("{home_key}/dev/projects")));
    }

    #[test]
    fn ics_discovery_only_takes_recent_ics() {
        let tmp = tempfile::tempdir().unwrap();
        let dl = tmp.path().join("Downloads");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::write(dl.join("work.ics"), "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").unwrap();
        std::fs::write(dl.join("notes.txt"), "x").unwrap();
        let found = discover_ics_files(Some(tmp.path()), None);
        assert_eq!(found.len(), 1);
        assert!(found[0].ends_with("work.ics"));
    }

    #[test]
    fn act_cut_short_before_deadline_is_reported_out_of_time() {
        // Quick mode bails out ~900 ms before the deadline, so the graveyard returns
        // early, empty, and *before* the deadline: that must read "out of time", not
        // "done, nothing found".
        let tmp = tempfile::tempdir().unwrap();
        let dev = tmp.path().join("dev");
        std::fs::create_dir_all(dev.join("repo")).unwrap();
        let hist = tmp.path().join(".bash_history");
        std::fs::write(&hist, "git status\n").unwrap();
        let config = ScanConfig {
            year: 2026,
            home_dir: Some(tmp.path().to_path_buf()),
            dev_roots: vec![dev],
            shell_history_paths: vec![hist],
            enabled_acts: EnabledActs {
                laptop: false,
                agents: false,
                graveyard: true,
                torture: false,
            },
            quick: true,
            deadline: Some(Instant::now() + Duration::from_millis(600)),
            ..ScanConfig::default()
        };
        let events = std::sync::Mutex::new(Vec::new());
        let report = collect_wrapped_report_with_progress(&config, |e| {
            events.lock().unwrap().push(format!("{e:?}"))
        });
        let events = events.into_inner().unwrap();
        assert_eq!(report.partial_acts, vec!["graveyard".to_string()]);
        assert!(
            events.iter().any(|e| e.starts_with("ActTimedOut")),
            "{events:?}"
        );
        assert!(!events.iter().any(|e| e.contains("no repos")), "{events:?}");
        assert!(report
            .act3_graveyard
            .notes
            .iter()
            .any(|n| n.contains("time budget")));
    }
}
