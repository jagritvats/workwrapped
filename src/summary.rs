use std::fmt::Write;

use crate::archetype::finalize_report;
use crate::model::WrappedReport;
use crate::text::{group, plural};

struct Palette {
    reset: &'static str,
    bold: &'static str,
    dim: &'static str,
    italic: &'static str,
    white: &'static str,
    lime: &'static str,
    green: &'static str,
    magenta: &'static str,
    amber: &'static str,
    red: &'static str,
    cyan: &'static str,
    gold: &'static str,
}

impl Palette {
    fn new(no_color: bool) -> Self {
        if no_color {
            Self {
                reset: "",
                bold: "",
                dim: "",
                italic: "",
                white: "",
                lime: "",
                green: "",
                magenta: "",
                amber: "",
                red: "",
                cyan: "",
                gold: "",
            }
        } else {
            Self {
                reset: "\x1b[0m",
                bold: "\x1b[1m",
                dim: "\x1b[2m",
                italic: "\x1b[3m",
                white: "\x1b[97m",
                lime: "\x1b[92m",
                green: "\x1b[32m",
                magenta: "\x1b[95m",
                amber: "\x1b[33m",
                red: "\x1b[91m",
                cyan: "\x1b[96m",
                gold: "\x1b[93m",
            }
        }
    }
}

fn format_compact(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

fn format_usd(amount: f64) -> String {
    if amount >= 100.0 {
        format!("${}", group(amount.round() as u64))
    } else {
        format!("${:.2}", amount)
    }
}

fn format_hour(hour: u8) -> String {
    let hr = hour % 24;
    let suffix = if hr >= 12 { "PM" } else { "AM" };
    let h12 = if hr.is_multiple_of(12) { 12 } else { hr % 12 };
    format!("{}:00 {}", h12, suffix)
}

fn render_bar(pct: f64, width: usize) -> String {
    let clamped = pct.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width - filled;
    let mut s = String::with_capacity(width * 3);
    for _ in 0..filled {
        s.push('█');
    }
    for _ in 0..empty {
        s.push('░');
    }
    s
}

/// One block glyph per value, scaled to `max`.
fn sparkline(values: &[f64], max: f64) -> String {
    const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    values
        .iter()
        .map(|v| {
            if max <= 0.0 {
                LEVELS[0]
            } else {
                let idx = ((v / max).clamp(0.0, 1.0) * 7.0).round() as usize;
                LEVELS[idx.min(7)]
            }
        })
        .collect()
}

/// Greedy word wrap on char counts.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let needed = if cur.is_empty() { 0 } else { 1 } + word.chars().count();
        if !cur.is_empty() && cur.chars().count() + needed > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn write_section_header(out: &mut String, color: &str, p: &Palette, title: &str) {
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{}{}━━ {} ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━{}",
        p.bold, color, title, p.reset
    );
}

/// Print `parts` joined by " | " on one indented line; prints nothing if empty.
fn write_parts(out: &mut String, parts: &[String]) {
    if !parts.is_empty() {
        let _ = writeln!(out, "  {}", parts.join("  |  "));
    }
}

fn write_none(out: &mut String, p: &Palette, msg: &str) {
    let _ = writeln!(out, "  {}{}{}", p.dim, msg, p.reset);
}

/// Render a scannable, ctxdu-inspired ANSI terminal summary: the cover hook first,
/// then all 4 Acts (weak/empty stats hidden) and the Finale + share caption.
/// When `no_color` is true, zero ANSI escape sequences (`\x1b`) are emitted.
pub fn render_summary(report: &WrappedReport, no_color: bool) -> String {
    strip_untrusted_controls(&render_summary_raw(report, no_color))
}

/// Scanned text (stash messages, repo names, titles) can carry terminal escapes such as
/// OSC 52 (clipboard write) or OSC 8 (hyperlinks). Keep only our own SGR colour codes
/// (`ESC [ digits/; m`), newlines and tabs; drop every other C0/C1 control character.
pub fn strip_untrusted_controls(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\x1b' {
            let mut j = i + 1;
            if chars.get(j) == Some(&'[') {
                j += 1;
                while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == ';') {
                    j += 1;
                }
                if chars.get(j) == Some(&'m') {
                    out.extend(&chars[i..=j]);
                    i = j + 1;
                    continue;
                }
            }
            i += 1; // drop the lone ESC; what follows prints as inert text
            continue;
        }
        let code = c as u32;
        let control = (code < 0x20 && c != '\n' && c != '\t') || (0x7f..=0x9f).contains(&code);
        if !control {
            out.push(c);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod control_tests {
    use super::strip_untrusted_controls;

    #[test]
    fn keeps_colour_drops_osc_and_c1() {
        let s =
            "\x1b[1;32mok\x1b[0m \x1b]52;c;ZXZpbA==\x07x \x1b]8;;https://e.x\x1b\\l\u{9b}2J\r\n";
        let t = strip_untrusted_controls(s);
        assert!(t.starts_with("\x1b[1;32mok\x1b[0m "));
        assert!(!t.contains('\x07') && !t.contains('\u{9b}') && !t.contains('\r'));
        assert_eq!(t.matches('\x1b').count(), 2);
        assert!(t.ends_with('\n'));
    }
}

fn render_summary_raw(report: &WrappedReport, no_color: bool) -> String {
    // Reports that skipped `finalize_report` still get hooks/tiers/caption.
    let finalized;
    let report = if report.finale.hook.is_empty() && report.finale.hooks.is_empty() {
        let mut r = report.clone();
        finalize_report(&mut r, None);
        finalized = r;
        &finalized
    } else {
        report
    };

    let p = Palette::new(no_color);
    let mut out = String::with_capacity(6144);

    write_header(&mut out, &p, report);
    write_cover_hook(&mut out, &p, report);
    write_act1(&mut out, &p, report);
    write_act2(&mut out, &p, report);
    write_act3(&mut out, &p, report);
    write_act4(&mut out, &p, report);
    write_finale(&mut out, &p, report);
    write_share(&mut out, &p, report);
    if let Some(nudge) = board_nudge(report) {
        let _ = writeln!(out, "\n  {}{}{}{}", p.bold, p.gold, nudge, p.reset);
    }

    out
}

/// Closing nudge towards the leaderboard. Fixed text: no URL, nothing from the report.
pub const BOARD_NUDGE: &str = "→ Put it on the board: open the deck → 🏆 on the last slide";

/// The board nudge, only for reports whose deck can post (a leaderboard is configured and it is
/// not a demo; demo decks don't post).
pub fn board_nudge(report: &WrappedReport) -> Option<&'static str> {
    (!report.is_demo && !report.links.leaderboard_url.trim().is_empty()).then_some(BOARD_NUDGE)
}

