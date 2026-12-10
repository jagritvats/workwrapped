use crate::collectors::browser_db::{extract_domain, BrowserDump, BrowserVisit};
use crate::model::{NamedCount, RabbitHoleRecord, ScanConfig, TortureAndCalendarAct};
use crate::scrub::{scrub_all, scrub_opt, scrub_paths};
use crate::text::plural;
use chrono::{
    DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc, Weekday,
};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use walkdir::WalkDir;

const MAX_AUTO_ICS_FILES: usize = 50;
#[cfg(target_os = "macos")]
const MAX_MACOS_CALENDAR_ICS_FILES: usize = 400;
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
const MAX_LINUX_CALENDAR_ICS_FILES: usize = 100;
const SEARCH_AMNESIA_DEDUP_SECS: i64 = 300;
const MAX_DISPLAY_QUERY_CHARS: usize = 72;
const RABBIT_HOLE_GAP_MINUTES: i64 = 30;
const SPIRAL_MIN_PAGES: u64 = 5;
const SPIRAL_DOMAINS: &[&str] = &[
    "wikipedia.org",
    "docs.rs",
    "developer.mozilla.org",
    "reddit.com",
    "youtube.com",
    "news.ycombinator.com",
    "arxiv.org",
    "stackoverflow.com",
];
const EXCLUDED_RABBIT_HOLE_EXACT: &[&str] = &[
    "localhost",
    "127.0.0.1",
    "0.0.0.0",
    "::1",
    "newtab",
    "google.com",
    "google.co.in",
    "google.co.uk",
    "accounts.google.com",
    "consent.google.com",
    "search.brave.com",
    "login.microsoftonline.com",
    "login.live.com",
];
const EXCLUDED_RABBIT_HOLE_SUFFIXES: &[&str] = &[
    "bing.com",
    "duckduckgo.com",
    "kagi.com",
    "yahoo.com",
    "auth0.com",
    "okta.com",
    "oktapreview.com",
    "onelogin.com",
    "duosecurity.com",
];

#[derive(Debug, Default)]
struct PowerTelemetry {
    sleep_wake_cycles: u64,
    unexpected_reboots_or_crashes: u64,
    low_battery_cliffhangers: u64,
    longest_uptime_streak_days: f64,
    latest_lid_close_time: Option<String>,
    #[allow(dead_code)]
    best_night_dt: Option<NaiveDateTime>,
    notes: Vec<String>,
}

#[derive(Debug, Clone)]
struct CalendarEvent {
    start: NaiveDateTime,
    end: Option<NaiveDateTime>,
    is_all_day: bool,
    summary: String,
    is_recurring: bool,
}

#[derive(Debug, Default)]
struct CalendarStats {
    ics_files_scanned: u64,
    total_meetings: u64,
    total_meeting_hours: f64,
    recurring_meetings: u64,
    friday_after_4pm_ambushes: u64,
    back_to_back_marathons: u64,
    busiest_meeting_day: Option<String>,
    top_meeting_title: Option<String>,
    notes: Vec<String>,
}

/// Collects Act IV: Hardware Torture, Search Amnesia & Browser Rabbit Holes, and Meeting Survival (.ics).
pub fn collect_torture_and_calendar_act(
    config: &ScanConfig,
    browser_dump: &BrowserDump,
) -> TortureAndCalendarAct {
    let mut act = TortureAndCalendarAct {
        available: true,
        ..Default::default()
    };

    // 1. Hardware telemetry via sysinfo
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();

    act.cpu_brand = sys
        .cpus()
        .iter()
        .map(|c| c.brand().trim())
        .find(|b| !b.is_empty())
        .unwrap_or("Unknown CPU")
        .to_string();

    let total_ram_gb = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
    act.total_ram_gb = round1(total_ram_gb);

    let uptime_secs = sysinfo::System::uptime();
    let current_uptime_hours = uptime_secs as f64 / 3600.0;
    act.current_uptime_hours = round1(current_uptime_hours);

    let current_uptime_days = current_uptime_hours / 24.0;

    // Best-effort read-only OS power/crash/sleep telemetry runs concurrently with the
    // browser/calendar analysis so slow event-log queries never serialize the act.
    let home = config.resolved_home();
    let (power, amnesia, rabbit, cal) = std::thread::scope(|s| {
        let h_power = s.spawn(|| collect_os_power_telemetry(config, home.as_deref()));
        let ctx = AmnesiaContext::build(&browser_dump.visits, config);
        let amnesia = compute_repeated_search_amnesia_with(&browser_dump.visits, &ctx);
        let rabbit = analyze_browser_rabbit_holes(&browser_dump.visits);
        let cal = collect_calendar_stats(config);
        let power = h_power.join().unwrap_or_default();
        (power, amnesia, rabbit, cal)
    });
    act.total_sleep_wake_cycles = power.sleep_wake_cycles;
    act.unexpected_reboots_or_crashes = power.unexpected_reboots_or_crashes;
    act.low_battery_cliffhangers = power.low_battery_cliffhangers;
    act.latest_lid_close_time = power.latest_lid_close_time;
    act.longest_uptime_streak_days =
        round1(current_uptime_days.max(power.longest_uptime_streak_days));
    act.notes.extend(power.notes);

    // 2. Search Amnesia & Browser Rabbit Holes
    act.repeated_search_amnesia = amnesia;
    let (longest_hole, spirals) = rabbit;
    act.longest_rabbit_hole = longest_hole;
    act.wikipedia_or_docs_spirals = spirals;

    // 3. Calendar / Meeting Survival (.ics)
    act.ics_files_scanned = cal.ics_files_scanned;
    act.total_meetings = cal.total_meetings;
    act.total_meeting_hours = cal.total_meeting_hours;
    act.recurring_meetings = cal.recurring_meetings;
    act.friday_after_4pm_ambushes = cal.friday_after_4pm_ambushes;
    act.back_to_back_marathons = cal.back_to_back_marathons;
    act.busiest_meeting_day = cal.busiest_meeting_day;
    act.top_meeting_title = scrub_opt(cal.top_meeting_title);
    act.notes.extend(cal.notes);

    // 4. Sharp, tailored roast line
    act.roast_line = scrub_paths(&build_torture_roast(&act));
    scrub_all(&mut act.notes);
    act
}

/// Milliseconds an external command may run: shorter in quick mode, never past the deadline.
/// `None` means there is no time left to even try.
fn command_budget_ms(config: &ScanConfig, default_ms: u64) -> Option<u64> {
    let mut ms = if config.quick {
        default_ms.min(2_500)
    } else {
        default_ms
    };
    if let Some(left) = config.time_left() {
        let left_ms = left.as_millis() as u64;
        if left_ms < 400 {
            return None;
        }
        ms = ms.min(left_ms.saturating_sub(250));
    }
    Some(ms)
}

fn round1(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

fn uptime_clause(days: f64) -> String {
    if days >= 2.0 {
        format!(" and still kept your machine awake for {days:.1} straight days")
    } else {
        String::new()
    }
}

fn build_torture_roast(act: &TortureAndCalendarAct) -> String {
    let cpu = short_cpu_label(&act.cpu_brand);
    if act.total_meeting_hours >= 100.0 && act.friday_after_4pm_ambushes > 0 {
        let bender = if act.longest_uptime_streak_days >= 2.0 {
            format!(
                " while running your {cpu} on a {:.1}-day uptime bender",
                act.longest_uptime_streak_days
            )
        } else {
            String::new()
        };
        format!(
            "Survived {:.0} hours of meetings ({}){bender}.",
            act.total_meeting_hours,
            plural(
                act.friday_after_4pm_ambushes,
                "Friday 4pm ambush",
                "Friday 4pm ambushes"
            ),
        )
    } else if let Some(top_search) = act.repeated_search_amnesia.first().filter(|s| s.count >= 3) {
        format!(
            "You Googled \"{}\" {} this year{}.",
            top_search.name,
            plural(top_search.count, "separate time", "separate times"),
            uptime_clause(act.longest_uptime_streak_days)
        )
    } else if let Some(hole) = act
        .longest_rabbit_hole
        .as_ref()
        .filter(|h| h.consecutive_pages >= 5)
    {
        format!(
            "Fell {} deep into {} in a single sitting while your {cpu} quietly begged for a reboot.",
            plural(hole.consecutive_pages, "page", "pages"),
            hole.domain,
        )
    } else if act.unexpected_reboots_or_crashes > 0 {
        let streak = if act.longest_uptime_streak_days >= 1.0 {
            format!(
                " and {:.1} days without a reboot",
                act.longest_uptime_streak_days
            )
        } else {
            String::new()
        };
        format!(
            "Your {cpu} endured {}{streak}. Technically a workplace safety violation.",
            plural(
                act.unexpected_reboots_or_crashes,
                "unexpected crash",
                "unexpected crashes"
            ),
        )
    } else if act.current_uptime_hours >= 24.0 {
        format!(
            "{:.0} GB of RAM and a {cpu} at {:.0} hours of uptime. Rebooting is clearly for people who close their tabs.",
            act.total_ram_gb, act.current_uptime_hours
        )
    } else {
        format!(
            "{:.0} GB of RAM and a {cpu}, rebooted recently. Suspiciously well-adjusted hardware.",
            act.total_ram_gb
        )
    }
}

fn short_cpu_label(brand: &str) -> String {
    let trimmed = brand.trim();
    if trimmed.is_empty() {
        return "CPU".to_string();
    }
    let words: Vec<&str> = trimmed.split_whitespace().take(4).collect();
    words.join(" ")
}

// ============================================================================
// OS Power / Crash / Sleep Telemetry (Best-Effort, Read-Only, Timeout-Safe)
// ============================================================================

fn run_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout_ms: u64,
) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program} spawn failed: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!("{program} timed out after {timeout_ms}ms"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                break Err(format!("{program} wait error: {e}"));
            }
        }
    };

    let stdout_bytes = stdout_handle.join().unwrap_or_default();
    let stderr_bytes = stderr_handle.join().unwrap_or_default();

    match status {
        Ok(st) if st.success() => Ok(String::from_utf8_lossy(&stdout_bytes).into_owned()),
        Ok(st) => {
            let err_text = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
            if err_text.is_empty() {
                Err(format!("{program} exited with status {st}"))
            } else {
                Err(err_text)
            }
        }
        Err(msg) => Err(msg),
    }
}

