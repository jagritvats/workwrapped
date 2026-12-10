use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use workwrapped::collectors::discover_dev_roots;
use workwrapped::{
    build_demo_report, collect_wrapped_report, collect_wrapped_report_with_progress, render_html,
    render_summary, ScanConfig, ScanEvent,
};

#[test]
fn demo_pipeline_renders_html_and_summary() {
    let report = build_demo_report(2026, false);
    assert!(report.is_demo);
    assert!(!report.redacted);
    assert!(report.act1_laptop.available);
    assert!(report.act2_agents.available);
    assert!(report.act3_graveyard.available);
    assert!(report.act4_torture.available);

    let html = render_html(&report);
    assert!(html.contains("WORKWRAPPED"));
    assert!(!html.contains("__WORKWRAPPED_JSON__"));
    assert!(html.contains("Resume_FINAL_v3_ACTUALLY_FINAL"));

    let summary = render_summary(&report, true);
    assert!(!summary.contains('\x1b'));
    assert!(summary.contains("ACT I"));
    assert!(summary.contains("ACT II"));
    assert!(summary.contains("ACT III"));
    assert!(summary.contains("ACT IV"));

    let redacted = build_demo_report(2026, true);
    assert!(redacted.redacted);
    assert!(!render_html(&redacted).contains("Resume_FINAL_v3_ACTUALLY_FINAL"));
}

#[test]
fn full_four_act_parallel_scan_on_synthetic_machine() {
    let root = tempdir().expect("tempdir");
    let home = root.path().join("home");
    let downloads = home.join("Downloads");
    let desktop = home.join("Desktop");
    let browser_dir = root.path().join("browser");
    let claude_dir = home.join(".claude").join("projects").join("demo");
    let dev_root = root.path().join("dev");
    let repo_dir = dev_root.join("weekend-saas");
    let ics_dir = root.path().join("cal");

    for d in [
        &downloads,
        &desktop,
        &browser_dir,
        &claude_dir,
        &repo_dir,
        &ics_dir,
    ] {
        fs::create_dir_all(d).unwrap();
    }

    // --- Act I fixtures: Downloads + Bookmarks + Chromium History SQLite ---
    fs::write(downloads.join("Resume_FINAL_v2 (1).pdf"), vec![b'a'; 2048]).unwrap();
    fs::write(
        downloads.join("Screenshot 2026-06-14 1422.png"),
        vec![b'b'; 4096],
    )
    .unwrap();
    fs::write(downloads.join("SlackSetup.exe"), vec![b'c'; 8192]).unwrap();

    // Chromium timestamp for 2026-04-15 15:00:00 UTC: (1776265200 + 11644473600) * 1_000_000
    let chrome_ts_bm: i64 = (1_776_265_200 + 11_644_473_600) * 1_000_000;
    let bookmarks_json = format!(
        r#"{{
          "roots": {{
            "bookmark_bar": {{
              "type": "folder",
              "children": [
                {{ "type": "url", "name": "Rust Async Deep Dive", "url": "https://example.com/never-opened", "date_added": "{chrome_ts_bm}" }}
              ]
            }}
          }}
        }}"#
    );
    fs::write(browser_dir.join("Bookmarks"), bookmarks_json).unwrap();

    let history_db = browser_dir.join("History");
    let py_seed = r#"