fn write_header(out: &mut String, p: &Palette, report: &WrappedReport) {
    let mut flags = Vec::new();
    if report.is_demo {
        flags.push("DEMO");
    }
    if report.redacted {
        flags.push("REDACTED");
    }
    if report.quick_mode {
        flags.push("QUICK");
    }
    let badge_str = if flags.is_empty() {
        String::new()
    } else {
        format!("  [{}]", flags.join(" | "))
    };

    let _ = writeln!(
        out,
        "{}{}┏━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━{}",
        p.bold, p.gold, p.reset
    );
    let _ = writeln!(
        out,
        "{}{}┃  WORKWRAPPED {}  •  100% LOCAL YEAR IN REVIEW{}{}",
        p.bold, p.white, report.year, badge_str, p.reset
    );
    let _ = writeln!(
        out,
        "{}┃  Host: {} ({})  •  v{}{}",
        p.dim, report.host_name, report.host_os, report.version, p.reset
    );
    let _ = writeln!(
        out,
        "{}┃  Scanned in {}{}{}ms  {}({}Act I {}ms | Act II {}ms | Act III {}ms | Act IV {}ms{}){}",
        p.dim,
        p.bold,
        group(report.scan_duration_ms),
        p.reset,
        p.dim,
        p.reset,
        group(report.act_timings_ms.laptop_ms),
        group(report.act_timings_ms.agents_ms),
        group(report.act_timings_ms.graveyard_ms),
        group(report.act_timings_ms.torture_ms),
        p.dim,
        p.reset
    );
    let _ = writeln!(
        out,
        "{}{}┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━{}",
        p.bold, p.gold, p.reset
    );

    if report.quick_mode {
        let _ = writeln!(
            out,
            "  {}⚡ quick scan, {:.1}s — run `workwrapped scan` for the full deep dive{}",
            p.amber,
            report.scan_duration_ms as f64 / 1000.0,
            p.reset
        );
    }
    if !report.partial_acts.is_empty() {
        let _ = writeln!(
            out,
            "  {}⏱  partial results (hit the time limit): {}{}",
            p.dim,
            report.partial_acts.join(", "),
            p.reset
        );
    }
    if report.act2_agents.sampled {
        let _ = writeln!(
            out,
            "  {}🎲 agent sessions were sampled across the year; totals are extrapolated estimates{}",
            p.dim, p.reset
        );
    }
}

fn write_cover_hook(out: &mut String, p: &Palette, report: &WrappedReport) {
    let hook = report.finale.hook.trim();
    if hook.is_empty() {
        return;
    }
    let rule = "━".repeat(64);
    let _ = writeln!(out);
    let _ = writeln!(out, "  {}{}{}{}", p.bold, p.magenta, rule, p.reset);
    for line in wrap(&hook.to_uppercase(), 58) {
        let _ = writeln!(out, "  {}{}┃  {}{}", p.bold, p.white, line, p.reset);
    }
    let _ = writeln!(out, "  {}{}{}{}", p.bold, p.magenta, rule, p.reset);

    // A few more screenshot-safe one-big-number beats; skip the beat the cover already used
    // (auto-picked covers come from the top non-sensitive hook).
    let mut safe = report
        .finale
        .hooks
        .iter()
        .filter(|h| !h.sensitive)
        .peekable();
    if let Some(first) = safe.peek() {
        if hook.contains(first.value.as_str()) {
            safe.next();
        }
    }
    let highlights: Vec<_> = safe.take(4).collect();
    if !highlights.is_empty() {
        let _ = writeln!(out, "  {}Also this year:{}", p.bold, p.reset);
        for h in highlights {
            let _ = writeln!(
                out,
                "    {}{}{}{} {}  {}{}{}",
                p.bold, p.gold, h.value, p.reset, h.punchline, p.dim, h.comparison, p.reset
            );
        }
    }
}