#[cfg(target_os = "windows")]
fn collect_os_power_telemetry(config: &ScanConfig, _home: Option<&Path>) -> PowerTelemetry {
    let year = config.year;
    let mut telemetry = PowerTelemetry::default();
    let next_year = year + 1;
    let time_filter = format!(
        "TimeCreated[@SystemTime>='{year}-01-01T00:00:00.000Z' and @SystemTime<'{next_year}-01-01T00:00:00.000Z']"
    );

    // Query sleep/wake (42/506 sleep & Modern Standby enter, Power-Troubleshooter 1 / 507 wake),
    // unexpected reboots/crashes (41, 6008) and clean boots (Kernel-General 12) for the target
    // year, newest first.
    let power_q = format!(
        "/q:*[System[((Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1) or (Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12) or EventID=42 or EventID=506 or EventID=507 or EventID=41 or EventID=6008) and {time_filter}]]"
    );
    let max_events = if config.quick { "/c:1500" } else { "/c:6000" };
    match command_budget_ms(config, 8_000) {
        None => telemetry
            .notes
            .push("time budget hit: skipped Windows power event log".to_string()),
        Some(budget) => match run_command_with_timeout(
            "wevtutil",
            &["qe", "System", &power_q, max_events, "/rd:true", "/f:text"],
            budget,
        ) {
            Ok(output) => {
                let parsed = parse_windows_power_events(&output, year);
                telemetry.sleep_wake_cycles = parsed.sleep_wake_cycles;
                telemetry.unexpected_reboots_or_crashes = parsed.unexpected_reboots_or_crashes;
                telemetry.longest_uptime_streak_days = parsed.longest_uptime_streak_days;
                telemetry.latest_lid_close_time = parsed.latest_lid_close_time;
                telemetry.best_night_dt = parsed.best_night_dt;
            }
            Err(e) => {
                let why = if e.contains("timed out") {
                    "timed out"
                } else {
                    "unavailable"
                };
                telemetry.notes.push(format!(
                    "Windows System Event Log sleep/crash telemetry {why} in current environment."
                ));
            }
        },
    }

    // Low battery cliffhangers: Kernel-Power 524 (critical battery trigger) and Kernel-Power 105
    // (power source change) where AC came back with the battery nearly empty. XML carries the
    // remaining/full capacity that the text format hides.
    let batt_q = format!(
        "/q:*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=524 or EventID=105) and {time_filter}]]"
    );
    let max_batt = if config.quick { "/c:1500" } else { "/c:5000" };
    match command_budget_ms(config, 5_000) {
        None => telemetry
            .notes
            .push("time budget hit: skipped low-battery event log".to_string()),
        Some(budget) => match run_command_with_timeout(
            "wevtutil",
            &["qe", "System", &batt_q, max_batt, "/rd:true", "/f:xml"],
            budget,
        ) {
            Ok(output) => {
                telemetry.low_battery_cliffhangers = parse_windows_battery_xml(&output, year);
            }
            Err(_) => {
                telemetry.notes.push(
                    "Low-battery cliffhanger events (Kernel-Power 524/105) unavailable."
                        .to_string(),
                );
            }
        },
    }

    telemetry
}

#[cfg(target_os = "macos")]
fn collect_os_power_telemetry(config: &ScanConfig, home: Option<&Path>) -> PowerTelemetry {
    let year = config.year;
    let pmset = match command_budget_ms(config, 5_000) {
        Some(budget) => run_command_with_timeout("pmset", &["-g", "log"], budget),
        None => Err("time budget hit".to_string()),
    };
    let mut telemetry = match pmset {
        Ok(output) => parse_macos_pmset_log(&output, year),
        Err(_) => PowerTelemetry {
            notes: vec![
                "macOS pmset sleep/wake telemetry unavailable in current environment.".to_string(),
            ],
            ..Default::default()
        },
    };
    if config.out_of_time() {
        return telemetry;
    }

    let mut diag_dirs = vec![PathBuf::from("/Library/Logs/DiagnosticReports")];
    if let Some(h) = home {
        diag_dirs.push(h.join("Library").join("Logs").join("DiagnosticReports"));
    }
    let panic_files = count_macos_panic_reports(&diag_dirs, year);
    if panic_files > 0 {
        telemetry.unexpected_reboots_or_crashes =
            telemetry.unexpected_reboots_or_crashes.max(panic_files);
    }

    telemetry
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn collect_os_power_telemetry(config: &ScanConfig, _home: Option<&Path>) -> PowerTelemetry {
    let year = config.year;
    let mut telemetry = PowerTelemetry::default();
    let mut best_night: Option<(u32, NaiveDateTime)> = None;

    if let Ok(proc_uptime) = std::fs::read_to_string("/proc/uptime") {
        if let Some(secs_str) = proc_uptime.split_whitespace().next() {
            if let Ok(secs) = secs_str.parse::<f64>() {
                telemetry.longest_uptime_streak_days = secs / 86_400.0;
            }
        }
    }

    let since = format!("{year}-01-01");
    let until = format!("{year}-12-31 23:59:59");
    let journal_budget = command_budget_ms(config, 4_000).unwrap_or(0);
    match run_command_with_timeout(
        "journalctl",
        &[
            "--since",
            &since,
            "--until",
            &until,
            "-u",
            "systemd-suspend.service",
            "-u",
            "systemd-hibernate.service",
            "--no-pager",
            "-q",
            "-n",
            "2000",
        ],
        journal_budget,
    ) {
        Ok(output) => {
            let parsed = parse_linux_journalctl_sleep(&output, year);
            telemetry.sleep_wake_cycles = parsed.sleep_wake_cycles;
            telemetry.low_battery_cliffhangers = parsed.low_battery_cliffhangers;
            if let Some(dt) = parsed.best_night_dt {
                consider_late_night(dt, &mut best_night);
            }
        }
        Err(_) => {
            telemetry.notes.push(
                "Sleep/lid-close history via systemd journal (`journalctl`) unavailable on this Linux host."
                    .to_string(),
            );
        }
    }

    let last_budget = command_budget_ms(config, 3_000).unwrap_or(0);
    let last_output = run_command_with_timeout("last", &["-x", "-F"], last_budget)
        .or_else(|_| run_command_with_timeout("last", &["reboot"], last_budget));
    match last_output {
        Ok(output) => {
            let parsed = parse_linux_last_x(&output, year);
            telemetry.unexpected_reboots_or_crashes = parsed.unexpected_reboots_or_crashes;
            telemetry.longest_uptime_streak_days = telemetry
                .longest_uptime_streak_days
                .max(parsed.longest_uptime_streak_days);
            if telemetry.sleep_wake_cycles == 0 {
                telemetry.sleep_wake_cycles = parsed.sleep_wake_cycles;
            }
            if let Some(dt) = parsed.best_night_dt {
                consider_late_night(dt, &mut best_night);
            }
        }
        Err(_) => {
            telemetry.notes.push(
                "Linux reboot/shutdown history (`last -x -F`) unavailable; using live /proc/uptime."
                    .to_string(),
            );
        }
    }

    if let Some((_, dt)) = best_night {
        telemetry.best_night_dt = Some(dt);
        telemetry.latest_lid_close_time = Some(format_late_night_label(dt));
    }

    telemetry
}

#[allow(dead_code)]
fn parse_windows_power_events(text: &str, year: i32) -> PowerTelemetry {
    let mut out = PowerTelemetry::default();
    let mut sleep_events: u64 = 0;
    let mut wake_events: u64 = 0;
    let mut crash_timestamps: Vec<DateTime<Utc>> = Vec::new();
    let mut undated_crashes: u64 = 0;
    let mut boot_timestamps: Vec<DateTime<Utc>> = Vec::new();
    let mut all_timestamps: Vec<DateTime<Utc>> = Vec::new();
    let mut best_night: Option<(u32, NaiveDateTime)> = None;

    let mut cur_id: Option<u32> = None;
    let mut cur_source: Option<String> = None;
    let mut cur_dt_utc: Option<DateTime<Utc>> = None;
    let mut cur_dt_local: Option<NaiveDateTime> = None;

    let flush_event = |id: Option<u32>,
                       source: Option<&str>,
                       dt_utc: Option<DateTime<Utc>>,
                       dt_local: Option<NaiveDateTime>,
                       sleep_events: &mut u64,
                       wake_events: &mut u64,
                       out: &mut PowerTelemetry,
                       crash_ts: &mut Vec<DateTime<Utc>>,
                       undated_crashes: &mut u64,
                       boot_ts: &mut Vec<DateTime<Utc>>,
                       all_ts: &mut Vec<DateTime<Utc>>,
                       best_night: &mut Option<(u32, NaiveDateTime)>| {
        let Some(eid) = id else { return };
        // Filter to target year using local year when available (falls back to UTC year).
        if let Some(local_dt) = dt_local {
            if local_dt.year() != year {
                return;
            }
        } else if let Some(dt) = dt_utc {
            if dt.year() != year {
                return;
            }
        }
        if let Some(dt) = dt_utc {
            all_ts.push(dt);
        }

        match eid {
            42 | 506 => {
                *sleep_events += 1;
                if let Some(local_dt) = dt_local {
                    consider_late_night(local_dt, best_night);
                }
            }
            1 => {
                let is_power_troubleshooter = source
                    .map(|s| s.to_ascii_lowercase().contains("power-troubleshooter"))
                    .unwrap_or(true);
                if is_power_troubleshooter {
                    *wake_events += 1;
                }
            }
            507 => {
                *wake_events += 1;
            }
            41 | 6008 => {
                // Kernel-Power 41 and EventLog 6008 are logged together for the same dirty
                // boot; they are merged into one crash below.
                match dt_utc {
                    Some(dt) => crash_ts.push(dt),
                    None => *undated_crashes += 1,
                }
            }
            12 => {
                let is_kernel_general = source
                    .map(|s| s.to_ascii_lowercase().contains("kernel-general"))
                    .unwrap_or(true);
                if is_kernel_general {
                    if let Some(dt) = dt_utc {
                        boot_ts.push(dt);
                    }
                }
            }
            // 105 (power source change) is only a cliffhanger with a near-empty battery,
            // which the text format cannot show: see `parse_windows_battery_xml`.
            524 => {
                out.low_battery_cliffhangers += 1;
            }
            _ => {}
        }
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("Event[") {
            flush_event(
                cur_id,
                cur_source.as_deref(),
                cur_dt_utc,
                cur_dt_local,
                &mut sleep_events,
                &mut wake_events,
                &mut out,
                &mut crash_timestamps,
                &mut undated_crashes,
                &mut boot_timestamps,
                &mut all_timestamps,
                &mut best_night,
            );
            cur_id = None;
            cur_source = None;
            cur_dt_utc = None;
            cur_dt_local = None;
            continue;
        }

        if let Some(rest) = line.strip_prefix("Event ID:") {
            cur_id = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = line.strip_prefix("Source:") {
            cur_source = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("Date:") {
            if let Some((utc_dt, local_dt)) = parse_wevtutil_date(rest.trim()) {
                cur_dt_utc = Some(utc_dt);
                cur_dt_local = Some(local_dt);
            }
        }
    }

    flush_event(
        cur_id,
        cur_source.as_deref(),
        cur_dt_utc,
        cur_dt_local,
        &mut sleep_events,
        &mut wake_events,
        &mut out,
        &mut crash_timestamps,
        &mut undated_crashes,
        &mut boot_timestamps,
        &mut all_timestamps,
        &mut best_night,
    );

    out.sleep_wake_cycles = if sleep_events > 0 && wake_events > 0 {
        sleep_events.max(wake_events)
    } else {
        sleep_events + wake_events
    };

    if let Some((_, dt)) = best_night {
        out.best_night_dt = Some(dt);
        out.latest_lid_close_time = Some(format_late_night_label(dt));
    }

    // One dirty boot logs both 41 and 6008 within seconds: merge events < 10 minutes apart.
    crash_timestamps.sort();
    let mut crash_clusters = 0u64;
    let mut last_crash: Option<DateTime<Utc>> = None;
    for &ts in &crash_timestamps {
        if last_crash.is_none_or(|prev| (ts - prev).num_minutes() >= 10) {
            crash_clusters += 1;
        }
        last_crash = Some(ts);
    }
    out.unexpected_reboots_or_crashes = crash_clusters + undated_crashes;

    // Longest uptime streak: biggest gap between consecutive boots (Kernel-General 12).
    boot_timestamps.sort();
    boot_timestamps.dedup();
    if boot_timestamps.len() >= 2 {
        for pair in boot_timestamps.windows(2) {
            let gap_days = (pair[1] - pair[0]).num_seconds() as f64 / 86_400.0;
            if gap_days > out.longest_uptime_streak_days {
                out.longest_uptime_streak_days = gap_days;
            }
        }
    } else {
        // Fallback without boot events: gaps between crash timestamps (or event span).
        for pair in crash_timestamps.windows(2) {
            let gap_days = (pair[1] - pair[0]).num_seconds() as f64 / 86_400.0;
            if gap_days > 0.0 && gap_days <= 90.0 && gap_days > out.longest_uptime_streak_days {
                out.longest_uptime_streak_days = gap_days;
            }
        }
        if out.longest_uptime_streak_days == 0.0 && all_timestamps.len() >= 2 {
            all_timestamps.sort();
            let span_days = (all_timestamps[all_timestamps.len() - 1] - all_timestamps[0])
                .num_seconds() as f64
                / 86_400.0;
            if span_days > 0.0 && span_days <= 30.0 {
                out.longest_uptime_streak_days = span_days;
            }
        }
    }

    out
}

/// Counts low-battery cliffhangers from `wevtutil /f:xml` Kernel-Power output: every 524
/// ("Critical Battery Trigger Met") plus every 105 (power source change) where AC came back
/// online with <= 5% charge left. Events within 15 minutes of each other count once.
#[allow(dead_code)]
fn parse_windows_battery_xml(xml: &str, year: i32) -> u64 {
    fn tag_text<'a>(ev: &'a str, open: &str) -> Option<&'a str> {
        let start = ev.find(open)? + open.len();
        let rest = &ev[start..];
        let end = rest.find('<')?;
        Some(rest[..end].trim())
    }
    let mut hits: Vec<DateTime<Utc>> = Vec::new();
    let mut undated = 0u64;
    for ev in xml.split("<Event ").skip(1) {
        let Some(id) = tag_text(ev, "<EventID>")
            .and_then(|v| v.parse::<u32>().ok())
            .or_else(|| {
                // `<EventID Qualifiers='...'>524</EventID>`
                let i = ev.find("<EventID")?;
                let gt = ev[i..].find('>')? + i + 1;
                let end = ev[gt..].find('<')? + gt;
                ev[gt..end].trim().parse::<u32>().ok()
            })
        else {
            continue;
        };
        let ts = ev
            .find("SystemTime='")
            .or_else(|| ev.find("SystemTime=\""))
            .and_then(|i| {
                let start = i + "SystemTime='".len();
                let raw = ev.get(start..start + 40)?;
                let end = raw.find(['\'', '"'])?;
                parse_wevtutil_date(&raw[..end])
            });
        if let Some((utc, local)) = ts {
            if local.year() != year && utc.year() != year {
                continue;
            }
        }
        let is_hit = match id {
            524 => true,
            105 => {
                let ac = tag_text(ev, "<Data Name='AcOnline'>")
                    .map(|v| v.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                let remaining = tag_text(ev, "<Data Name='RemainingCapacity'>")
                    .and_then(|v| v.parse::<f64>().ok());
                let full = tag_text(ev, "<Data Name='FullChargeCapacity'>")
                    .and_then(|v| v.parse::<f64>().ok());
                match (remaining, full) {
                    (Some(r), Some(f)) if f > 0.0 => ac && r / f <= 0.05,
                    _ => false,
                }
            }
            _ => false,
        };
        if is_hit {
            match ts {
                Some((utc, _)) => hits.push(utc),
                None => undated += 1,
            }
        }
    }
    hits.sort();
    let mut clusters = 0u64;
    let mut last: Option<DateTime<Utc>> = None;
    for ts in hits {
        if last.is_none_or(|prev| (ts - prev).num_minutes() >= 15) {
            clusters += 1;
        }
        last = Some(ts);
    }
    clusters + undated
}

#[allow(dead_code)]
fn parse_wevtutil_date(raw: &str) -> Option<(DateTime<Utc>, NaiveDateTime)> {
    // Handles RFC3339 / ISO-8601 with arbitrary fractional digits:
    // e.g. `2026-10-14T22:15:33.4120000Z`, `2026-10-14T22:15:33.1234567890Z`,
    // `2026-10-14T22:15:33+05:30`, `2026-10-14T22:15:33+0000`, or naive local `2026-10-14T22:15:33`.
    let s = raw.trim();
    if !s.is_ascii() || s.len() < 19 {
        return None;
    }

    let mut base = s[..19].to_string();
    if base.as_bytes()[10] == b' ' {
        base.replace_range(10..11, "T");
    }
    let naive = NaiveDateTime::parse_from_str(&base, "%Y-%m-%dT%H:%M:%S").ok()?;

    let mut rest = &s[19..];
    if rest.starts_with('.') || rest.starts_with(',') {
        let after_dot = &rest[1..];
        let frac_len = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
        rest = &after_dot[frac_len..];
    }
    let tz = rest.trim();

    if tz.is_empty() {
        let utc_dt = Local
            .from_local_datetime(&naive)
            .earliest()
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|| Utc.from_utc_datetime(&naive));
        return Some((utc_dt, naive));
    }

    if tz.eq_ignore_ascii_case("Z") {
        let utc_dt = Utc.from_utc_datetime(&naive);
        let local_dt = utc_dt.with_timezone(&Local).naive_local();
        return Some((utc_dt, local_dt));
    }

    if tz.starts_with('+') || tz.starts_with('-') {
        let norm_tz = if tz.len() == 5 && tz[1..].bytes().all(|b| b.is_ascii_digit()) {
            format!("{}:{}", &tz[..3], &tz[3..])
        } else {
            tz.to_string()
        };
        let dt = DateTime::parse_from_rfc3339(&format!("{base}{norm_tz}")).ok()?;
        let utc_dt = dt.with_timezone(&Utc);
        let local_dt = utc_dt.with_timezone(&Local).naive_local();
        return Some((utc_dt, local_dt));
    }

    None
}

#[allow(dead_code)]
fn parse_macos_pmset_log(text: &str, year: i32) -> PowerTelemetry {
    let mut out = PowerTelemetry::default();
    let mut sleeps: u64 = 0;
    let mut wakes: u64 = 0;
    let mut best_night: Option<(u32, NaiveDateTime)> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        let Some(ts_prefix) = trimmed.get(..19) else {
            continue;
        };
        let Ok(dt) = NaiveDateTime::parse_from_str(ts_prefix, "%Y-%m-%d %H:%M:%S") else {
            continue;
        };
        if dt.year() != year {
            continue;
        }
        let event_kind = extract_pmset_event_kind(trimmed);
        let lower = trimmed.to_ascii_lowercase();

        if event_kind == "sleep" || lower.contains("entering sleep") {
            sleeps += 1;
            consider_late_night(dt, &mut best_night);
        } else if event_kind == "wake" || event_kind == "darkwake" || lower.contains("wake from") {
            wakes += 1;
        }

        if lower.contains("kernel panic") || lower.contains("previous shutdown cause: -") {
            out.unexpected_reboots_or_crashes += 1;
        }

        let low_charge = extract_charge_percent(&lower)
            .map(|pct| (pct > 0 && pct < 5) || (pct == 0 && lower.contains("using batt")))
            .unwrap_or(false);
        if low_charge
            || lower.contains("low power")
            || lower.contains("critically low")
            || lower.contains("battery is low")
        {
            out.low_battery_cliffhangers += 1;
        }
    }

    out.sleep_wake_cycles = if sleeps > 0 && wakes > 0 {
        sleeps.max(wakes)
    } else {
        sleeps + wakes
    };
    if let Some((_, dt)) = best_night {
        out.best_night_dt = Some(dt);
        out.latest_lid_close_time = Some(format_late_night_label(dt));
    }
    out
}

