use crate::archetype::{apply_redaction, finalize_report, synthesize_finale};
use crate::model::{
    ActTimingsMs, AgentTherapyAct, DeadRepoDisk, DevGraveyardAct, LaptopAct, MonthPoliteness,
    NamedCount, QuarterPoliteness, RabbitHoleRecord, RetryLoopRecord, ShameFile, StashFossil,
    TortureAndCalendarAct, WrappedReport, ZombieMcpItem,
};

/// Monthly politeness decay for the demo: (month, prompts, polite %, rage %).
/// Prompts per quarter sum to the quarterly totals; rage overtakes politeness in July.
const DEMO_MONTHS: [(&str, u64, f64, f64); 12] = [
    ("Jan", 320, 81.3, 1.2),
    ("Feb", 340, 74.7, 2.0),
    ("Mar", 380, 67.9, 3.0),
    ("Apr", 390, 58.2, 6.4),
    ("May", 404, 48.8, 9.2),
    ("Jun", 424, 39.6, 12.3),
    ("Jul", 418, 24.2, 25.6),
    ("Aug", 436, 21.1, 24.1),
    ("Sep", 440, 18.9, 24.8),
    ("Oct", 446, 14.3, 33.2),
    ("Nov", 428, 12.1, 37.4),
    ("Dec", 386, 8.8, 42.5),
];
use chrono::Utc;