import sqlite3, sys
db = sys.argv[1]
conn = sqlite3.connect(db)
cur = conn.cursor()
cur.execute("CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT)")
cur.execute("CREATE TABLE visits (id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER)")
# 2026-06-10 (Wed) 10:30:00 UTC -> work hours in most timezones + repeated searches
base = 1781087400
def to_chrome(ts): return (ts + 11644473600) * 1000000
rows = [
    (1, "https://boards.greenhouse.io/anthropic/jobs/1", "Anthropic Jobs", base),
    (2, "https://www.amazon.com/dp/B001", "Mechanical Keyboard", base + 120),
    (3, "https://www.google.com/search?q=git+undo+last+commit", "Google", base + 240),
    (4, "https://www.google.com/search?q=git+undo+last+commit", "Google", base + 3600),
    (5, "https://docs.rs/rayon/latest/rayon/", "rayon", base + 3660),
    (6, "https://docs.rs/rayon/latest/rayon/iter/", "rayon iter", base + 3720),
    (7, "https://docs.rs/rayon/latest/rayon/fn.join.html", "join", base + 3780),
    (8, "https://docs.rs/rayon/latest/rayon/slice/", "slice", base + 3840),
    (9, "https://docs.rs/rayon/latest/rayon/vec/", "vec", base + 3900),
]
for uid, url, title, ts in rows:
    cur.execute("INSERT INTO urls VALUES (?, ?, ?)", (uid, url, title))
    cur.execute("INSERT INTO visits VALUES (?, ?, ?)", (uid, uid, to_chrome(ts)))