#[allow(dead_code)]
fn extract_pmset_event_kind(trimmed: &str) -> String {
    let Some(rest) = trimmed.get(19..) else {
        return String::new();
    };
    let mut parts = rest.split_whitespace();
    let Some(first) = parts.next() else {
        return String::new();
    };
    let is_tz = (first.starts_with('+') || first.starts_with('-'))
        && first
            .as_bytes()
            .get(1..5)
            .map(|b| b.iter().all(|c| c.is_ascii_digit()))
            .unwrap_or(false);
    let token = if is_tz {
        parts.next().unwrap_or("")
    } else {
        first
    };
    token.to_ascii_lowercase()
}

#[allow(dead_code)]
fn extract_charge_percent(lower: &str) -> Option<u32> {
    let idx = lower.find("charge:")?;
    let after = lower[idx + "charge:".len()..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let rest = &after[digits.len()..];
    if rest.trim_start().starts_with('%') {
        digits.parse::<u32>().ok()
    } else {
        None
    }
}

#[allow(dead_code)]
fn count_macos_panic_reports(dirs: &[PathBuf], year: i32) -> u64 {
    const MAX_ENTRIES_PER_DIR: usize = 1000;
    let mut count = 0u64;

    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        for entry in WalkDir::new(dir)
            .max_depth(2)
            .into_iter()
            .flatten()
            .take(MAX_ENTRIES_PER_DIR)
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            let is_panic = lower.ends_with(".panic")
                || lower.ends_with(".panic.ips")
                || lower.starts_with("kernel_")
                || lower.starts_with("panic-full-");
            if !is_panic {
                continue;
            }

            let file_year = extract_year_from_panic_filename(name).or_else(|| {
                std::fs::metadata(path)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|st| DateTime::<Local>::from(st).year())
            });
            if file_year == Some(year) {
                count += 1;
            }
        }
    }

    count
}