fn write_act1(out: &mut String, p: &Palette, report: &WrappedReport) {
    write_section_header(out, p.lime, p, "ACT I — WORK LAPTOP EXPOSED");
    let a1 = &report.act1_laptop;
    if !a1.available {
        write_none(out, p, "No local browser/Downloads artifacts scanned.");
        return;
    }
    if a1.total_visits == 0 && a1.downloads_total_files == 0 && a1.bookmarks_added_in_year == 0 {
        write_none(
            out,
            p,
            "No browser history or downloads found for this year.",
        );
        return;
    }

    let mut parts = Vec::new();
    if !a1.browsers_scanned.is_empty() {
        parts.push(format!(
            "Browsers: {}{}{}",
            p.white,
            a1.browsers_scanned.join(", "),
            p.reset
        ));
    }
    if a1.total_visits > 0 {
        parts.push(format!(
            "Visits: {}{}{} across {}",
            p.bold,
            group(a1.total_visits),
            p.reset,
            plural(a1.unique_domains, "domain", "domains")
        ));
        parts.push(format!(
            "Peak: {}{}{}",
            p.lime,
            format_hour(a1.peak_hour),
            p.reset
        ));
    }
    write_parts(out, &parts);

    let mut parts = Vec::new();
    if a1.work_hour_job_hunting_visits > 0 {
        parts.push(format!(
            "9-5 Job Hunting: {}{}{}",
            p.lime,
            plural(a1.work_hour_job_hunting_visits, "visit", "visits"),
            p.reset
        ));
    }
    if a1.work_hour_shopping_visits > 0 {
        parts.push(format!(
            "Work-Hour Shopping: {}{}{}",
            p.amber,
            plural(a1.work_hour_shopping_visits, "visit", "visits"),
            p.reset
        ));
    }
    if a1.late_night_visits > 0 {
        parts.push(format!(
            "Late-Night: {}{}{}",
            p.cyan,
            plural(a1.late_night_visits, "visit", "visits"),
            p.reset
        ));
    }
    write_parts(out, &parts);

    let mut parts = Vec::new();
    if a1.bookmarks_never_opened > 0 {
        parts.push(format!(
            "Unread Bookmarks: {}{}{} / {}",
            p.bold,
            group(a1.bookmarks_never_opened),
            p.reset,
            group(a1.bookmarks_added_in_year.max(a1.bookmarks_never_opened))
        ));
    }
    if a1.screenshot_count > 0 {
        parts.push(format!(
            "Screenshots: {}{}{} ({})",
            p.bold,
            group(a1.screenshot_count),
            p.reset,
            format_bytes(a1.screenshot_bytes)
        ));
    }
    if a1.downloads_total_files > 0 {
        parts.push(format!(
            "Downloads: {} ({})",
            plural(a1.downloads_total_files, "file", "files"),
            format_bytes(a1.downloads_total_bytes)
        ));
    }
    write_parts(out, &parts);

    if !a1.top_domains.is_empty() {
        let tops: Vec<String> = a1
            .top_domains
            .iter()
            .take(4)
            .map(|d| format!("{} ({})", d.name, group(d.count)))
            .collect();
        let _ = writeln!(
            out,
            "  Top Domains: {}{}{}",
            p.dim,
            tops.join("  •  "),
            p.reset
        );
    }
    if !a1.final_v2_shame_files.is_empty() {
        let shame: Vec<String> = a1
            .final_v2_shame_files
            .iter()
            .take(3)
            .map(|f| format!("{} (x{})", f.name, f.copies_or_version))
            .collect();
        let _ = writeln!(
            out,
            "  FINAL_v2 Hall of Shame: {}{}{}",
            p.amber,
            shame.join("  •  "),
            p.reset
        );
    }
    if !a1.roast_line.is_empty() {
        let _ = writeln!(out, "  {}\"{}\"{}", p.italic, a1.roast_line, p.reset);
    }
}