conn.commit()
conn.close()
"#;
    let py_ok = Command::new("python")
        .args(["-c", py_seed])
        .arg(&history_db)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    // --- Act II fixtures: Claude Code JSONL + .mcp.json ---
    let claude_jsonl = [
        r#"{"type":"user","timestamp":"2026-02-10T10:00:00Z","message":{"role":"user","content":"Please help refactor src/main.rs"}}"#,
        r#"{"type":"assistant","timestamp":"2026-02-10T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"You're absolutely right! Let me update it."},{"type":"tool_use","name":"Edit","input":{"file_path":"src/main.rs"}}],"usage":{"input_tokens":1200,"output_tokens":400}}}"#,
        r#"{"type":"user","timestamp":"2026-10-12T02:15:00Z","message":{"role":"user","content":"STOP YOU BROKE IT AGAIN WTF"}}"#,
        // Three identical failing `cargo test` calls (tool_result is_error) = retry loop.
        r#"{"type":"assistant","timestamp":"2026-10-12T02:16:00Z","message":{"id":"m2","role":"assistant","content":[{"type":"text","text":"You're absolutely right, my mistake."},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cargo test"}}],"usage":{"input_tokens":2000,"output_tokens":500}}}"#,
        r#"{"type":"user","timestamp":"2026-10-12T02:16:30Z","toolUseResult":{},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"error","is_error":true}]}}"#,
        r#"{"type":"assistant","timestamp":"2026-10-12T02:17:00Z","message":{"id":"m3","role":"assistant","content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"cargo test"}}],"usage":{"input_tokens":2100,"output_tokens":300}}}"#,
        r#"{"type":"user","timestamp":"2026-10-12T02:17:30Z","toolUseResult":{},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"error","is_error":true}]}}"#,
        r#"{"type":"assistant","timestamp":"2026-10-12T02:18:00Z","message":{"id":"m4","role":"assistant","content":[{"type":"tool_use","id":"t3","name":"Bash","input":{"command":"cargo test"}}],"usage":{"input_tokens":2200,"output_tokens":300}}}"#,
        r#"{"type":"user","timestamp":"2026-10-12T02:18:30Z","toolUseResult":{},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t3","content":"error","is_error":true}]}}"#,
    ]
    .join("\n");
    fs::write(claude_dir.join("session1.jsonl"), claude_jsonl).unwrap();
    fs::write(
        home.join(".mcp.json"),
        r#"{"mcpServers":{"playwright":{"command":"npx","args":["@playwright/mcp"]}}}"#,
    )
    .unwrap();

    // --- Act III fixtures: Real local git repo + shell history ---
    let run_git = |args: &[&str], date: &str| {
        let st = Command::new("git")
            .arg("-C")
            .arg(&repo_dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .status()
            .expect("git command");
        assert!(st.success(), "git {args:?} failed");
    };
    run_git(&["init"], "2026-03-01T10:00:00Z");
    fs::write(repo_dir.join("app.txt"), "v1\n").unwrap();
    run_git(&["add", "."], "2026-03-01T10:00:00Z");
    run_git(&["commit", "-m", "init"], "2026-03-01T10:00:00Z");
    fs::write(repo_dir.join("app.txt"), "v2\n").unwrap();
    run_git(&["add", "."], "2026-03-01T14:00:00Z");
    run_git(&["commit", "-m", "wip"], "2026-03-01T14:00:00Z");
    fs::create_dir_all(repo_dir.join("node_modules")).unwrap();
    fs::write(
        repo_dir.join("node_modules").join("blob.bin"),
        vec![0u8; 4096],
    )
    .unwrap();

    let shell_hist = root.path().join("ConsoleHost_history.txt");
    fs::write(
        &shell_hist,
        "gti status\ngti commit\ngit push --force\nrm -rf node_modules\ncargo test\n",
    )
    .unwrap();

    // --- Act IV fixtures: .ics calendar ---
    let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20260612T163000\r\n\
DTEND:20260612T173000\r\n\
SUMMARY:Quick Sync\r\n\
RRULE:FREQ=WEEKLY\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
    fs::write(ics_dir.join("work.ics"), ics).unwrap();

    let config = ScanConfig {
        year: 2026,
        home_dir: Some(home),
        dev_roots: vec![dev_root],
        ics_paths: vec![ics_dir],
        browser_paths: if py_ok { vec![browser_dir] } else { vec![] },
        downloads_dir: Some(downloads),
        desktop_dir: Some(desktop),
        claude_dir: Some(claude_dir),
        shell_history_paths: vec![shell_hist],
        ..ScanConfig::default()
    };

    let report = collect_wrapped_report(&config);

    // Verify all 4 Acts populated cleanly in parallel
    assert!(report.act1_laptop.available);
    assert!(report.act1_laptop.downloads_total_files >= 3);
    assert!(report.act1_laptop.screenshot_count >= 1);
    assert!(report.act1_laptop.bookmarks_never_opened >= 1);

    assert!(report.act2_agents.available);
    assert_eq!(report.act2_agents.sycophancy_count, 3);
    assert_eq!(report.act2_agents.zombie_mcp_servers.len(), 1);
    assert!(report.act2_agents.longest_retry_loop.is_some());

    assert!(report.act3_graveyard.available);
    assert_eq!(report.act3_graveyard.repos_scanned, 1);
    assert_eq!(report.act3_graveyard.weekend_startups_abandoned, 1);
    assert_eq!(report.act3_graveyard.force_push_count, 1);
    assert_eq!(report.act3_graveyard.rm_rf_count, 1);
    assert!(report
        .act3_graveyard
        .typo_hall_of_fame
        .iter()
        .any(|t| t.name == "gti" && t.count == 2));

    assert!(report.act4_torture.available);
    assert_eq!(report.act4_torture.total_meetings, 1);
    assert_eq!(report.act4_torture.friday_after_4pm_ambushes, 1);
    if py_ok {
        assert!(report
            .act4_torture
            .repeated_search_amnesia
            .iter()
            .any(|q| q.name == "git undo last commit" && q.count == 2));
        assert!(report.act4_torture.wikipedia_or_docs_spirals >= 1);
    }

    assert!(!report.finale.archetype_title.is_empty());
    assert!(!report.finale.badges.is_empty());

    let html = render_html(&report);
    assert!(!html.contains("__WORKWRAPPED_JSON__"));
    assert!(html.contains(&report.finale.archetype_title));
}

/// Small fake home with one agent transcript and one repo-less dev folder.
fn fake_home(root: &Path) -> std::path::PathBuf {
    let home = root.join("home");
    let claude = home.join(".claude").join("projects").join("p");
    fs::create_dir_all(&claude).unwrap();
    fs::create_dir_all(home.join("dev").join("empty")).unwrap();
    fs::create_dir_all(home.join("Downloads")).unwrap();
    fs::create_dir_all(home.join("Desktop")).unwrap();
    fs::write(
        claude.join("s.jsonl"),
        r#"{"type":"user","timestamp":"2026-03-10T10:00:00Z","message":{"role":"user","content":"please fix the build"}}"#,
    )
    .unwrap();
    home
}