#[allow(dead_code)]
fn extract_year_from_panic_filename(name: &str) -> Option<i32> {
    // Matches `YYYY-MM-DD` anywhere in macOS diagnostic filenames like
    // `panic-full-2026-04-12-031522.0003.ips` or `Kernel_2026-05-01-142210_MacBook.panic`.
    let bytes = name.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        if bytes[i + 4] == b'-'
            && bytes[i + 7] == b'-'
            && bytes[i..i + 4].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 5..i + 7].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 8..i + 10].iter().all(|b| b.is_ascii_digit())
        {
            if let Ok(y) = std::str::from_utf8(&bytes[i..i + 4])
                .unwrap_or("")
                .parse::<i32>()
            {
                if (2000..=2100).contains(&y) {
                    return Some(y);
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
fn parse_linux_journalctl_sleep(text: &str, year: i32) -> PowerTelemetry {
    let mut out = PowerTelemetry::default();
    let mut sleep_starts: u64 = 0;
    let mut sleep_enters: u64 = 0;
    let mut wake_finishes: u64 = 0;
    let mut wake_resumes: u64 = 0;
    let mut best_night: Option<(u32, NaiveDateTime)> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let dt = parse_journalctl_timestamp(trimmed, year);
        if let Some(parsed_dt) = dt {
            if parsed_dt.year() != year {
                continue;
            }
        }

        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("starting system suspend")
            || lower.contains("starting system hibernate")
            || lower.contains("starting systemd-suspend")
            || lower.contains("starting systemd-hibernate")
        {
            sleep_starts += 1;
            if let Some(parsed_dt) = dt {
                consider_late_night(parsed_dt, &mut best_night);
            }
        } else if lower.contains("entering sleep state")
            || lower.contains("performing sleep operation")
        {
            sleep_enters += 1;
            if let Some(parsed_dt) = dt {
                consider_late_night(parsed_dt, &mut best_night);
            }
        } else if lower.contains("finished system suspend")
            || lower.contains("finished system hibernate")
            || lower.contains("finished systemd-suspend")
            || lower.contains("finished systemd-hibernate")
        {
            wake_finishes += 1;
        } else if lower.contains("returned from sleep") || lower.contains("system resumed") {
            wake_resumes += 1;
        }

        if lower.contains("critically low")
            || lower.contains("low battery")
            || lower.contains("critical battery")
        {
            out.low_battery_cliffhangers += 1;
        }
    }

    let sleeps = if sleep_starts > 0 {
        sleep_starts
    } else {
        sleep_enters
    };
    let wakes = if wake_finishes > 0 {
        wake_finishes
    } else {
        wake_resumes
    };
    out.sleep_wake_cycles = if sleeps > 0 && wakes > 0 {
        sleeps.max(wakes)
    } else {
        sleeps + wakes
    };

    if let Some((_, dt)) = best_night {
        out.best_night_dt = Some(dt);
        out.latest_lid_close_time = Some(format_late_night_label(dt));
    }
    out
}

#[allow(dead_code)]
fn parse_journalctl_timestamp(trimmed: &str, year: i32) -> Option<NaiveDateTime> {
    // Format 1: ISO-8601 prefix (`2026-03-14T02:41:12+0000 ...` or `2026-03-14 02:41:12 ...`)
    if trimmed.len() >= 19
        && trimmed.as_bytes()[..4].iter().all(|b| b.is_ascii_digit())
        && trimmed.as_bytes()[4] == b'-'
    {
        let first_tok = trimmed.split_whitespace().next().unwrap_or("");
        if let Some((_, local_dt)) = parse_wevtutil_date(first_tok) {
            return Some(local_dt);
        }
        if let Some(prefix) = trimmed.get(..19) {
            if let Some((_, local_dt)) = parse_wevtutil_date(prefix) {
                return Some(local_dt);
            }
        }
    }

    // Format 2: Default syslog short format (`Mar 14 02:41:12 host ...`)
    let mut parts = trimmed.split_whitespace();
    let mon = parts.next()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    let hms = parts.next()?;
    NaiveDateTime::parse_from_str(&format!("{year} {mon} {day:02} {hms}"), "%Y %b %d %H:%M:%S").ok()
}

#[allow(dead_code)]
fn parse_linux_last_x(text: &str, year: i32) -> PowerTelemetry {
    let mut out = PowerTelemetry::default();
    let mut best_night: Option<(u32, NaiveDateTime)> = None;
    let mut suspend_events: u64 = 0;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let is_reboot = lower.starts_with("reboot");
        let is_shutdown = lower.starts_with("shutdown");
        let is_suspend = lower.contains("suspend") || lower.contains("hibernate");

        if !is_reboot && !is_shutdown && !is_suspend {
            continue;
        }

        let parsed_dt = parse_last_x_timestamp(trimmed);
        if let Some(dt) = parsed_dt {
            if dt.year() != year {
                continue;
            }
        }

        if is_reboot {
            if lower.contains("crash") {
                out.unexpected_reboots_or_crashes += 1;
            }
            if let Some(days) = parse_last_duration_days(trimmed) {
                if days > out.longest_uptime_streak_days {
                    out.longest_uptime_streak_days = days;
                }
            }
        }

        if is_suspend {
            suspend_events += 1;
        }

        if is_shutdown || is_suspend {
            if let Some(dt) = parsed_dt {
                consider_late_night(dt, &mut best_night);
            }
        }
    }

    out.sleep_wake_cycles = suspend_events;
    if let Some((_, dt)) = best_night {
        out.best_night_dt = Some(dt);
        out.latest_lid_close_time = Some(format_late_night_label(dt));
    }
    out
}

#[allow(dead_code)]
fn parse_last_x_timestamp(line: &str) -> Option<NaiveDateTime> {
    // Matches `Dow Mon DD HH:MM:SS YYYY` produced by `last -x -F`
    const DOWS: &[&str] = &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 5 {
        return None;
    }
    for win in tokens.windows(5) {
        let [dow, mon, day_s, hms, yr_s] = [win[0], win[1], win[2], win[3], win[4]];
        if !DOWS.contains(&dow) {
            continue;
        }
        if yr_s.len() != 4 || !yr_s.bytes().all(|b| b.is_ascii_digit()) || !hms.contains(':') {
            continue;
        }
        let Ok(day) = day_s.parse::<u32>() else {
            continue;
        };
        if let Ok(dt) = NaiveDateTime::parse_from_str(
            &format!("{yr_s} {mon} {day:02} {hms}"),
            "%Y %b %d %H:%M:%S",
        ) {
            return Some(dt);
        }
    }
    None
}

#[allow(dead_code)]
fn parse_last_duration_days(line: &str) -> Option<f64> {
    // Extracts parenthesized duration like `(12+04:33)` or `(08:30)`
    let open = line.rfind('(')?;
    let close = line[open + 1..].find(')')?;
    let dur = line[open + 1..open + 1 + close].trim();

    let (days, hm) = if let Some((days_s, hm)) = dur.split_once('+') {
        (days_s.trim().parse::<f64>().ok()?, hm)
    } else {
        (0.0, dur)
    };

    let (h_s, m_s) = hm.split_once(':')?;
    let hours = h_s.trim().parse::<f64>().ok()?;
    let mins = m_s.trim().parse::<f64>().ok()?;
    Some(days + (hours / 24.0) + (mins / 1440.0))
}

fn consider_late_night(dt: NaiveDateTime, best: &mut Option<(u32, NaiveDateTime)>) {
    let h = dt.hour();
    let m = dt.minute();
    // Night window: 22:00..23:59 (score 0..119), then 00:00..05:59 (score 120..479).
    // Strictly prefers the latest hour past midnight (00:00..05:59), then 22:00..23:59.
    let lateness_min = if h >= 22 {
        (h - 22) * 60 + m
    } else if h < 6 {
        (h + 2) * 60 + m
    } else {
        return;
    };

    match best {
        Some((best_score, _)) if lateness_min <= *best_score => {}
        _ => *best = Some((lateness_min, dt)),
    }
}

fn format_late_night_label(dt: NaiveDateTime) -> String {
    let hour24 = dt.hour();
    let (ampm, hour12) = if hour24 == 0 {
        ("AM", 12)
    } else if hour24 < 12 {
        ("AM", hour24)
    } else if hour24 == 12 {
        ("PM", 12)
    } else {
        ("PM", hour24 - 12)
    };
    format!(
        "{:02}:{:02} {} ({} {})",
        hour12,
        dt.minute(),
        ampm,
        dt.format("%b"),
        dt.day()
    )
}

// ============================================================================
// Search Amnesia & Browser Rabbit Holes
// ============================================================================

/// Signals that tell a navigational search ("zipnotes", "github login") from genuine
/// "I keep re-googling this" amnesia.
#[derive(Debug, Default)]
struct AmnesiaContext {
    /// Registrable labels of visited domains (`zipnotes` for `app.zipnotes.io`).
    domain_labels: HashSet<String>,
    /// Local project/repo directory names (lowercase, `-`/`_` turned into spaces).
    own_names: HashSet<String>,
    /// The current user's login name(s): self-searches never become samples.
    self_names: Vec<String>,
}

impl AmnesiaContext {
    fn build(visits: &[BrowserVisit], config: &ScanConfig) -> Self {
        let mut ctx = AmnesiaContext::default();
        for v in visits {
            if let Some(label) = registrable_label(&v.domain) {
                if !ctx.domain_labels.contains(label) {
                    ctx.domain_labels.insert(label.to_string());
                }
            }
        }
        // Cheap: names of first- and second-level directories under each dev root.
        let mut budget = if config.quick { 2_000usize } else { 20_000 };
        for root in &config.dev_roots {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                if budget == 0 || config.out_of_time() {
                    break;
                }
                budget -= 1;
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                ctx.add_own_name(&name);
                if let Ok(children) = std::fs::read_dir(entry.path()) {
                    for child in children.flatten() {
                        if budget == 0 {
                            break;
                        }
                        budget -= 1;
                        if child.file_type().is_ok_and(|t| t.is_dir()) {
                            ctx.add_own_name(&child.file_name().to_string_lossy());
                        }
                    }
                }
            }
        }
        for key in ["USERNAME", "USER"] {
            if let Ok(v) = std::env::var(key) {
                let v = v.trim().to_ascii_lowercase();
                if v.len() >= 3 && !ctx.self_names.contains(&v) {
                    ctx.self_names.push(v);
                }
            }
        }
        ctx
    }

    fn add_own_name(&mut self, raw: &str) {
        let norm = raw
            .to_ascii_lowercase()
            .replace(['-', '_', '.'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if norm.len() >= 3 && !norm.starts_with(' ') {
            self.own_names.insert(norm);
        }
    }
}

/// `app.zipnotes.io` -> `zipnotes`, `bbc.co.uk` -> `bbc`. None for IPs / bare hosts.
fn registrable_label(domain: &str) -> Option<&str> {
    let labels: Vec<&str> = domain.split('.').filter(|l| !l.is_empty()).collect();
    let n = labels.len();
    if n < 2 || labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let sld = labels[n - 2];
    let label = if n >= 3
        && labels[n - 1].len() == 2
        && matches!(
            sld,
            "co" | "com" | "org" | "net" | "ac" | "gov" | "edu" | "ne" | "or" | "go"
        ) {
        labels[n - 3]
    } else {
        sld
    };
    (label.len() >= 3).then_some(label)
}

const NAV_FILLER: &[&str] = &[
    "login",
    "log",
    "in",
    "signin",
    "sign",
    "up",
    "signup",
    "website",
    "site",
    "official",
    "app",
    "apps",
    "download",
    "dashboard",
    "console",
    "home",
    "homepage",
    "portal",
    "account",
    "www",
    "com",
    "by",
    "the",
    "my",
    "web",
    "page",
    "online",
    "store",
    "net",
    "org",
    "io",
    "ai",
    "dev",
];

const SENSITIVE_QUERY_SUBSTRINGS: &[&str] = &[
    "health",
    "insurance",
    "medical",
    "medicine",
    "doctor",
    "hospital",
    "clinic",
    "symptom",
    "disease",
    "cancer",
    "diabet",
    "pregnan",
    "therapy",
    "therapist",
    "psychiat",
    "depress",
    "anxiety",
    "suicid",
    "rehab",
    "addiction",
    "bank",
    "loan",
    "mortgage",
    "credit card",
    "credit score",
    "debt",
    "bankrupt",
    "salary",
    "salaries",
    "payslip",
    "income",
    "lawyer",
    "attorney",
    "legal",
    "lawsuit",
    "court",
    "divorce",
    "custody",
    "immigration",
    "pension",
    "dating",
    "pharmacy",
    "prescription",
    "covid",
    "vaccine",
];
const SENSITIVE_QUERY_TOKENS: &[&str] = &[
    "std", "sti", "hiv", "emi", "ctc", "itr", "tax", "taxes", "ssn", "visa", "fired", "layoff",
    "layoffs", "rent", "pay",
];

fn query_tokens(query: &str) -> Vec<String> {
    query
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '/' | '+'))
        .map(|t| {
            t.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

fn looks_like_url(query: &str) -> bool {
    if query.contains("://") || query.contains("www.") || query.contains('@') {
        return true;
    }
    query.split_whitespace().any(|tok| {
        let tok = tok.trim_end_matches('/');
        match tok.rsplit_once('.') {
            Some((host, tld)) => {
                !host.is_empty()
                    && (2..=6).contains(&tld.len())
                    && tld.chars().all(|c| c.is_ascii_alphabetic())
                    && !host.ends_with('.')
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
            }
            None => false,
        }
    })
}

/// True if a query is navigation (typing a site/brand/project name into the search box),
/// not a genuine repeated question.
fn is_navigational_query(query: &str, ctx: &AmnesiaContext) -> bool {
    if looks_like_url(query) {
        return true;
    }
    let tokens = query_tokens(query);
    if tokens.len() <= 1 {
        return true;
    }
    let joined = tokens.join(" ");
    if ctx.own_names.contains(&joined) {
        return true;
    }
    let remaining = tokens
        .iter()
        .filter(|t| t.chars().count() >= 2)
        .filter(|t| !ctx.domain_labels.contains(t.as_str()))
        .filter(|t| !ctx.own_names.contains(t.as_str()))
        .filter(|t| !NAV_FILLER.contains(&t.as_str()))
        .count();
    remaining == 0
}

fn is_self_search(query: &str, ctx: &AmnesiaContext) -> bool {
    query_tokens(query)
        .iter()
        .any(|t| ctx.self_names.iter().any(|n| t.starts_with(n.as_str())))
}

fn is_sensitive_query(query: &str) -> bool {
    let lower = query.to_lowercase();
    SENSITIVE_QUERY_SUBSTRINGS.iter().any(|s| lower.contains(s))
        || query_tokens(&lower)
            .iter()
            .any(|t| SENSITIVE_QUERY_TOKENS.contains(&t.as_str()))
}

#[cfg(test)]
fn compute_repeated_search_amnesia(visits: &[BrowserVisit]) -> Vec<NamedCount> {
    compute_repeated_search_amnesia_with(visits, &AmnesiaContext::default())
}

fn compute_repeated_search_amnesia_with(
    visits: &[BrowserVisit],
    ctx: &AmnesiaContext,
) -> Vec<NamedCount> {
    let mut by_query: HashMap<String, Vec<DateTime<Utc>>> = HashMap::new();
    for v in visits {
        if let Some(q) = extract_search_query(&v.url) {
            by_query.entry(q).or_default().push(v.visited_at);
        }
    }

    let mut repeated: Vec<NamedCount> = Vec::new();
    for (query, mut timestamps) in by_query {
        if is_navigational_query(&query, ctx)
            || is_self_search(&query, ctx)
            || is_sensitive_query(&query)
        {
            continue;
        }
        timestamps.sort();
        let mut distinct_sessions: u64 = 0;
        let mut last_seen: Option<DateTime<Utc>> = None;
        for ts in timestamps {
            match last_seen {
                None => {
                    distinct_sessions += 1;
                }
                Some(prev) => {
                    if (ts - prev).num_seconds() > SEARCH_AMNESIA_DEDUP_SECS {
                        distinct_sessions += 1;
                    }
                }
            }
            last_seen = Some(ts);
        }

        if distinct_sessions >= 2 {
            repeated.push(NamedCount {
                name: scrub_paths(&truncate_display_query(&query, MAX_DISPLAY_QUERY_CHARS)),
                count: distinct_sessions,
            });
        }
    }

    repeated.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    repeated.truncate(8);
    repeated
}

fn truncate_display_query(query: &str, max_chars: usize) -> String {
    if query.chars().count() <= max_chars {
        return query.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = query.chars().take(keep).collect();
    let cut = if let Some(idx) = prefix.rfind(' ') {
        if prefix[..idx].chars().count() >= keep.saturating_sub(14) {
            &prefix[..idx]
        } else {
            prefix.trim_end()
        }
    } else {
        prefix.trim_end()
    };
    format!("{}...", cut.trim_end())
}

/// Extracts and normalizes search queries from Google, Bing, DuckDuckGo, Kagi, Perplexity, StackOverflow, YouTube.
pub(crate) fn extract_search_query(url: &str) -> Option<String> {
    let domain = extract_domain(url);
    if domain.is_empty() {
        return None;
    }

    let (_, after_scheme) = url.trim().split_once("://")?;
    let path_and_query = match after_scheme.find(['/', '?']) {
        Some(idx) => &after_scheme[idx..],
        None => return None,
    };
    let no_fragment = path_and_query.split('#').next().unwrap_or(path_and_query);
    let (path, query) = no_fragment.split_once('?')?;
    let path_lower = path.to_ascii_lowercase();

    let search_path = path_lower.starts_with("/search");
    let target_param = if (search_path
        && (is_google_domain(&domain) || domain == "bing.com" || domain == "stackoverflow.com"))
        || domain == "duckduckgo.com"
        || domain == "kagi.com"
        || domain == "perplexity.ai"
    {
        "q"
    } else if (domain == "youtube.com" || domain == "m.youtube.com")
        && path_lower.starts_with("/results")
    {
        "search_query"
    } else {
        return None;
    };

    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k.eq_ignore_ascii_case(target_param) {
            let decoded = percent_decode_query(v);
            let normalized = normalize_query(&decoded);
            if normalized.len() >= 2 {
                return Some(normalized);
            }
        }
    }

    None
}

fn is_google_domain(domain: &str) -> bool {
    domain == "google.com" || domain.starts_with("google.") || domain.ends_with(".google.com")
}

/// Pure-Rust URL query decoder handling `+` -> space and `%XX` UTF-8 sequences.
pub(crate) fn percent_decode_query(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn normalize_query(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn domain_matches(domain: &str, target: &str) -> bool {
    if domain == target {
        return true;
    }
    domain
        .strip_suffix(target)
        .map(|prefix| prefix.ends_with('.'))
        .unwrap_or(false)
}

fn is_excluded_rabbit_hole_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    if d.is_empty()
        || d.contains("newtab")
        || d.ends_with(".local")
        || d.starts_with("google.")
        || d.starts_with("www.google.")
    {
        return true;
    }
    if EXCLUDED_RABBIT_HOLE_EXACT.iter().any(|&ex| d == ex) {
        return true;
    }
    EXCLUDED_RABBIT_HOLE_SUFFIXES
        .iter()
        .any(|&suf| domain_matches(&d, suf))
}

fn is_spiral_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    SPIRAL_DOMAINS
        .iter()
        .any(|&target| domain_matches(&d, target))
}

fn analyze_browser_rabbit_holes(visits: &[BrowserVisit]) -> (Option<RabbitHoleRecord>, u64) {
    let mut sorted: Vec<&BrowserVisit> = visits
        .iter()
        .filter(|v| !is_excluded_rabbit_hole_domain(&v.domain))
        .collect();

    if sorted.is_empty() {
        return (None, 0);
    }

    sorted.sort_by_key(|v| v.visited_at);

    let mut longest: Option<RabbitHoleRecord> = None;
    let mut spirals: u64 = 0;

    let mut cur_domain = sorted[0].domain.as_str();
    let mut cur_start = sorted[0].visited_at;
    let mut cur_prev = sorted[0].visited_at;
    let mut cur_count: u64 = 1;

    let finish_run = |domain: &str,
                      start: DateTime<Utc>,
                      count: u64,
                      longest: &mut Option<RabbitHoleRecord>,
                      spirals: &mut u64| {
        if count >= SPIRAL_MIN_PAGES && is_spiral_domain(domain) {
            *spirals += 1;
        }
        if count >= 2 {
            let replace = match longest {
                None => true,
                Some(ref best) => count > best.consecutive_pages,
            };
            if replace {
                *longest = Some(RabbitHoleRecord {
                    domain: domain.to_string(),
                    consecutive_pages: count,
                    date_label: format!("{} {}, {}", start.format("%b"), start.day(), start.year()),
                });
            }
        }
    };

    for v in sorted.iter().skip(1) {
        let gap_mins = (v.visited_at - cur_prev).num_minutes();
        if v.domain == cur_domain && (0..=RABBIT_HOLE_GAP_MINUTES).contains(&gap_mins) {
            cur_count += 1;
            cur_prev = v.visited_at;
        } else {
            finish_run(cur_domain, cur_start, cur_count, &mut longest, &mut spirals);
            cur_domain = v.domain.as_str();
            cur_start = v.visited_at;
            cur_prev = v.visited_at;
            cur_count = 1;
        }
    }
    finish_run(cur_domain, cur_start, cur_count, &mut longest, &mut spirals);

    (longest, spirals)
}

// ============================================================================
// Calendar / Meeting Survival (RFC-5545 .ics parser)
// ============================================================================

fn collect_calendar_stats(config: &ScanConfig) -> CalendarStats {
    let mut stats = CalendarStats::default();
    let files = discover_ics_files(config);

    if files.is_empty() {
        stats.notes.push(
            "No .ics calendar files found (pass --ics <file-or-dir> to include Meeting Survival stats)."
                .to_string(),
        );
        return stats;
    }

    let mut events_in_year: Vec<CalendarEvent> = Vec::new();
    let total_files = files.len();
    for (idx, path) in files.into_iter().enumerate() {
        if config.out_of_time() {
            stats.notes.push(format!(
                "time budget hit: read {idx} of {total_files} .ics files"
            ));
            break;
        }
        match std::fs::read_to_string(&path) {
            Ok(content) => {
                stats.ics_files_scanned += 1;
                let parsed = parse_ics_events(&content, config.year);
                events_in_year.extend(parsed);
            }
            Err(_) => {
                stats.notes.push(format!(
                    "Could not read .ics file: {}",
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("calendar.ics")
                ));
            }
        }
    }

    if events_in_year.is_empty() {
        return stats;
    }

    stats.total_meetings = events_in_year.len() as u64;

    let mut total_hours = 0.0_f64;
    let mut day_counts: HashMap<NaiveDate, u64> = HashMap::new();
    let mut timed_by_day: HashMap<NaiveDate, Vec<(NaiveDateTime, NaiveDateTime)>> = HashMap::new();
    let mut title_counts: HashMap<String, u64> = HashMap::new();

    for ev in &events_in_year {
        if ev.is_recurring {
            stats.recurring_meetings += 1;
        }
        *day_counts.entry(ev.start.date()).or_insert(0) += 1;

        let trimmed_title = ev.summary.trim();
        if !trimmed_title.is_empty() {
            *title_counts.entry(trimmed_title.to_string()).or_insert(0) += 1;
        }

        if !ev.is_all_day {
            if ev.start.weekday() == Weekday::Fri && ev.start.hour() >= 16 {
                stats.friday_after_4pm_ambushes += 1;
            }
            let end_dt = ev
                .end
                .filter(|e| *e > ev.start)
                .unwrap_or_else(|| ev.start + chrono::Duration::minutes(30));
            let dur_mins = (end_dt - ev.start).num_minutes().clamp(0, 12 * 60);
            total_hours += dur_mins as f64 / 60.0;
            timed_by_day
                .entry(ev.start.date())
                .or_default()
                .push((ev.start, end_dt));
        }
    }

    stats.total_meeting_hours = round1(total_hours);

    // Back-to-back marathons: days with >= 3 consecutive timed meetings having <= 10 min gap
    for (_day, mut slots) in timed_by_day {
        if slots.len() < 3 {
            continue;
        }
        slots.sort_by_key(|(s, e)| (*s, *e));
        let mut streak = 1usize;
        let mut max_streak = 1usize;
        let mut prev_end = slots[0].1;

        for (start, end) in slots.into_iter().skip(1) {
            let gap_mins = (start - prev_end).num_minutes();
            if gap_mins <= 10 {
                streak += 1;
                if streak > max_streak {
                    max_streak = streak;
                }
                if end > prev_end {
                    prev_end = end;
                }
            } else {
                streak = 1;
                prev_end = end;
            }
        }
        if max_streak >= 3 {
            stats.back_to_back_marathons += 1;
        }
    }

    // Busiest meeting day
    if let Some((best_day, best_count)) = day_counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    {
        let noun = if best_count == 1 {
            "meeting"
        } else {
            "meetings"
        };
        stats.busiest_meeting_day = Some(format!(
            "{}, {} {} ({} {})",
            best_day.format("%a"),
            best_day.format("%b"),
            best_day.day(),
            best_count,
            noun
        ));
    }

    // Most frequent meeting title
    if let Some((best_title, _)) = title_counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    {
        stats.top_meeting_title = Some(best_title);
    }

    stats
}

fn discover_ics_files(config: &ScanConfig) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    if !config.ics_paths.is_empty() {
        for path in &config.ics_paths {
            if path.is_file() {
                if seen.insert(path.clone()) {
                    found.push(path.clone());
                }
            } else if path.is_dir() {
                for entry in WalkDir::new(path).max_depth(2).into_iter().flatten() {
                    if config.out_of_time() {
                        break;
                    }
                    let p = entry.path();
                    if p.is_file() && is_ics_file(p) && seen.insert(p.to_path_buf()) {
                        found.push(p.to_path_buf());
                    }
                }
            }
        }
        return found;
    }

    let Some(home) = config.resolved_home() else {
        return found;
    };

    let max_files = if config.quick { 10 } else { MAX_AUTO_ICS_FILES };
    // Bound the walk itself (Documents can hold huge trees), not just the matches.
    let mut entry_budget: usize = if config.quick { 4_000 } else { 40_000 };
    let mut standard_count = 0usize;
    'std_dirs: for sub in ["Downloads", "Documents", "Desktop"] {
        let root = home.join(sub);
        if !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&root).max_depth(2).into_iter().flatten() {
            if standard_count >= max_files || entry_budget == 0 || config.out_of_time() {
                break 'std_dirs;
            }
            entry_budget -= 1;
            let p = entry.path();
            if p.is_file() && is_ics_file(p) && seen.insert(p.to_path_buf()) {
                found.push(p.to_path_buf());
                standard_count += 1;
            }
        }
    }

    for (root, max_depth, max_files) in extra_os_ics_roots(&home) {
        if !root.is_dir() {
            continue;
        }
        let mut root_count = 0usize;
        for entry in WalkDir::new(&root)
            .max_depth(max_depth)
            .into_iter()
            .flatten()
        {
            if root_count >= max_files || entry_budget == 0 || config.out_of_time() {
                break;
            }
            entry_budget = entry_budget.saturating_sub(1);
            let p = entry.path();
            if p.is_file() && is_ics_file(p) && seen.insert(p.to_path_buf()) {
                found.push(p.to_path_buf());
                root_count += 1;
            }
        }
    }

    found
}