fn write_act2(out: &mut String, p: &Palette, report: &WrappedReport) {
    write_section_header(out, p.magenta, p, "ACT II — AGENT THERAPY");
    let a2 = &report.act2_agents;
    if !a2.available {
        write_none(out, p, "No local coding agent logs found.");
        return;
    }
    if a2.total_user_prompts == 0 && a2.sessions_scanned == 0 {
        write_none(out, p, "Coding agents found, but no prompts this year.");
        return;
    }

    let mut parts = Vec::new();
    if !a2.agents_detected.is_empty() {
        parts.push(format!(
            "Agents: {}{}{}",
            p.white,
            a2.agents_detected.join(", "),
            p.reset
        ));
    }
    if a2.sessions_scanned > 0 {
        parts.push(format!(
            "Sessions: {}{}{}",
            p.bold,
            group(a2.sessions_scanned),
            p.reset
        ));
    }
    if a2.total_user_prompts > 0 {
        parts.push(format!(
            "Prompts: {}{}{}",
            p.bold,
            group(a2.total_user_prompts),
            p.reset
        ));
    }
    if a2.total_tokens_reported > 0 {
        let spend = if a2.estimated_spend_usd >= 0.01 {
            format!(" (≈{} est.)", format_usd(a2.estimated_spend_usd))
        } else {
            String::new()
        };
        parts.push(format!(
            "Tokens: {}{}",
            format_compact(a2.total_tokens_reported),
            spend
        ));
    }
    write_parts(out, &parts);

    // Q1 -> Q4 Politeness Decay Unicode Block Bar Chart
    if a2.politeness_by_quarter.iter().any(|q| q.prompts > 0) {
        let _ = writeln!(
            out,
            "  {}Politeness Decay (Q1 -> Q4):{}  [{}Polite{} vs {}Rage{}]",
            p.bold, p.reset, p.green, p.reset, p.red, p.reset
        );
        for q in a2.politeness_by_quarter.iter().take(4) {
            let _ = writeln!(
                out,
                "    {:<3} {}{}{} {:>4.0}%  |  {}{}{} {:>4.0}%  {}({}){}",
                q.quarter,
                p.green,
                render_bar(q.polite_rate_pct, 12),
                p.reset,
                q.polite_rate_pct,
                p.red,
                render_bar(q.rage_rate_pct, 12),
                p.reset,
                q.rage_rate_pct,
                p.dim,
                plural(q.prompts, "prompt", "prompts"),
                p.reset
            );
        }
    }
    let months: Vec<_> = a2
        .politeness_by_month
        .iter()
        .filter(|m| m.prompts > 0)
        .collect();
    if months.len() >= 3 {
        let polite: Vec<f64> = months.iter().map(|m| m.polite_rate_pct).collect();
        let rage: Vec<f64> = months.iter().map(|m| m.rage_rate_pct).collect();
        let max = polite
            .iter()
            .chain(rage.iter())
            .cloned()
            .fold(0.0_f64, f64::max);
        let first = months.first().map(|m| m.month.as_str()).unwrap_or("");
        let last = months.last().map(|m| m.month.as_str()).unwrap_or("");
        let _ = writeln!(
            out,
            "  By month ({first}→{last}):  {}{}{} polite   {}{}{} rage",
            p.green,
            sparkline(&polite, max),
            p.reset,
            p.red,
            sparkline(&rage, max),
            p.reset
        );
    }

    let mut parts = Vec::new();
    if let Some(ref died) = a2.month_politeness_died {
        parts.push(format!("Politeness Died: {}{}{}", p.red, died, p.reset));
    }
    if a2.all_caps_prompts > 0 {
        parts.push(format!(
            "ALL CAPS: {}{}{}",
            p.red,
            group(a2.all_caps_prompts),
            p.reset
        ));
    }
    if a2.human_prompt_chars > 0 && a2.agent_output_chars > 0 {
        let ratio = a2.agent_output_chars as f64 / a2.human_prompt_chars as f64;
        parts.push(format!(
            "Human:Agent Ratio: {}1:{:.1}{}",
            p.magenta, ratio, p.reset
        ));
    }
    write_parts(out, &parts);

    let mut parts = Vec::new();
    if a2.sycophancy_count > 0 {
        let phrase = if a2.top_apology_phrase.is_empty() {
            "You're absolutely right!"
        } else {
            a2.top_apology_phrase.as_str()
        };
        parts.push(format!(
            "Sycophancy: {}{}x{} \"{}\"",
            p.magenta,
            group(a2.sycophancy_count),
            p.reset,
            phrase
        ));
    }
    if !a2.zombie_mcp_servers.is_empty() {
        parts.push(format!(
            "Zombie MCP Tax: {}{}{} ({} tok / {})",
            p.amber,
            plural(a2.zombie_mcp_servers.len() as u64, "server", "servers"),
            p.reset,
            format_compact(a2.zombie_mcp_estimated_tokens),
            format_usd(a2.zombie_mcp_estimated_usd)
        ));
    }
    write_parts(out, &parts);

    if let Some(ref lp) = a2.longest_retry_loop {
        let _ = writeln!(
            out,
            "  Longest Retry Loop: {}{}x{} `{}` ({} / {})",
            p.red, lp.streak, p.reset, lp.command_or_tool, lp.agent, lp.session_label
        );
    }
    if !a2.most_fought_over_files.is_empty() {
        let files: Vec<String> = a2
            .most_fought_over_files
            .iter()
            .take(3)
            .map(|f| format!("{} ({})", f.name, plural(f.count, "edit", "edits")))
            .collect();
        let _ = writeln!(
            out,
            "  Most Fought-Over Files: {}{}{}",
            p.dim,
            files.join("  •  "),
            p.reset
        );
    }
    if !a2.roast_line.is_empty() {
        let _ = writeln!(out, "  {}\"{}\"{}", p.italic, a2.roast_line, p.reset);
    }
}

fn write_act3(out: &mut String, p: &Palette, report: &WrappedReport) {
    write_section_header(out, p.amber, p, "ACT III — DEV GRAVEYARD");
    let a3 = &report.act3_graveyard;
    if !a3.available {
        write_none(
            out,
            p,
            "No local git repositories or shell histories scanned.",
        );
        return;
    }
    if a3.repos_scanned == 0 && a3.total_shell_commands == 0 {
        write_none(out, p, "No git repositories or shell history found.");
        return;
    }

    let mut parts = Vec::new();
    if a3.repos_scanned > 0 {
        parts.push(format!(
            "Repos Scanned: {}{}{}",
            p.bold,
            group(a3.repos_scanned),
            p.reset
        ));
        parts.push(format!(
            "{} Commits: {}{}{}",
            report.year,
            p.bold,
            group(a3.total_commits_in_year),
            p.reset
        ));
    }
    if a3.weekend_startups_abandoned > 0 {
        parts.push(format!(
            "Abandoned Startups: {}{}{}",
            p.amber,
            group(a3.weekend_startups_abandoned),
            p.reset
        ));
    }
    write_parts(out, &parts);

    if a3.agent_authored_commits > 0 {
        let pct = if a3.total_commits_in_year > 0 {
            a3.agent_authored_commits as f64 / a3.total_commits_in_year as f64 * 100.0
        } else {
            0.0
        };
        let signers: Vec<String> = a3
            .agent_commit_signers
            .iter()
            .take(4)
            .map(|s| format!("{} {}", s.name, group(s.count)))
            .collect();
        let signers = if signers.is_empty() {
            String::new()
        } else {
            format!("  {}({}){}", p.dim, signers.join(" • "), p.reset)
        };
        let _ = writeln!(
            out,
            "  Co-written with agents: {}{}{} ({:.0}% of your year){}",
            p.green,
            plural(a3.agent_authored_commits, "commit", "commits"),
            p.reset,
            pct,
            signers
        );
    }
    if !a3.abandoned_repo_names.is_empty() {
        let names: Vec<&str> = a3
            .abandoned_repo_names
            .iter()
            .take(4)
            .map(|s| s.as_str())
            .collect();
        let _ = writeln!(
            out,
            "  Tombstones: {}{}{}",
            p.dim,
            names.join(", "),
            p.reset
        );
    }
    if let Some(ref stash) = a3.oldest_stash {
        let _ = writeln!(
            out,
            "  Oldest Stash Fossil: {}{} ({}d old, {}){} — \"{}\"  ({} in total)",
            p.amber,
            stash.repo_name,
            stash.age_days,
            stash.date_str,
            p.reset,
            stash.message,
            plural(a3.total_stashes, "stash", "stashes")
        );
    }

    let mut parts = Vec::new();
    if a3.low_effort_commits > 0 {
        parts.push(format!("{} low-effort", group(a3.low_effort_commits)));
    }
    if a3.late_night_commits > 0 {
        parts.push(format!("{} after midnight", group(a3.late_night_commits)));
    }
    if a3.swear_commits > 0 {
        parts.push(format!(
            "{}{}{} swear",
            p.red,
            group(a3.swear_commits),
            p.reset
        ));
    }
    if a3.revert_commits > 0 {
        parts.push(plural(a3.revert_commits, "revert", "reverts"));
    }
    if !parts.is_empty() {
        let _ = writeln!(out, "  Commit Madness: {}", parts.join("  |  "));
    }

    let mut parts = Vec::new();
    if a3.force_push_count > 0 {
        parts.push(format!(
            "{}{} --force{}",
            p.red,
            group(a3.force_push_count),
            p.reset
        ));
    }
    if a3.rm_rf_count > 0 {
        parts.push(format!(
            "{}{} rm -rf{}",
            p.red,
            group(a3.rm_rf_count),
            p.reset
        ));
    }
    if a3.kill_9_count > 0 {
        parts.push(format!("{} kill -9", group(a3.kill_9_count)));
    }
    let danger = if parts.is_empty() {
        Vec::new()
    } else {
        vec![format!("Shell Danger: {}", parts.join("  |  "))]
    };
    let mut parts = danger;
    if a3.dead_artifact_bytes > 0 {
        parts.push(format!(
            "Dead Artifacts: {}{}{}",
            p.amber,
            format_bytes(a3.dead_artifact_bytes),
            p.reset
        ));
    }
    write_parts(out, &parts);

    if !a3.typo_hall_of_fame.is_empty() {
        let typos: Vec<String> = a3
            .typo_hall_of_fame
            .iter()
            .take(4)
            .map(|t| format!("{} (x{})", t.name, group(t.count)))
            .collect();
        let _ = writeln!(
            out,
            "  Typo Hall of Fame: {}{}{}",
            p.dim,
            typos.join("  •  "),
            p.reset
        );
    }
    if !a3.roast_line.is_empty() {
        let _ = writeln!(out, "  {}\"{}\"{}", p.italic, a3.roast_line, p.reset);
    }
}