fn fake_home_config(home: &Path) -> ScanConfig {
    ScanConfig {
        year: 2026,
        home_dir: Some(home.to_path_buf()),
        dev_roots: discover_dev_roots(Some(home)),
        downloads_dir: Some(home.join("Downloads")),
        desktop_dir: Some(home.join("Desktop")),
        claude_dir: Some(home.join(".claude").join("projects")),
        codex_dir: Some(home.join(".codex")),
        opencode_dir: Some(home.join(".opencode")),
        gemini_dir: Some(home.join(".gemini")),
        shell_history_paths: vec![home.join("no_history")],
        ..ScanConfig::default()
    }
}

#[test]
fn quick_mode_on_fake_home_finishes_well_under_ten_seconds() {
    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let start = Instant::now();
    let config = ScanConfig {
        quick: true,
        deadline: Some(start + Duration::from_secs(8)),
        ..fake_home_config(&home)
    };
    let events = std::sync::Mutex::new(Vec::new());
    let report = collect_wrapped_report_with_progress(&config, |e| {
        events.lock().unwrap().push(e);
    });
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(9),
        "quick scan took {elapsed:?}"
    );
    assert!(report.quick_mode);

    let events = events.into_inner().unwrap();
    let started = events
        .iter()
        .filter(|e| matches!(e, ScanEvent::ActStarted { .. }))
        .count();
    let resolved = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                ScanEvent::ActFinished { .. }
                    | ScanEvent::ActTimedOut { .. }
                    | ScanEvent::ActFailed { .. }
            )
        })
        .count();
    assert_eq!(started, 4);
    assert_eq!(resolved, 4);
    assert!(matches!(events.last(), Some(ScanEvent::Finalizing)));
    // Teasers are numbers + fixed words only.
    for e in &events {
        if let ScanEvent::ActFinished { teaser, .. } = e {
            assert!(!teaser.contains(&*home.to_string_lossy()));
        }
    }

    let html = render_html(&report);
    assert!(!html.contains("__WORKWRAPPED_JSON__"));
}

#[test]
fn expired_deadline_still_produces_valid_report_with_partial_acts() {
    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let config = ScanConfig {
        quick: true,
        deadline: Some(Instant::now()),
        ..fake_home_config(&home)
    };
    let start = Instant::now();
    let report = collect_wrapped_report(&config);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "expired deadline should return after the grace period, took {:?}",
        start.elapsed()
    );
    assert!(report.quick_mode);
    assert!(
        !report.partial_acts.is_empty(),
        "every act finished past an already-expired deadline"
    );
    for key in &report.partial_acts {
        assert!(["laptop", "agents", "graveyard", "torture"].contains(&key.as_str()));
    }
    assert!(!report.finale.archetype_title.is_empty());

    let html = render_html(&report);
    assert!(html.contains(&report.finale.archetype_title));
    assert!(!html.contains("__WORKWRAPPED_JSON__"));
    let summary = render_summary(&report, true);
    assert!(summary.contains("ACT I"));
}

#[test]
fn hook_template_reaches_finale_for_scan_and_demo() {
    let template = "You sent {prompts} prompts and said please {polite_prompts} times";

    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let config = ScanConfig {
        hook_template: Some(template.to_string()),
        enabled_acts: workwrapped::EnabledActs {
            laptop: false,
            agents: true,
            graveyard: false,
            torture: false,
        },
        ..fake_home_config(&home)
    };
    let report = collect_wrapped_report(&config);
    assert_eq!(report.finale.hook_template, template);

    let out = Command::new(env!("CARGO_BIN_EXE_workwrapped"))
        .args(["demo", "--json", "--hook", template])
        .env("WORKWRAPPED_NO_OPEN", "1")
        .output()
        .expect("run workwrapped demo");
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("demo json");
    assert_eq!(json["finale"]["hook_template"], template);
}