#[cfg(target_os = "macos")]
fn extra_os_ics_roots(home: &Path) -> Vec<(PathBuf, usize, usize)> {
    vec![(
        home.join("Library").join("Calendars"),
        5,
        MAX_MACOS_CALENDAR_ICS_FILES,
    )]
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn extra_os_ics_roots(home: &Path) -> Vec<(PathBuf, usize, usize)> {
    vec![
        (
            home.join(".local")
                .join("share")
                .join("evolution")
                .join("calendar"),
            4,
            MAX_LINUX_CALENDAR_ICS_FILES,
        ),
        (
            home.join(".local").join("share").join("korganizer"),
            4,
            MAX_LINUX_CALENDAR_ICS_FILES,
        ),
    ]
}

#[cfg(target_os = "windows")]
fn extra_os_ics_roots(_home: &Path) -> Vec<(PathBuf, usize, usize)> {
    Vec::new()
}

fn is_ics_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("ics"))
        .unwrap_or(false)
}

/// Unfolds RFC-5545 folded lines (lines beginning with space or tab continue the previous line).
pub(crate) fn unfold_ics_lines(content: &str) -> Vec<String> {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    for raw in normalized.split('\n') {
        if let Some(cont) = raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(cont);
            } else {
                lines.push(cont.to_string());
            }
        } else {
            lines.push(raw.to_string());
        }
    }
    lines
}