fn write_act4(out: &mut String, p: &Palette, report: &WrappedReport) {
    write_section_header(out, p.cyan, p, "ACT IV — HARDWARE TORTURE & MEETINGS");
    let a4 = &report.act4_torture;
    if !a4.available {
        write_none(out, p, "Hardware telemetry / calendar data not available.");
        return;
    }

    let mut parts = Vec::new();
    if !a4.cpu_brand.is_empty() {
        let ram = if a4.total_ram_gb > 0.0 {
            format!(" ({:.0} GB RAM)", a4.total_ram_gb)
        } else {
            String::new()
        };
        parts.push(format!(
            "Silicon: {}{}{}{}",
            p.white, a4.cpu_brand, p.reset, ram
        ));
    }
    if a4.longest_uptime_streak_days > 0.0 {
        let now = if a4.current_uptime_hours > 0.0 {
            format!(" (now {:.1}h)", a4.current_uptime_hours)
        } else {
            String::new()
        };
        parts.push(format!(
            "Max Uptime Streak: {}{:.1}d{}{}",
            p.cyan, a4.longest_uptime_streak_days, p.reset, now
        ));
    }
    write_parts(out, &parts);

    let mut parts = Vec::new();
    if let Some(ref lid) = a4.latest_lid_close_time {
        parts.push(format!("Latest Lid Close: {}{}{}", p.cyan, lid, p.reset));
    }
    if a4.total_sleep_wake_cycles > 0 {
        parts.push(format!("Sleep/Wake: {}", group(a4.total_sleep_wake_cycles)));
    }
    if a4.unexpected_reboots_or_crashes > 0 {
        parts.push(format!(
            "Crashes: {}{}{}",
            p.red,
            group(a4.unexpected_reboots_or_crashes),
            p.reset
        ));
    }
    if a4.low_battery_cliffhangers > 0 {
        parts.push(format!(
            "Battery Cliffhangers: {}",
            group(a4.low_battery_cliffhangers)
        ));
    }
    write_parts(out, &parts);

    if !a4.repeated_search_amnesia.is_empty() {
        let am: Vec<String> = a4
            .repeated_search_amnesia
            .iter()
            .take(3)
            .map(|q| format!("\"{}\" (x{})", q.name, group(q.count)))
            .collect();
        let _ = writeln!(
            out,
            "  Search Amnesia: {}{}{}",
            p.dim,
            am.join("  •  "),
            p.reset
        );
    }
    if let Some(ref hole) = a4.longest_rabbit_hole {
        let _ = writeln!(
            out,
            "  Longest Rabbit Hole: {}{}{} — {} ({})",
            p.cyan,
            hole.domain,
            p.reset,
            plural(
                hole.consecutive_pages,
                "consecutive page",
                "consecutive pages"
            ),
            hole.date_label
        );
    }
    if a4.total_meetings > 0 {
        let mut parts = vec![format!(
            "Meetings (.ics): {}{:.1}h{} ({})",
            p.cyan,
            a4.total_meeting_hours,
            p.reset,
            plural(a4.total_meetings, "invite", "invites")
        )];
        if a4.friday_after_4pm_ambushes > 0 {
            parts.push(format!(
                "Fri 4PM+ Ambushes: {}{}{}",
                p.red,
                group(a4.friday_after_4pm_ambushes),
                p.reset
            ));
        }
        if a4.back_to_back_marathons > 0 {
            parts.push(format!(
                "Back-to-Back: {}",
                group(a4.back_to_back_marathons)
            ));
        }
        write_parts(out, &parts);
        if let Some(ref top_m) = a4.top_meeting_title {
            let _ = writeln!(
                out,
                "  Top Recurring Invite: {}{}{}",
                p.white, top_m, p.reset
            );
        }
    }
    if !a4.roast_line.is_empty() {
        let _ = writeln!(out, "  {}\"{}\"{}", p.italic, a4.roast_line, p.reset);
    }
}