/// Builds a rich, internally consistent, screenshot-worthy synthetic WrappedReport for demo/preview mode.
pub fn build_demo_report(year: i32, redact: bool) -> WrappedReport {
    let act1_laptop = LaptopAct {
        available: true,
        browsers_scanned: vec![
            "Chrome".to_string(),
            "Arc".to_string(),
            "Firefox".to_string(),
        ],
        total_visits: 68_420,
        unique_domains: 1_247,
        work_hour_job_hunting_visits: 312,
        top_job_sites: vec![
            NamedCount {
                name: "linkedin.com".to_string(),
                count: 148,
            },
            NamedCount {
                name: "levels.fyi".to_string(),
                count: 74,
            },
            NamedCount {
                name: "boards.greenhouse.io".to_string(),
                count: 52,
            },
            NamedCount {
                name: "teamblind.com".to_string(),
                count: 38,
            },
        ],
        work_hour_shopping_visits: 429,
        top_shopping_sites: vec![
            NamedCount {
                name: "amazon.com".to_string(),
                count: 211,
            },
            NamedCount {
                name: "doordash.com".to_string(),
                count: 118,
            },
            NamedCount {
                name: "ebay.com".to_string(),
                count: 54,
            },
            NamedCount {
                name: "ikea.com".to_string(),
                count: 46,
            },
        ],
        top_domains: vec![
            NamedCount {
                name: "github.com".to_string(),
                count: 14_820,
            },
            NamedCount {
                name: "localhost".to_string(),
                count: 11_390,
            },
            NamedCount {
                name: "docs.rs".to_string(),
                count: 6_410,
            },
            NamedCount {
                name: "stackoverflow.com".to_string(),
                count: 5_290,
            },
            NamedCount {
                name: "youtube.com".to_string(),
                count: 4_870,
            },
            NamedCount {
                name: "linear.app".to_string(),
                count: 3_940,
            },
            NamedCount {
                name: "notion.so".to_string(),
                count: 3_120,
            },
            NamedCount {
                name: "amazon.com".to_string(),
                count: 2_615,
            },
        ],
        bookmarks_added_in_year: 243,
        bookmarks_never_opened: 219,
        bookmark_graveyard_samples: vec![
            "Build a Distributed SQL Engine in Rust (Part 1 of 19)".to_string(),
            "Why Your Sleep Schedule Is Quietly Sabotaging Your Code".to_string(),
            "Kubernetes The Hard Way — Weekend Self-Study Guide".to_string(),
            "Zero-Copy Async Parsers Deep Dive".to_string(),
            "10 Habits of Staff Engineers Who Never Burn Out".to_string(),
        ],
        downloads_total_files: 1_482,
        downloads_total_bytes: 34_896_609_280,
        screenshot_count: 684,
        screenshot_bytes: 1_932_735_283,
        installer_hoard_count: 47,
        installer_hoard_bytes: 11_381_663_334,
        final_v2_shame_files: vec![
            ShameFile {
                name: "Resume_FINAL_v3_ACTUALLY_FINAL (2).pdf".to_string(),
                copies_or_version: 5,
                size_bytes: 412_890,
            },
            ShameFile {
                name: "Q3_Architecture_Diagram_v2_final_FIXED.png".to_string(),
                copies_or_version: 4,
                size_bytes: 2_845_120,
            },
            ShameFile {
                name: format!("tax_receipts_{}_FINAL_v4.zip", year - 1),
                copies_or_version: 4,
                size_bytes: 18_432_000,
            },
            ShameFile {
                name: "deck_board_review_FINAL_FINAL.pptx".to_string(),
                copies_or_version: 3,
                size_bytes: 14_920_400,
            },
        ],
        // 24-hour distribution (00:00..23:00) with workday curve + late-night peak at 23:00
        hourly_activity: vec![
            3_120, 2_480, 1_490, 610, 240, 180, 420, 1_190, 2_840, 4_120, 4_560, 4_290, 3_680,
            4_310, 4_620, 4_190, 3_410, 2_380, 1_920, 2_490, 3_540, 4_480, 4_920, 5_140,
        ],
        peak_hour: 23,
        late_night_visits: 9_842,
        friday_afternoon_ratio: 0.34,
        roast_line: "312 work-hour job-board visits, 429 daytime shopping sprees, and 219 bookmarks you swore you'd read this weekend—your green Slack dot deserves an Oscar.".to_string(),
        notes: vec!["Demo dataset — run without --demo to scan your own machine locally.".to_string()],
    };

    let act2_agents = AgentTherapyAct {
        available: true,
        agents_detected: vec![
            "Claude Code".to_string(),
            "Codex".to_string(),
            "OpenCode".to_string(),
        ],
        sessions_scanned: 386,
        total_user_prompts: 4_812,
        total_assistant_turns: 6_190,
        total_tokens_reported: 148_920_400,
        estimated_spend_usd: 428.60,
        politeness_by_quarter: vec![
            QuarterPoliteness {
                quarter: "Q1".to_string(),
                prompts: 1_040,
                polite_rate_pct: 74.2,
                rage_rate_pct: 2.1,
            },
            QuarterPoliteness {
                quarter: "Q2".to_string(),
                prompts: 1_218,
                polite_rate_pct: 48.6,
                rage_rate_pct: 9.4,
            },
            QuarterPoliteness {
                quarter: "Q3".to_string(),
                prompts: 1_294,
                polite_rate_pct: 21.3,
                rage_rate_pct: 24.8,
            },
            QuarterPoliteness {
                quarter: "Q4".to_string(),
                prompts: 1_260,
                polite_rate_pct: 11.8,
                rage_rate_pct: 37.5,
            },
        ],
        polite_prompts: 1_789, // consistent with the quarterly rates below
        rage_prompts: 930,
        all_caps_prompts: 164,
        month_politeness_died: Some(format!("July {year}")),
        sycophancy_count: 1_428,
        top_apology_phrase: "You're absolutely right!".to_string(),
        longest_retry_loop: Some(RetryLoopRecord {
            agent: "Claude Code".to_string(),
            command_or_tool: "cargo test --workspace".to_string(),
            streak: 11,
            session_label: "payments-migration-2am.jsonl".to_string(),
        }),
        zombie_mcp_servers: vec![
            ZombieMcpItem {
                server_name: "playwright".to_string(),
                config_source: "~/.claude/settings.json".to_string(),
                estimated_tokens: 6_420_000,
                estimated_usd: 19.26,
            },
            ZombieMcpItem {
                server_name: "github".to_string(),
                config_source: "~/.claude.json".to_string(),
                estimated_tokens: 4_890_000,
                estimated_usd: 14.67,
            },
            ZombieMcpItem {
                server_name: "sentry".to_string(),
                config_source: ".mcp.json".to_string(),
                estimated_tokens: 2_940_000,
                estimated_usd: 8.82,
            },
        ],
        zombie_mcp_estimated_tokens: 14_250_000,
        zombie_mcp_estimated_usd: 42.75,
        most_fought_over_files: vec![
            NamedCount {
                name: "src/auth/session.rs".to_string(),
                count: 64,
            },
            NamedCount {
                name: "src/api/billing.ts".to_string(),
                count: 49,
            },
            NamedCount {
                name: "Cargo.toml".to_string(),
                count: 38,
            },
            NamedCount {
                name: "src/ui/dashboard.tsx".to_string(),
                count: 33,
            },
            NamedCount {
                name: "migrations/004_users.sql".to_string(),
                count: 27,
            },
        ],
        human_prompt_chars: 1_420_000,
        agent_output_chars: 38_940_000,
        top_tools: vec![
            NamedCount {
                name: "Read".to_string(),
                count: 4_210,
            },
            NamedCount {
                name: "Edit".to_string(),
                count: 3_180,
            },
            NamedCount {
                name: "Bash".to_string(),
                count: 2_640,
            },
            NamedCount {
                name: "Grep".to_string(),
                count: 1_920,
            },
            NamedCount {
                name: "Write".to_string(),
                count: 840,
            },
        ],
        politeness_by_month: DEMO_MONTHS
            .iter()
            .map(|&(month, prompts, polite, rage)| MonthPoliteness {
                month: month.to_string(),
                prompts,
                polite_rate_pct: polite,
                rage_rate_pct: rage,
            })
            .collect(),
        sampled: false,
        roast_line: format!(
            "Politeness died in July {year}: you watched `cargo test --workspace` fail 11 times in a row while paying $42.75 in context rent for 3 Zombie MCP servers you never called once."
        ),
        notes: Vec::new(),
    };

    let act3_graveyard = DevGraveyardAct {
        available: true,
        repos_scanned: 43,
        total_commits_in_year: 1_648,
        weekend_startups_abandoned: 9,
        abandoned_repo_names: vec![
            "ai-calendar-killer".to_string(),
            "rust-notion-clone".to_string(),
            "stealth-saas-v2".to_string(),
            "local-rag-notes".to_string(),
            "micro-crm-weekend".to_string(),
            "terminal-spotify-3d".to_string(),
        ],
        total_stashes: 37,
        oldest_stash: Some(StashFossil {
            repo_name: "billing-core".to_string(),
            message: "temp auth refactor".to_string(),
            age_days: 294,
            date_str: format!("{year}-02-19"),
        }),
        low_effort_commits: 418,
        swear_commits: 63,
        late_night_commits: 342,
        revert_commits: 29,
        commit_madness_samples: vec![
            "please work i have a family".to_string(),
            "wip".to_string(),
            "fix fix actual fix for real this time".to_string(),
            "why is CI red it passed on my machine".to_string(),
            "do not touch this regex or you are fired".to_string(),
            "asdfasdf".to_string(),
        ],
        dead_artifact_bytes: 19_542_101_196,
        total_artifact_bytes: 27_917_287_424,
        heaviest_dead_repos: vec![
            DeadRepoDisk {
                repo_name: "rust-notion-clone".to_string(),
                artifact_kind: "target".to_string(),
                bytes: 8_912_057_139,
                days_untouched: 142,
            },
            DeadRepoDisk {
                repo_name: "ai-calendar-killer".to_string(),
                artifact_kind: "node_modules".to_string(),
                bytes: 5_261_334_937,
                days_untouched: 188,
            },
            DeadRepoDisk {
                repo_name: "local-rag-notes".to_string(),
                artifact_kind: ".venv".to_string(),
                bytes: 3_543_348_019,
                days_untouched: 117,
            },
            DeadRepoDisk {
                repo_name: "stealth-saas-v2".to_string(),
                artifact_kind: "node_modules".to_string(),
                bytes: 1_825_361_101,
                days_untouched: 96,
            },
        ],
        shell_histories_scanned: vec![
            "~/.zsh_history".to_string(),
            "ConsoleHost_history.txt".to_string(),
        ],
        total_shell_commands: 19_480,
        top_commands: vec![
            NamedCount {
                name: "git".to_string(),
                count: 4_920,
            },
            NamedCount {
                name: "cargo".to_string(),
                count: 3_410,
            },
            NamedCount {
                name: "rg".to_string(),
                count: 1_890,
            },
            NamedCount {
                name: "docker".to_string(),
                count: 1_240,
            },
            NamedCount {
                name: "pnpm".to_string(),
                count: 1_110,
            },
            NamedCount {
                name: "ssh".to_string(),
                count: 740,
            },
        ],
        typo_hall_of_fame: vec![
            NamedCount {
                name: "gti".to_string(),
                count: 142,
            },
            NamedCount {
                name: "sl".to_string(),
                count: 89,
            },
            NamedCount {
                name: "dcoker".to_string(),
                count: 44,
            },
            NamedCount {
                name: "crago".to_string(),
                count: 37,
            },
            NamedCount {
                name: "pytohn".to_string(),
                count: 29,
            },
        ],
        force_push_count: 41,
        rm_rf_count: 186,
        kill_9_count: 73,
        roast_line: "18.2 GB of orphaned `target/` and `node_modules/` across 9 dead weekend startups, plus a 294-day-old stash that legally qualifies for squatter's rights.".to_string(),
        notes: Vec::new(),
        // 517 of 1,648 commits (31%) carry an agent co-author trailer.
        agent_authored_commits: 517,
        agent_commit_signers: vec![
            NamedCount {
                name: "Claude".to_string(),
                count: 342,
            },
            NamedCount {
                name: "Codex".to_string(),
                count: 131,
            },
            NamedCount {
                name: "Copilot".to_string(),
                count: 44,
            },
        ],
    };

    let act4_torture = TortureAndCalendarAct {
        available: true,
        current_uptime_hours: 164.5,
        longest_uptime_streak_days: 23.4,
        total_sleep_wake_cycles: 418,
        unexpected_reboots_or_crashes: 11,
        low_battery_cliffhangers: 27,
        latest_lid_close_time: Some("03:47 AM (Oct 14)".to_string()),
        cpu_brand: "AMD Ryzen 9 9950X 16-Core Processor".to_string(),
        total_ram_gb: 64.0,
        repeated_search_amnesia: vec![
            NamedCount {
                name: "git undo last commit".to_string(),
                count: 19,
            },
            NamedCount {
                name: "tar extract gz flags".to_string(),
                count: 14,
            },
            NamedCount {
                name: "center a div css".to_string(),
                count: 11,
            },
            NamedCount {
                name: "rust borrow checker lifetime elision".to_string(),
                count: 9,
            },
            NamedCount {
                name: "regex match multiline".to_string(),
                count: 8,
            },
            NamedCount {
                name: "kill process on port 3000".to_string(),
                count: 7,
            },
            NamedCount {
                name: "crontab every 15 minutes".to_string(),
                count: 6,
            },
            NamedCount {
                name: "convert timestamp to utc python".to_string(),
                count: 5,
            },
        ],
        longest_rabbit_hole: Some(RabbitHoleRecord {
            domain: "docs.rs".to_string(),
            consecutive_pages: 47,
            date_label: format!("Oct 14, {year}"),
        }),
        wikipedia_or_docs_spirals: 34,
        ics_files_scanned: 3,
        total_meetings: 618,
        total_meeting_hours: 412.0,
        recurring_meetings: 441,
        friday_after_4pm_ambushes: 14,
        back_to_back_marathons: 39,
        busiest_meeting_day: Some("Wed, Oct 14 (8 meetings)".to_string()),
        top_meeting_title: Some("Quick Sync (Never Quick)".to_string()),
        roast_line: "Survived 412.0 hours of meetings (14 Friday 4pm ambushes) and Googled \"git undo last commit\" 19 times while refusing to reboot for 23.4 straight days.".to_string(),
        notes: Vec::new(),
    };

    let finale = synthesize_finale(&act1_laptop, &act2_agents, &act3_graveyard, &act4_torture);

    let mut report = WrappedReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        year,
        generated_at: Utc::now(),
        is_demo: true,
        redacted: false,
        host_os: "WorkWrapped Demo OS 2026".to_string(),
        host_name: "founder-laptop-pro".to_string(),
        scan_duration_ms: 412,
        act_timings_ms: ActTimingsMs {
            laptop_ms: 148,
            agents_ms: 312,
            graveyard_ms: 284,
            torture_ms: 96,
        },
        act1_laptop,
        act2_agents,
        act3_graveyard,
        act4_torture,
        finale,
        quick_mode: false,
        partial_acts: Vec::new(),
        ..Default::default()
    };

    // Hooks, hook vars/template, tiers, share payload, caption and links.
    finalize_report(&mut report, None);

    if redact {
        apply_redaction(&mut report);
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_rich_consistent_demo_report() {
        let report = build_demo_report(2026, false);
        assert!(report.is_demo);
        assert!(!report.redacted);
        assert_eq!(report.year, 2026);
        assert!(report.act1_laptop.available);
        assert!(report.act2_agents.available);
        assert!(report.act3_graveyard.available);
        assert!(report.act4_torture.available);

        assert_eq!(report.act1_laptop.hourly_activity.len(), 24);
        assert_eq!(
            report.act1_laptop.final_v2_shame_files[0].name,
            "Resume_FINAL_v3_ACTUALLY_FINAL (2).pdf"
        );
        assert_eq!(
            report
                .act2_agents
                .longest_retry_loop
                .as_ref()
                .unwrap()
                .streak,
            11
        );
        assert_eq!(report.act2_agents.zombie_mcp_servers.len(), 3);
        assert_eq!(
            report
                .act3_graveyard
                .oldest_stash
                .as_ref()
                .unwrap()
                .age_days,
            294
        );
        assert_eq!(report.act4_torture.total_meeting_hours, 412.0);
        assert_eq!(report.act4_torture.friday_after_4pm_ambushes, 14);
        assert_eq!(
            report.act4_torture.top_meeting_title.as_deref(),
            Some("Quick Sync (Never Quick)")
        );
        assert!(!report.finale.archetype_title.is_empty());
        assert!((5..=6).contains(&report.finale.badges.len()));
        assert!((6..=8).contains(&report.finale.headline_stats.len()));
    }

    #[test]
    fn demo_report_supports_redaction() {
        let report = build_demo_report(2026, true);
        assert!(report.is_demo);
        assert!(report.redacted);
        assert_eq!(report.host_name, "redacted-laptop");
        assert_eq!(
            report.act1_laptop.final_v2_shame_files[0].name,
            "document-01.pdf"
        );
        assert_eq!(
            report.act2_agents.most_fought_over_files[0].name,
            "file-01.rs"
        );
        assert_eq!(report.act3_graveyard.abandoned_repo_names[0], "project-01");
        assert_eq!(
            report.act4_torture.top_meeting_title.as_deref(),
            Some("meeting-01")
        );
        assert_eq!(
            report.act4_torture.repeated_search_amnesia[0].name,
            "query-01"
        );
        let json = serde_json::to_string(&report).unwrap();
        for s in [
            "founder-laptop-pro",
            "rust-notion-clone",
            "Quick Sync (Never Quick)",
            "git undo last commit",
        ] {
            assert!(!json.contains(s), "redacted demo leaked {s}");
        }
    }

    #[test]
    fn demo_fills_every_new_contract_field() {
        let r = build_demo_report(2026, false);
        let a2 = &r.act2_agents;
        assert_eq!(a2.politeness_by_month.len(), 12);
        assert!(!a2.sampled);
        let months: u64 = a2.politeness_by_month.iter().map(|m| m.prompts).sum();
        assert_eq!(months, a2.total_user_prompts);
        // a real, monotonic decay
        for w in a2.politeness_by_month.windows(2) {
            assert!(w[0].polite_rate_pct > w[1].polite_rate_pct);
        }
        let a3 = &r.act3_graveyard;
        assert!(a3.agent_authored_commits > 0);
        let signed: u64 = a3.agent_commit_signers.iter().map(|s| s.count).sum();
        assert_eq!(signed, a3.agent_authored_commits);

        let f = &r.finale;
        assert!(!f.archetype_emoji.is_empty());
        assert_eq!(f.archetype_mix.len(), 6);
        assert!(!f.compliment.is_empty());
        assert!(f.tiers.len() >= 5);
        assert!((8..=14).contains(&f.hooks.len()), "{} hooks", f.hooks.len());
        assert!(f.hooks.iter().any(|h| h.id == "agent_commits"));
        assert!(f.hooks.iter().any(|h| h.sensitive));
        assert!(!f.hook_template.is_empty());
        assert!(!f.hook.is_empty() && !f.hook.contains('{'));
        assert!(!f.hook_vars.is_empty());
        assert!(!f.share_caption.is_empty());
        assert_eq!(r.share.schema, 1);
        assert_eq!(r.share.hook, f.hook);
        assert!(!r.share.metrics.is_empty());
        assert!(!r.links.repo_url.is_empty());
        assert!(!r.quick_mode);
        assert!(r.partial_acts.is_empty());
    }
}