fn parse_ics_events(content: &str, year: i32) -> Vec<CalendarEvent> {
    let lines = unfold_ics_lines(content);
    let mut events = Vec::new();

    let mut in_vevent = false;
    let mut dtstart: Option<(NaiveDateTime, bool)> = None;
    let mut dtend: Option<(NaiveDateTime, bool)> = None;
    let mut summary = String::new();
    let mut is_recurring = false;
    let mut is_cancelled = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_vevent = true;
            dtstart = None;
            dtend = None;
            summary.clear();
            is_recurring = false;
            is_cancelled = false;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if in_vevent && !is_cancelled {
                if let Some((start_dt, is_all_day)) = dtstart {
                    if start_dt.year() == year {
                        events.push(CalendarEvent {
                            start: start_dt,
                            end: dtend.map(|(d, _)| d),
                            is_all_day,
                            summary: summary.clone(),
                            is_recurring,
                        });
                    }
                }
            }
            in_vevent = false;
            continue;
        }
        if !in_vevent {
            continue;
        }

        let Some((prop_part, value)) = line.split_once(':') else {
            continue;
        };
        let mut prop_segments = prop_part.split(';');
        let prop_name = prop_segments
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let params: Vec<&str> = prop_segments.collect();

        match prop_name.as_str() {
            "DTSTART" => {
                dtstart = parse_ics_datetime(&params, value.trim());
            }
            "DTEND" => {
                dtend = parse_ics_datetime(&params, value.trim());
            }
            "SUMMARY" => {
                summary = unescape_ics_text(value.trim());
            }
            "RRULE" => {
                if !value.trim().is_empty() {
                    is_recurring = true;
                }
            }
            "STATUS" if value.trim().eq_ignore_ascii_case("CANCELLED") => {
                is_cancelled = true;
            }
            _ => {}
        }
    }

    events
}

fn parse_ics_datetime(params: &[&str], value: &str) -> Option<(NaiveDateTime, bool)> {
    let is_value_date = params
        .iter()
        .any(|p| p.trim().eq_ignore_ascii_case("VALUE=DATE"));

    if is_value_date || (value.len() == 8 && value.chars().all(|c| c.is_ascii_digit())) {
        let d = NaiveDate::parse_from_str(value, "%Y%m%d").ok()?;
        return d.and_hms_opt(0, 0, 0).map(|dt| (dt, true));
    }

    if let Some(stripped) = value.strip_suffix('Z') {
        let naive_utc = NaiveDateTime::parse_from_str(stripped, "%Y%m%dT%H%M%S").ok()?;
        let utc_dt = Utc.from_utc_datetime(&naive_utc);
        let local_dt = utc_dt.with_timezone(&Local).naive_local();
        return Some((local_dt, false));
    }

    if let Ok(naive) = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S") {
        return Some((naive, false));
    }

    None
}

fn unescape_ics_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_visit(domain: &str, url: &str, ts_str: &str) -> BrowserVisit {
        let dt = DateTime::parse_from_rfc3339(ts_str)
            .expect("valid rfc3339")
            .with_timezone(&Utc);
        BrowserVisit {
            browser: "Chrome".to_string(),
            url: url.to_string(),
            domain: domain.to_string(),
            title: String::new(),
            visited_at: dt,
        }
    }

    #[test]
    fn decodes_and_extracts_search_queries() {
        assert_eq!(
            percent_decode_query("git+undo+last%20commit%3F"),
            "git undo last commit?"
        );
        assert_eq!(
            extract_search_query("https://www.google.com/search?q=git+undo++last+commit&hl=en"),
            Some("git undo last commit".to_string())
        );
        assert_eq!(
            extract_search_query("https://www.youtube.com/results?search_query=rust%20async%20pin"),
            Some("rust async pin".to_string())
        );
        assert_eq!(
            extract_search_query("https://duckduckgo.com/?q=tar%20extract%20gz"),
            Some("tar extract gz".to_string())
        );
        assert_eq!(
            extract_search_query("https://kagi.com/search?q=kagi+test"),
            Some("kagi test".to_string())
        );
        assert_eq!(
            extract_search_query("https://www.perplexity.ai/search?q=borrow%20checker"),
            Some("borrow checker".to_string())
        );
        assert_eq!(
            extract_search_query("https://stackoverflow.com/search?q=rust+lifetime"),
            Some("rust lifetime".to_string())
        );
        assert_eq!(
            extract_search_query("https://github.com/rust-lang/rust"),
            None
        );
    }

    #[test]
    fn detects_search_amnesia_and_rabbit_holes() {
        let visits = vec![
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=git+undo+commit",
                "2026-03-10T10:00:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=Git%20Undo%20Commit",
                "2026-03-11T10:00:00Z",
            ),
            mk_visit(
                "bing.com",
                "https://www.bing.com/search?q=git+undo+commit",
                "2026-03-12T10:00:00Z",
            ),
            mk_visit("docs.rs", "https://docs.rs/serde/1", "2026-04-01T14:00:00Z"),
            mk_visit("docs.rs", "https://docs.rs/serde/2", "2026-04-01T14:05:00Z"),
            mk_visit("docs.rs", "https://docs.rs/serde/3", "2026-04-01T14:12:00Z"),
            mk_visit("docs.rs", "https://docs.rs/serde/4", "2026-04-01T14:20:00Z"),
            mk_visit("docs.rs", "https://docs.rs/serde/5", "2026-04-01T14:28:00Z"),
            mk_visit(
                "localhost",
                "http://localhost:3000/",
                "2026-04-01T14:29:00Z",
            ),
        ];

        let amnesia = compute_repeated_search_amnesia(&visits);
        assert_eq!(amnesia.len(), 1);
        assert_eq!(amnesia[0].name, "git undo commit");
        assert_eq!(amnesia[0].count, 3);

        let (hole, spirals) = analyze_browser_rabbit_holes(&visits);
        let hole = hole.expect("rabbit hole found");
        assert_eq!(hole.domain, "docs.rs");
        assert_eq!(hole.consecutive_pages, 5);
        assert_eq!(spirals, 1);
    }

    #[test]
    fn parses_rfc5545_ics_with_unfolding_ambushes_and_marathons() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