fn write_finale(out: &mut String, p: &Palette, report: &WrappedReport) {
    write_section_header(
        out,
        p.gold,
        p,
        &format!("FINALE — YOUR {} ARCHETYPE", report.year),
    );
    let f = &report.finale;
    let emoji = if f.archetype_emoji.is_empty() {
        String::new()
    } else {
        format!("{} ", f.archetype_emoji)
    };
    let _ = writeln!(
        out,
        "  {}{}{}{}{}  —  {}",
        emoji, p.bold, p.gold, f.archetype_title, p.reset, f.archetype_subtitle
    );
    if !f.archetype_tagline.is_empty() {
        let _ = writeln!(out, "  {}{}{}", p.dim, f.archetype_tagline, p.reset);
    }

    if f.archetype_mix.len() >= 2 {
        let _ = writeln!(out, "  {}Archetype mix:{}", p.bold, p.reset);
        for m in f.archetype_mix.iter().take(3) {
            let _ = writeln!(
                out,
                "    {} {}{}{} {:>5.1}%  {}",
                m.emoji,
                p.magenta,
                render_bar(m.pct, 20),
                p.reset,
                m.pct,
                m.title
            );
        }
    }

    let _ = writeln!(
        out,
        "  Chaos Score    {}{}{} {:>3}/100",
        p.red,
        render_bar(f.chaos_score as f64, 20),
        p.reset,
        f.chaos_score
    );
    let _ = writeln!(
        out,
        "  Caffeine Index {}{}{} {:>3}/100",
        p.gold,
        render_bar(f.caffeine_index as f64, 20),
        p.reset,
        f.caffeine_index
    );

    if !f.tiers.is_empty() {
        let _ = writeln!(out, "  {}Tiers:{}", p.bold, p.reset);
        for chunk in f.tiers.chunks(3) {
            let row: Vec<String> = chunk
                .iter()
                .map(|t| format!("{} {}: {}{}{}", t.emoji, t.metric, p.white, t.tier, p.reset))
                .collect();
            let _ = writeln!(out, "    {}", row.join("   •   "));
        }
    }

    if !f.badges.is_empty() {
        let _ = writeln!(out, "  {}Badges Earned:{}", p.bold, p.reset);
        for b in &f.badges {
            let _ = writeln!(
                out,
                "    {} {}{}{} — {}{}{}",
                b.icon, p.white, b.title, p.reset, p.dim, b.detail, p.reset
            );
        }
    }

    if !f.executive_roast.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "  {}Executive Roast:{} {}\"{}\"{}",
            p.bold, p.reset, p.italic, f.executive_roast, p.reset
        );
    }
    if !f.compliment.is_empty() {
        let _ = writeln!(out, "  {}{}💛 {}{}", p.bold, p.green, f.compliment, p.reset);
    }
}