#[test]
fn user_hook_text_never_reaches_share_payload_or_caption() {
    let evil = "my boss Jane Doe at ACME is {archetype}, see /home/jagri/acme-payroll";
    let needles = ["boss", "Jane", "ACME", "acme-payroll", "/home/jagri"];
    let check = |share: &serde_json::Value, caption: &str, ctx: &str| {
        let share = share.to_string();
        for n in needles {
            assert!(!share.contains(n), "{ctx}: share leaked {n:?}: {share}");
            assert!(
                !caption.contains(n),
                "{ctx}: caption leaked {n:?}: {caption}"
            );
        }
    };

    // Library scan path.
    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let config = ScanConfig {
        hook_template: Some(evil.to_string()),
        ..fake_home_config(&home)
    };
    let report = collect_wrapped_report(&config);
    assert!(
        report.finale.hook.contains("Jane Doe"),
        "local hook keeps it"
    );
    check(
        &serde_json::to_value(&report.share).unwrap(),
        &report.finale.share_caption,
        "scan",
    );

    // Binary: --hook flag and WORKWRAPPED_HOOK env.
    for (args, env) in [
        (vec!["demo", "--json", "--hook", evil], None),
        (vec!["demo", "--json"], Some(evil)),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_workwrapped"));
        cmd.args(&args).env("WORKWRAPPED_NO_OPEN", "1");
        match env {
            Some(v) => cmd.env("WORKWRAPPED_HOOK", v),
            None => cmd.env_remove("WORKWRAPPED_HOOK"),
        };
        let out = cmd.output().expect("run workwrapped demo");
        assert!(out.status.success());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("demo json");
        assert!(json["finale"]["hook"]
            .as_str()
            .unwrap()
            .contains("Jane Doe"));
        check(
            &json["share"],
            json["finale"]["share_caption"].as_str().unwrap(),
            &format!("{args:?}"),
        );
        assert!(json["finale"]["executive_roast_safe"].is_string());
    }
}

#[test]
fn zero_flag_binary_writes_deck_into_cwd_quickly() {
    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let cwd = root.path().join("cwd");
    fs::create_dir_all(&cwd).unwrap();

    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_workwrapped"))
        // Keep the test hermetic-ish and short: explicit dev root, small budget.
        .args(["--budget", "3", "--dev-root"])
        .arg(home.join("dev"))
        .current_dir(&cwd)
        .env("WORKWRAPPED_NO_OPEN", "1")
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()
        .expect("run workwrapped");
    let elapsed = start.elapsed();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "zero-flag run took {elapsed:?}"
    );

    // `--year` defaults to the current year.
    let name = format!("workwrapped-{}.html", workwrapped::model::current_year());
    let deck = cwd.join(&name);
    assert!(deck.is_file(), "deck not written to cwd");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&name));
    // Piped stderr = plain loader: no cursor tricks.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("\x1b[?25l"));
}

#[test]
fn json_quick_run_writes_no_deck_unless_asked() {
    let root = tempdir().unwrap();
    let home = fake_home(root.path());
    let cwd = root.path().join("cwd");
    fs::create_dir_all(&cwd).unwrap();
    let run = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_workwrapped"))
            .args([
                "--json",
                "--budget",
                "1",
                "--act",
                "graveyard",
                "--dev-root",
            ])
            .arg(home.join("dev"))
            .args(extra)
            .current_dir(&cwd)
            .env("WORKWRAPPED_NO_OPEN", "1")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .output()
            .expect("run workwrapped --json");
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json stdout");
        assert!(json["year"].is_number());
    };
    let html_files = || {
        fs::read_dir(&cwd)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "html"))
            .count()
    };

    run(&[]);
    assert_eq!(html_files(), 0, "--json must not write a default deck");

    run(&["-o", "explicit.html"]);
    assert!(cwd.join("explicit.html").is_file(), "-o is still honored");
    assert_eq!(html_files(), 1);
}

#[test]
fn hooks_command_lists_variables() {
    let out = Command::new(env!("CARGO_BIN_EXE_workwrapped"))
        .arg("hooks")
        .output()
        .expect("run workwrapped hooks");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("--hook"));
}