DTSTART;TZID=America/New_York:20261016T090000\r\n\
DTEND;TZID=America/New_York:20261016T100000\r\n\
SUMMARY:Quick Sync \r\n\
\x20(Never Quick)\r\n\
RRULE:FREQ=WEEKLY\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261016T100500\r\n\
DTEND:20261016T110000\r\n\
SUMMARY:Architecture Review\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261016T110500\r\n\
DTEND:20261016T120000\r\n\
SUMMARY:Quick Sync (Never Quick)\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261016T163000\r\n\
DTEND:20261016T170000\r\n\
SUMMARY:Friday Ambush\\, Urgent\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261016T170000\r\n\
DTEND:20261016T173000\r\n\
SUMMARY:Cancelled Meeting\r\n\
STATUS:CANCELLED\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART;VALUE=DATE:20260704\r\n\
SUMMARY:Company Holiday\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        let dir = tempfile::tempdir().expect("tempdir");
        let ics_path = dir.path().join("work.ics");
        std::fs::write(&ics_path, ics).expect("write ics");

        let cfg = ScanConfig {
            year: 2026,
            ics_paths: vec![ics_path],
            ..ScanConfig::default()
        };

        let stats = collect_calendar_stats(&cfg);
        assert_eq!(stats.ics_files_scanned, 1);
        assert_eq!(stats.total_meetings, 5); // 4 timed + 1 all-day; cancelled skipped
        assert_eq!(stats.recurring_meetings, 1);
        assert_eq!(stats.friday_after_4pm_ambushes, 1); // 2026-10-16 is a Friday!
        assert_eq!(stats.back_to_back_marathons, 1); // 9-10, 10:05-11, 11:05-12
        assert_eq!(
            stats.top_meeting_title.as_deref(),
            Some("Quick Sync (Never Quick)")
        );
        assert_eq!(
            stats.busiest_meeting_day.as_deref(),
            Some("Fri, Oct 16 (4 meetings)")
        );
        assert!((stats.total_meeting_hours - 3.3).abs() < 0.2);
    }

    #[test]
    fn parses_windows_power_events_safely() {
        let sample = "\
Event[0]:
  Log Name: System
  Date: 2026-03-14T03:42:00
  Event ID: 42
Event[1]:
  Log Name: System
  Date: 2026-03-14T08:15:00
  Event ID: 1
Event[2]:
  Log Name: System
  Date: 2026-03-10T12:00:00
  Event ID: 41
Event[3]:
  Log Name: System
  Date: 2026-03-20T12:00:00
  Event ID: 6008
Event[4]:
  Log Name: System
  Date: 2026-03-18T22:10:00
  Event ID: 524
";
        let tel = parse_windows_power_events(sample, 2026);
        assert_eq!(tel.sleep_wake_cycles, 1);
        assert_eq!(tel.unexpected_reboots_or_crashes, 2);
        assert_eq!(tel.low_battery_cliffhangers, 1);
        assert!((tel.longest_uptime_streak_days - 10.0).abs() < 0.1);
        assert_eq!(
            tel.latest_lid_close_time.as_deref(),
            Some("03:42 AM (Mar 14)")
        );
    }

    #[test]
    fn parses_windows_wevtutil_utc_7digit_timestamps_and_modern_standby() {
        // Build UTC timestamps with 7 fractional digits + `Z` from known Local times
        // so this test passes identically in every timezone.
        let local_late_night = Local
            .with_ymd_and_hms(2026, 11, 19, 3, 42, 15)
            .single()
            .expect("valid local datetime");
        let local_evening = Local
            .with_ymd_and_hms(2026, 10, 14, 23, 15, 33)
            .single()
            .expect("valid local datetime");
        let local_morning = Local
            .with_ymd_and_hms(2026, 11, 19, 9, 10, 0)
            .single()
            .expect("valid local datetime");

        let utc_late_str = format!(
            "{}.4120000Z",
            local_late_night
                .with_timezone(&Utc)
                .format("%Y-%m-%dT%H:%M:%S")
        );
        let utc_evening_str = format!(
            "{}.7890000Z",
            local_evening
                .with_timezone(&Utc)
                .format("%Y-%m-%dT%H:%M:%S")
        );
        let utc_morning_str = format!(
            "{}.0001234Z",
            local_morning
                .with_timezone(&Utc)
                .format("%Y-%m-%dT%H:%M:%S")
        );

        let sample = format!(
            "\
Event[0]:
  Log Name: System
  Source: Microsoft-Windows-Kernel-Power
  Date: {utc_evening_str}
  Event ID: 42
Event[1]:
  Log Name: System
  Source: Microsoft-Windows-Kernel-Power
  Date: {utc_late_str}
  Event ID: 506
Event[2]:
  Log Name: System
  Source: Microsoft-Windows-Kernel-Power
  Date: {utc_morning_str}
  Event ID: 507
Event[3]:
  Log Name: System
  Source: Microsoft-Windows-Kernel-General
  Date: {utc_morning_str}
  Event ID: 1
Event[4]:
  Log Name: System
  Source: Microsoft-Windows-Power-Troubleshooter
  Date: {utc_morning_str}
  Event ID: 1
Event[5]:
  Log Name: System
  Source: Microsoft-Windows-Kernel-Power
  Date: 2025-12-30T04:55:00.1234567Z
  Event ID: 42
"
        );

        let tel = parse_windows_power_events(&sample, 2026);
        assert_eq!(tel.sleep_wake_cycles, 2); // 2 sleeps (42 + 506), 2 real wakes (507 + Power-Troubleshooter 1); Kernel-General 1 ignored
                                              // 03:42 AM past midnight strictly beats 11:15 PM, and 2025 event is filtered out.
        assert_eq!(
            tel.latest_lid_close_time.as_deref(),
            Some("03:42 AM (Nov 19)")
        );

        // Verify 05:00..05:59 is also within the night window (22:00..05:59).
        let local_5am = Local
            .with_ymd_and_hms(2026, 6, 1, 5, 25, 0)
            .single()
            .expect("valid local datetime");
        let utc_5am_str = format!(
            "{}.9999999Z",
            local_5am.with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%S")
        );
        let sample_5am = format!(
            "Event[0]:\n  Source: Microsoft-Windows-Kernel-Power\n  Date: {utc_5am_str}\n  Event ID: 42\n"
        );
        let tel_5am = parse_windows_power_events(&sample_5am, 2026);
        assert_eq!(
            tel_5am.latest_lid_close_time.as_deref(),
            Some("05:25 AM (Jun 1)")
        );
    }

    #[test]
    fn deduplicates_rapid_search_amnesia_reloads_and_truncates_long_queries() {
        let long_q = "how to configure rust serde custom deserializer with borrowed lifetime parameters across async traits in production";
        let long_url = format!(
            "https://www.google.com/search?q={}",
            long_q.replace(' ', "+")
        );

        let visits = vec![
            // Session 1: 5 rapid SPA/pagination hits within 4 minutes -> counts as 1 session
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T10:00:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote&start=10",
                "2026-05-01T10:00:05Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote&start=20",
                "2026-05-01T10:00:18Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T10:02:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T10:04:00Z",
            ),
            // Session 2: 3 rapid hits hours later -> counts as 2nd session total
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T15:00:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T15:01:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=acme+health+insurance+quote",
                "2026-05-01T15:02:30Z",
            ),
            // Single burst query (4 reloads in 30s) -> only 1 distinct session, must NOT appear
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=one+off+burst",
                "2026-05-02T11:00:00Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=one+off+burst",
                "2026-05-02T11:00:08Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=one+off+burst",
                "2026-05-02T11:00:19Z",
            ),
            mk_visit(
                "google.com",
                "https://www.google.com/search?q=one+off+burst",
                "2026-05-02T11:00:30Z",
            ),
            // Ultra-long query on 2 separate days -> truncated cleanly <= 72 chars
            mk_visit("google.com", &long_url, "2026-05-03T09:00:00Z"),
            mk_visit("google.com", &long_url, "2026-05-04T09:00:00Z"),
        ];

        let amnesia = compute_repeated_search_amnesia(&visits);
        // The health-insurance query repeats but is sensitive: never shown as a sample.
        assert_eq!(amnesia.len(), 1);
        assert!(amnesia.iter().all(|x| !x.name.contains("insurance")));

        let truncated = amnesia
            .iter()
            .find(|x| x.name.starts_with("how to configure rust serde"))
            .expect("truncated query present");
        assert_eq!(truncated.count, 2);
        assert!(truncated.name.chars().count() <= MAX_DISPLAY_QUERY_CHARS);
        assert!(truncated.name.ends_with("..."));
    }

    #[test]
    fn rabbit_hole_skips_search_engines_and_auth_redirectors() {
        let mut visits = Vec::new();
        // 10 consecutive google.com searches (must be excluded)
        for i in 0..10 {
            visits.push(mk_visit(
                "google.com",
                &format!("https://www.google.com/search?q=test{i}"),
                &format!("2026-06-01T10:{i:02}:00Z"),
            ));
        }
        // Auth & other search engine domains (must all be excluded)
        for (i, dom) in [
            "google.co.in",
            "google.co.uk",
            "accounts.google.com",
            "login.microsoftonline.com",
            "acme.okta.com",
            "tenant.us.auth0.com",
            "bing.com",
            "duckduckgo.com",
            "search.brave.com",
            "kagi.com",
            "yahoo.com",
            "127.0.0.1",
            "newtab",
        ]
        .iter()
        .enumerate()
        {
            for j in 0..4 {
                visits.push(mk_visit(
                    dom,
                    &format!("https://{dom}/p/{j}"),
                    &format!("2026-06-02T{:02}:{:02}:00Z", 10 + i / 2, (i % 2) * 20 + j),
                ));
            }
        }
        // Real deep dive into github.com (6 consecutive pages, with a google.com lookup mid-session)
        for i in 0..3 {
            visits.push(mk_visit(
                "github.com",
                &format!("https://github.com/rust-lang/rust/issues/{i}"),
                &format!("2026-06-05T14:{:02}:00Z", i * 3),
            ));
        }
        visits.push(mk_visit(
            "google.com",
            "https://www.google.com/search?q=rust+rfc",
            "2026-06-05T14:08:00Z",
        ));
        for i in 3..6 {
            visits.push(mk_visit(
                "github.com",
                &format!("https://github.com/rust-lang/rust/issues/{i}"),
                &format!("2026-06-05T14:{:02}:00Z", i * 3 + 2),
            ));
        }

        let (hole, _spirals) = analyze_browser_rabbit_holes(&visits);
        let hole = hole.expect("real rabbit hole found");
        assert_eq!(hole.domain, "github.com");
        assert_eq!(hole.consecutive_pages, 6);
    }

    #[test]
    fn parses_macos_pmset_log_and_panic_reports() {
        let pmset = "\
2026-03-14 02:41:12 -0700 Sleep                 Entering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active Using Batt (Charge:4%) 1234 secs
2026-03-14 02:45:00 -0700 DarkWake              DarkWake from Deep Idle [CDN] : due to EC.RTC/Maintenance Using Batt (Charge:10%) 45 secs
2026-03-14 08:15:33 -0700 Wake                  Wake from Deep Idle [CDNVA] : due to EC.LidOpen/Lid Open Using AC (Charge:85%)
2026-03-15 23:20:00 -0700 Sleep                 Entering Sleep state due to 'Low Power Sleep': Using Batt (Charge:2%)
2026-03-15 14:00:00 -0700 Assertions            PID 123(powerd) Created PreventUserIdleSystemSleep \"Build\"
2026-03-16 09:00:00 -0700 Start                 Previous Shutdown Cause: -128
2025-12-31 04:55:00 -0700 Sleep                 Entering Sleep state due to 'Clamshell Sleep': Using Batt (Charge:3%)
";
        let tel = parse_macos_pmset_log(pmset, 2026);
        assert_eq!(tel.sleep_wake_cycles, 2); // 2 sleeps, 2 wakes (DarkWake + Wake)
        assert_eq!(tel.low_battery_cliffhangers, 2); // Charge:4% + Low Power Sleep (Charge:2%)
        assert_eq!(tel.unexpected_reboots_or_crashes, 1); // Previous Shutdown Cause: -128
        assert_eq!(
            tel.latest_lid_close_time.as_deref(),
            Some("02:41 AM (Mar 14)")
        );

        // Verify DiagnosticReports panic file counting
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("panic-full-2026-04-12-031522.0003.ips"),
            "{}",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Kernel_2026-05-01-142210_MacBook.panic"),
            "panic",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Kernel_2025-11-01-142210_MacBook.panic"),
            "old",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Safari-2026-05-01-142210.ips"),
            "not a panic",
        )
        .unwrap();

        let count = count_macos_panic_reports(&[dir.path().to_path_buf()], 2026);
        assert_eq!(count, 2);
    }

    #[test]
    fn parses_linux_journalctl_and_last_x() {
        let journal = "\
Mar 14 02:41:12 thinkpad systemd[1]: Starting System Suspend...
Mar 14 02:41:12 thinkpad systemd-sleep[4321]: Performing sleep operation 'suspend'...
Mar 14 08:15:30 thinkpad systemd-sleep[4321]: System returned from sleep operation 'suspend'.
Mar 14 08:15:30 thinkpad systemd[1]: Finished System Suspend.
Apr 02 23:30:05 thinkpad systemd[1]: Starting System Hibernate...
Apr 02 23:30:06 thinkpad systemd-sleep[5100]: Entering sleep state 'hibernate'...
Apr 03 07:10:00 thinkpad systemd[1]: Finished System Hibernate.
";
        let jtel = parse_linux_journalctl_sleep(journal, 2026);
        assert_eq!(jtel.sleep_wake_cycles, 2);
        assert_eq!(
            jtel.latest_lid_close_time.as_deref(),
            Some("02:41 AM (Mar 14)")
        );

        let last_out = "\
reboot   system boot  6.8.0-45-generic Fri Mar 14 08:15:22 2026   still running
shutdown system down  6.8.0-45-generic Fri Mar 14 02:41:10 2026 - Fri Mar 14 08:15:22 2026  (05:34)
reboot   system boot  6.8.0-45-generic Mon Mar  2 09:00:00 2026 - Fri Mar 14 02:41:10 2026 (11+17:41)
reboot   system boot  6.8.0-45-generic Sun Feb 15 10:00:00 2026 - crash                     (14+23:00)
shutdown system down  6.8.0-45-generic Sat Feb 14 23:55:00 2026 - Sun Feb 15 10:00:00 2026  (10:05)
reboot   system boot  6.8.0-45-generic Wed Dec 10 09:00:00 2025 - crash                     (25+01:00)
";
        let ltel = parse_linux_last_x(last_out, 2026);
        assert_eq!(ltel.unexpected_reboots_or_crashes, 1); // 2025 crash skipped!
        assert!((ltel.longest_uptime_streak_days - 14.958).abs() < 0.05);
        assert_eq!(
            ltel.latest_lid_close_time.as_deref(),
            Some("02:41 AM (Mar 14)")
        );
    }

    #[test]
    fn amnesia_skips_navigational_self_and_sensitive_queries() {
        let mut visits = vec![
            mk_visit(
                "app.zipnotes.io",
                "https://app.zipnotes.io/",
                "2026-02-01T09:00:00Z",
            ),
            mk_visit("github.com", "https://github.com/", "2026-02-01T09:00:00Z"),
        ];
        for day in 1..=4 {
            let ts = format!("2026-03-{day:02}T10:00:00Z");
            for q in [
                "zipnotes",
                "zipnotes+login",
                "github+sign+in",
                "foo.com",
                "weave-router",
                "best+bank+for+savings",
                "my+salary+hike",
                "git+undo+last+commit",
                "zz9testuser+vats",
            ] {
                visits.push(mk_visit(
                    "google.com",
                    &format!("https://www.google.com/search?q={q}"),
                    &ts,
                ));
            }
        }
        let mut ctx = AmnesiaContext::build(&visits, &ScanConfig::default());
        ctx.add_own_name("weave-router");
        ctx.self_names = vec!["zz9testuser".to_string()];

        let amnesia = compute_repeated_search_amnesia_with(&visits, &ctx);
        let names: Vec<&str> = amnesia.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["git undo last commit"]);
        assert_eq!(amnesia[0].count, 4);

        assert!(looks_like_url("docs.rs"));
        assert!(!looks_like_url("what is 3.5 percent"));
        assert_eq!(registrable_label("app.zipnotes.io"), Some("zipnotes"));
        assert_eq!(registrable_label("news.bbc.co.uk"), Some("bbc"));
        assert_eq!(registrable_label("127.0.0.1"), None);
    }

    #[test]
    fn windows_crashes_merge_and_uptime_uses_boot_gaps() {
        let sample = "\
Event[0]:
  Source: Microsoft-Windows-Kernel-Power
  Date: 2026-03-10T12:00:00.0000000Z
  Event ID: 41
Event[1]:
  Source: EventLog
  Date: 2026-03-10T12:00:16.0000000Z
  Event ID: 6008
Event[2]:
  Source: Microsoft-Windows-Kernel-General
  Date: 2026-03-10T11:59:50.0000000Z
  Event ID: 12
Event[3]:
  Source: Microsoft-Windows-Kernel-General
  Date: 2026-03-14T11:59:50.0000000Z
  Event ID: 12
Event[4]:
  Source: Microsoft-Windows-Kernel-General
  Date: 2026-03-15T11:59:50.0000000Z
  Event ID: 12
";
        let tel = parse_windows_power_events(sample, 2026);
        assert_eq!(tel.unexpected_reboots_or_crashes, 1);
        assert!((tel.longest_uptime_streak_days - 4.0).abs() < 0.01);
    }

    #[test]
    fn battery_xml_counts_only_real_cliffhangers() {
        let ev = |id: u32, ts: &str, data: &str| {
            format!(
                "<Event xmlns='x'><System><Provider Name='Microsoft-Windows-Kernel-Power'/><EventID>{id}</EventID><TimeCreated SystemTime='{ts}'/></System><EventData>{data}</EventData></Event>"
            )
        };
        let plug = |ac: &str, rem: u32| {
            format!(
                "<Data Name='AcOnline'>{ac}</Data><Data Name='RemainingCapacity'>{rem}</Data><Data Name='FullChargeCapacity'>90000</Data>"
            )
        };
        let xml = [
            ev(105, "2026-04-01T10:00:00.0000000Z", &plug("true", 80000)), // normal plug-in
            ev(105, "2026-04-02T10:00:00.0000000Z", &plug("false", 2000)), // unplug at low
            ev(105, "2026-04-03T10:00:00.0000000Z", &plug("true", 2700)),  // 3%: cliffhanger
            ev(524, "2026-04-03T10:05:00.0000000Z", ""),                   // same episode
            ev(524, "2026-05-03T10:05:00.0000000Z", ""),                   // new episode
            ev(524, "2025-05-03T10:05:00.0000000Z", ""),                   // other year
        ]
        .join("\n");
        assert_eq!(parse_windows_battery_xml(&xml, 2026), 2);
    }

    #[test]
    fn torture_roasts_use_real_plurals_and_skip_zero_facts() {
        let mut act = TortureAndCalendarAct {
            cpu_brand: "Test CPU".to_string(),
            total_ram_gb: 16.0,
            unexpected_reboots_or_crashes: 1,
            longest_uptime_streak_days: 0.4,
            ..Default::default()
        };
        let line = build_torture_roast(&act);
        assert!(line.contains("1 unexpected crash."), "{line}");
        assert!(!line.contains("(s)"));
        assert!(!line.contains("days without"));

        act.repeated_search_amnesia = vec![NamedCount {
            name: "git undo last commit".to_string(),
            count: 3,
        }];
        let line = build_torture_roast(&act);
        assert!(line.contains("3 separate times this year."), "{line}");
        assert!(!line.contains("awake"));
    }

    #[test]
    fn calendar_stops_when_out_of_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20260105T100000\nSUMMARY:x\nEND:VEVENT\nEND:VCALENDAR\n";
        std::fs::write(dir.path().join("a.ics"), ics).unwrap();
        let cfg = ScanConfig {
            ics_paths: vec![dir.path().join("a.ics")],
            deadline: Some(Instant::now()),
            ..ScanConfig::default()
        };
        let stats = collect_calendar_stats(&cfg);
        assert_eq!(stats.ics_files_scanned, 0);
        assert!(stats.notes.iter().any(|n| n.starts_with("time budget hit")));
        assert!(command_budget_ms(&cfg, 5_000).is_none());
        let quick = ScanConfig {
            quick: true,
            ..ScanConfig::default()
        };
        assert_eq!(command_budget_ms(&quick, 8_000), Some(2_500));
    }

    /// Real-machine timing probe: `cargo test --lib quick_mode_browser_laptop_torture -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn quick_mode_browser_laptop_torture_meets_deadline() {
        let start = Instant::now();
        let cfg = ScanConfig {
            quick: true,
            deadline: Some(Instant::now() + Duration::from_secs(8)),
            dev_roots: vec![PathBuf::from("E:/dev"), PathBuf::from("D:/dev/projects")],
            ..ScanConfig::default()
        };
        let dump = crate::collectors::browser_db::collect_browser_dump(&cfg);
        let dump_ms = start.elapsed().as_millis();
        let (laptop, torture) = std::thread::scope(|s| {
            let h1 = s.spawn(|| crate::collectors::laptop::collect_laptop_act(&cfg, &dump));
            let h4 = s.spawn(|| collect_torture_and_calendar_act(&cfg, &dump));
            (h1.join().unwrap(), h4.join().unwrap())
        });
        let total = start.elapsed();
        println!(
            "quick: dump {dump_ms}ms, total {}ms, visits {}, laptop notes {}, torture notes {}, lid {}",
            total.as_millis(),
            dump.visits.len(),
            laptop.notes.len(),
            torture.notes.len(),
            torture.latest_lid_close_time.is_some()
        );
        assert!(total < Duration::from_secs(8));
    }
}