fn write_share(out: &mut String, p: &Palette, report: &WrappedReport) {
    let caption = report.finale.share_caption.trim();
    let links = &report.links;
    if caption.is_empty() && links.repo_url.is_empty() && links.install_cmd.is_empty() {
        return;
    }
    write_section_header(out, p.lime, p, "SHARE YOUR WRAPPED");
    if !caption.is_empty() {
        for line in wrap(caption, 76) {
            let _ = writeln!(out, "  {}{}{}", p.white, line, p.reset);
        }
    }
    if !links.install_cmd.is_empty() {
        let _ = writeln!(out, "  {}Install:{} {}", p.dim, p.reset, links.install_cmd);
    }
    if !links.repo_url.is_empty() {
        let _ = writeln!(out, "  {}Repo:{}    {}", p.dim, p.reset, links.repo_url);
    }
    if !links.leaderboard_url.is_empty() {
        let _ = writeln!(
            out,
            "  {}Leaderboard:{} {}",
            p.dim, p.reset, links.leaderboard_url
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ActTimingsMs, AgentTherapyAct, AwardBadge, DevGraveyardAct, FinaleSummary, LaptopAct,
        NamedCount, QuarterPoliteness, RabbitHoleRecord, RetryLoopRecord, ShameFile, StashFossil,
        TortureAndCalendarAct, ZombieMcpItem,
    };
    use chrono::Utc;

    fn sample_report() -> WrappedReport {
        WrappedReport {
            version: "0.1.0".to_string(),
            year: 2026,
            generated_at: Utc::now(),
            is_demo: true,
            redacted: false,
            host_os: "windows".to_string(),
            host_name: "dev-workstation".to_string(),
            scan_duration_ms: 83,
            act_timings_ms: ActTimingsMs {
                laptop_ms: 12,
                agents_ms: 18,
                graveyard_ms: 44,
                torture_ms: 9,
            },
            act1_laptop: LaptopAct {
                available: true,
                browsers_scanned: vec!["Chrome".into()],
                total_visits: 14_200,
                unique_domains: 412,
                work_hour_job_hunting_visits: 87,
                work_hour_shopping_visits: 64,
                top_domains: vec![NamedCount {
                    name: "github.com".into(),
                    count: 2300,
                }],
                bookmarks_added_in_year: 140,
                bookmarks_never_opened: 118,
                downloads_total_files: 310,
                downloads_total_bytes: 9_800_000_000,
                screenshot_count: 482,
                screenshot_bytes: 1_200_000_000,
                final_v2_shame_files: vec![ShameFile {
                    name: "Q4_Deck_FINAL_v2 (3).pdf".into(),
                    copies_or_version: 5,
                    size_bytes: 4_200_000,
                }],
                peak_hour: 14,
                late_night_visits: 410,
                roast_line: "Peak productivity at 2 PM was mostly checkout carts.".into(),
                ..LaptopAct::default()
            },
            act2_agents: AgentTherapyAct {
                available: true,
                agents_detected: vec!["Claude Code".into(), "Codex".into()],
                sessions_scanned: 142,
                total_user_prompts: 3820,
                total_tokens_reported: 42_500_000,
                estimated_spend_usd: 184.50,
                politeness_by_quarter: vec![
                    QuarterPoliteness {
                        quarter: "Q1".into(),
                        prompts: 800,
                        polite_rate_pct: 74.0,
                        rage_rate_pct: 4.0,
                    },
                    QuarterPoliteness {
                        quarter: "Q2".into(),
                        prompts: 950,
                        polite_rate_pct: 52.0,
                        rage_rate_pct: 14.0,
                    },
                    QuarterPoliteness {
                        quarter: "Q3".into(),
                        prompts: 1020,
                        polite_rate_pct: 29.0,
                        rage_rate_pct: 31.0,
                    },
                    QuarterPoliteness {
                        quarter: "Q4".into(),
                        prompts: 1050,
                        polite_rate_pct: 11.0,
                        rage_rate_pct: 48.0,
                    },
                ],
                polite_prompts: 1100,
                rage_prompts: 920,
                all_caps_prompts: 147,
                month_politeness_died: Some("July 2026".into()),
                sycophancy_count: 612,
                top_apology_phrase: "You're absolutely right!".into(),
                longest_retry_loop: Some(RetryLoopRecord {
                    agent: "Claude Code".into(),
                    command_or_tool: "cargo test".into(),
                    streak: 14,
                    session_label: "auth-refactor".into(),
                }),
                zombie_mcp_servers: vec![ZombieMcpItem {
                    server_name: "jira-mcp".into(),
                    config_source: "~/.claude.json".into(),
                    estimated_tokens: 1_200_000,
                    estimated_usd: 14.20,
                }],
                zombie_mcp_estimated_tokens: 1_200_000,
                zombie_mcp_estimated_usd: 14.20,
                most_fought_over_files: vec![NamedCount {
                    name: "src/auth.rs".into(),
                    count: 63,
                }],
                human_prompt_chars: 180_000,
                agent_output_chars: 2_340_000,
                roast_line: "You paid $14 for an MCP server you never called once.".into(),
                ..AgentTherapyAct::default()
            },
            act3_graveyard: DevGraveyardAct {
                available: true,
                repos_scanned: 48,
                total_commits_in_year: 1620,
                weekend_startups_abandoned: 9,
                abandoned_repo_names: vec!["ai-fridge-os".into(), "rust-notion-killer".into()],
                total_stashes: 17,
                oldest_stash: Some(StashFossil {
                    repo_name: "legacy-billing".into(),
                    message: "WIP: fix edge case before lunch".into(),
                    age_days: 289,
                    date_str: "2026-02-14".into(),
                }),
                low_effort_commits: 214,
                swear_commits: 19,
                late_night_commits: 142,
                revert_commits: 23,
                dead_artifact_bytes: 18_500_000_000,
                typo_hall_of_fame: vec![NamedCount {
                    name: "gti".into(),
                    count: 88,
                }],
                force_push_count: 16,
                rm_rf_count: 24,
                kill_9_count: 31,
                roast_line: "18.5 GB of node_modules honoring startups nobody launched.".into(),
                ..DevGraveyardAct::default()
            },
            act4_torture: TortureAndCalendarAct {
                available: true,
                current_uptime_hours: 112.4,
                longest_uptime_streak_days: 27.5,
                total_sleep_wake_cycles: 614,
                unexpected_reboots_or_crashes: 7,
                low_battery_cliffhangers: 19,
                latest_lid_close_time: Some("03:42 AM".into()),
                cpu_brand: "AMD Ryzen 9 7950X".into(),
                total_ram_gb: 64.0,
                repeated_search_amnesia: vec![NamedCount {
                    name: "git undo last commit".into(),
                    count: 14,
                }],
                longest_rabbit_hole: Some(RabbitHoleRecord {
                    domain: "docs.rs".into(),
                    consecutive_pages: 47,
                    date_label: "2026-09-12".into(),
                }),
                total_meetings: 412,
                total_meeting_hours: 318.5,
                friday_after_4pm_ambushes: 11,
                back_to_back_marathons: 28,
                top_meeting_title: Some("Quick Sync (Not Quick)".into()),
                roast_line: "27.5 days without a reboot is a Geneva Convention violation.".into(),
                ..TortureAndCalendarAct::default()
            },
            finale: FinaleSummary {
                archetype_title: "The Midnight Prompt Warlord".into(),
                archetype_subtitle: "High velocity, zero sleep, maximum chaos.".into(),
                archetype_tagline: "Ships at 2 AM, yells at Claude by 2:05 AM.".into(),
                chaos_score: 88,
                caffeine_index: 94,
                badges: vec![AwardBadge {
                    icon: "[!]".into(),
                    title: "Politeness Collapse".into(),
                    detail: "Dropped from 74% polite to 11% by Q4".into(),
                }],
                headline_stats: Vec::new(),
                executive_roast: "Somehow still promoted despite 9 abandoned startups.".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn no_color_omits_all_ansi_escapes_and_includes_key_headings() {
        let report = sample_report();
        let summary = render_summary(&report, true);

        assert!(
            !summary.contains('\x1b'),
            "no_color must emit zero ESC bytes"
        );
        assert!(summary.contains("WORKWRAPPED 2026"));
        assert!(summary.contains("Act I 12ms | Act II 18ms | Act III 44ms | Act IV 9ms"));
        assert!(summary.contains("ACT I — WORK LAPTOP EXPOSED"));
        assert!(summary.contains("ACT II — AGENT THERAPY"));
        assert!(summary.contains("ACT III — DEV GRAVEYARD"));
        assert!(summary.contains("ACT IV — HARDWARE TORTURE & MEETINGS"));
        assert!(summary.contains("FINALE — YOUR 2026 ARCHETYPE"));
        assert!(summary.contains("The Midnight Prompt Warlord"));
        assert!(summary.contains("Q1"));
        assert!(summary.contains("Q4"));
        assert!(summary.contains("88/100"));
        assert!(summary.contains("94/100"));
    }

    #[test]
    fn color_mode_emits_ansi_escapes() {
        let report = sample_report();
        let summary = render_summary(&report, false);

        assert!(summary.contains('\x1b'));
        assert!(summary.contains("WORKWRAPPED 2026"));
        assert!(summary.contains("The Midnight Prompt Warlord"));
    }

    #[test]
    fn leads_with_hook_and_ends_with_caption_and_links() {
        let mut report = crate::demo::build_demo_report(2026, false);
        report.act2_agents.sampled = false;
        let summary = render_summary(&report, true);
        assert!(!summary.contains('\x1b'));
        let hook_pos = summary
            .find(&report.finale.hook.to_uppercase()[..20])
            .expect("hook shown in big letters");
        let act1_pos = summary.find("ACT I").unwrap();
        assert!(hook_pos < act1_pos, "hook must lead");
        assert!(summary.contains(&report.finale.archetype_emoji));
        assert!(summary.contains("Archetype mix:"));
        assert!(summary.contains("Tiers:"));
        assert!(summary.contains(&report.finale.compliment));
        let caption_pos = summary.find("#WorkWrapped").expect("caption");
        assert!(caption_pos > summary.find("FINALE").unwrap());
        assert!(summary.contains(&report.links.install_cmd));
        assert!(summary.contains(&report.links.repo_url));
        assert!(!summary.contains("(s)"));
        assert!(summary.contains("Co-written with agents: 517 commits"));
        assert!(summary.contains("By month (Jan→Dec)"));
    }

    #[test]
    fn hides_weak_sections_instead_of_printing_zeros() {
        let mut report = sample_report();
        report.act3_graveyard.force_push_count = 0;
        report.act3_graveyard.kill_9_count = 0;
        report.act3_graveyard.rm_rf_count = 4;
        report.act4_torture.total_meetings = 0;
        report.act4_torture.total_meeting_hours = 0.0;
        report.act4_torture.top_meeting_title = None;
        report.act1_laptop.work_hour_shopping_visits = 0;
        let summary = render_summary(&report, true);
        assert!(!summary.contains("0 --force"));
        assert!(!summary.contains("0 kill -9"));
        assert!(summary.contains("4 rm -rf"));
        assert!(!summary.contains("Meetings (.ics)"));
        assert!(!summary.contains("Work-Hour Shopping"));
        assert!(!summary.contains("(s)"));

        let empty = WrappedReport {
            year: 2026,
            act2_agents: AgentTherapyAct {
                available: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let s = render_summary(&empty, true);
        assert!(s.contains("no prompts this year"));
        assert!(!s.contains("Sycophancy"));
        assert!(!s.contains("Zombie MCP"));
    }

    #[test]
    fn recap_ends_with_a_board_nudge_only_when_the_deck_can_post() {
        let mut report = sample_report();
        // Finalize first so render_summary doesn't re-finalize (which resets the links).
        finalize_report(&mut report, None);
        report.is_demo = false;
        report.links.leaderboard_url = "https://wrapped.crossroom.dev".into();
        for color in [false, true] {
            let s = render_summary(&report, !color);
            let last = s.trim_end().lines().last().expect("a last line");
            assert!(
                last.contains(BOARD_NUDGE),
                "nudge closes the recap: {last:?}"
            );
            // Survives strip_untrusted_controls (only SGR colour codes around it).
            assert_eq!(strip_untrusted_controls(&s), s);
        }
        let plain = render_summary(&report, true);
        let line = plain.trim_end().lines().last().unwrap();
        assert!(!line.contains('\x1b'));
        assert!(line.chars().count() < 80, "fits 80 columns: {line:?}");
        assert!(!line.contains("http") && !line.contains("crossroom"));
        assert!(!BOARD_NUDGE.contains(&report.host_name));

        // No leaderboard configured, or a demo report (demo decks don't post): no nudge.
        let mut off = report.clone();
        off.links.leaderboard_url = String::new();
        assert!(!render_summary(&off, true).contains(BOARD_NUDGE));
        let mut demo = report.clone();
        demo.is_demo = true;
        assert!(!render_summary(&demo, true).contains(BOARD_NUDGE));
    }

    #[test]
    fn quick_mode_and_partial_acts_are_called_out() {
        let mut report = sample_report();
        report.quick_mode = true;
        report.scan_duration_ms = 8_400;
        report.partial_acts = vec!["agents".into()];
        let s = render_summary(&report, true);
        assert!(s.contains("⚡ quick scan, 8.4s — run `workwrapped scan` for the full deep dive"));
        assert!(s.contains("partial results"));
        assert!(s.contains("agents"));
        assert!(!s.contains('\x1b'));
        let plain = render_summary(&sample_report(), true);
        assert!(!plain.contains("quick scan"));
    }
}
