use clap::Parser;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use workwrapped::archetype::finalize_report;
use workwrapped::cli::{ActChoice, Cli, Commands};
use workwrapped::collectors::{discover_dev_roots, discover_ics_files};
use workwrapped::loader::{Loader, LoaderMode};
use workwrapped::model::default_home_dir;
use workwrapped::{
    build_demo_report, collect_wrapped_report_with_progress, render_html, render_summary, ActId,
    EnabledActs, ScanConfig, WrappedReport,
};

// stdout may be closed early (`workwrapped --json | head`): never panic on a broken
// pipe. These shadow std's print macros for this file and ignore write errors.
macro_rules! println {
    () => {{ let _ = writeln!(std::io::stdout()); }};
    ($($t:tt)*) => {{ let _ = writeln!(std::io::stdout(), $($t)*); }};
}
macro_rules! print {
    ($($t:tt)*) => {{ let _ = write!(std::io::stdout(), $($t)*); }};
}

/// Default scan budget for the zero-flag run. Deadline + 0.7 s grace + finalize/render
/// keeps the whole run around 8 s.
const QUICK_BUDGET_SECS: f64 = 7.0;

fn main() {
    let start = Instant::now();
    let cli = Cli::parse();
    let hook = cli.hook_template();
    let no_color = cli.no_color || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());

    let quick = match cli.command {
        None => true,
        Some(Commands::Scan) => cli.quick,
        Some(Commands::Demo) => false,
        Some(Commands::Hooks) => {
            print_hook_vars(&cli, hook.as_deref());
            return;
        }
    };

    let (report, html_out, loader) = if matches!(cli.command, Some(Commands::Demo)) {
        let mut report = build_demo_report(cli.year, cli.redact);
        finalize_report(&mut report, hook.as_deref());
        (report, cli.html_out.clone(), None)
    } else {
        let budget = cli
            .budget
            .or(quick.then_some(QUICK_BUDGET_SECS))
            .filter(|b| b.is_finite() && *b >= 0.0)
            .map(Duration::from_secs_f64);
        // Start the loader BEFORE source discovery so the terminal is never blank.
        let acts = ActId::enabled_list(&enabled_acts_from(&cli));
        let loader = Loader::start(
            LoaderMode::detect(cli.json, cli.no_color),
            &acts,
            start,
            budget,
            cli.year,
        );
        loader.set_phase(Some(if quick {
            "finding your repos, calendars & browser profiles…"
        } else {
            "warming up the scanners…"
        }));
        let config = build_scan_config(&cli, quick, budget.map(|b| start + b), hook);
        loader.set_phase(None);
        trace(start, "config + source discovery");
        let report = collect_wrapped_report_with_progress(&config, |e| loader.event(e));
        trace(start, "scan + finalize");
        // `--json` is for piping: no surprise deck in the cwd unless `-o` asks for one.
        let html_out = cli
            .html_out
            .clone()
            .or_else(|| (quick && !cli.json).then(|| default_output_path(cli.year)));
        (report, html_out, Some(loader))
    };

    let written = html_out.map(|path| write_html(&report, &path));
    trace(start, "html written");

    let punchline = punchline(&report);
    match loader {
        Some(loader) => loader.finish(&punchline, written.as_deref()),
        None => {
            if let (Some(path), false) = (&written, cli.json) {
                eprintln!("Wrote interactive story deck -> {}", path.display());
            }
        }
    }

    let should_open = if quick {
        !cli.no_open() && !cli.json
    } else {
        cli.open && !cli.no_open()
    };
    if let (Some(path), true) = (&written, should_open) {
        open_in_browser(path);
    }

    if cli.json {
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("error: failed to serialize report: {e}");
                std::process::exit(1);
            }
        }
    } else if quick && !cli.summary {
        let color = !no_color && std::io::stdout().is_terminal();
        print!("{}", render_recap(&report, written.as_deref(), color));
    } else {
        println!(
            "{}",
            render_summary(&report, no_color || !std::io::stdout().is_terminal())
        );
    }

    let _ = std::io::stdout().flush();
    trace(start, "done");
    let _ = std::io::stderr().flush();
    // Time-boxed scans may leave abandoned collector threads behind: exit now
    // instead of waiting on anything.
    std::process::exit(0);
}

/// `WORKWRAPPED_TRACE=1`: phase timings on stderr (for tuning the time budget).
fn trace(start: Instant, phase: &str) {
    if std::env::var_os("WORKWRAPPED_TRACE").is_some() {
        eprintln!("[trace] {:>6} ms  {phase}", start.elapsed().as_millis());
    }
}

fn enabled_acts_from(cli: &Cli) -> EnabledActs {
    if cli.acts.is_empty() {
        EnabledActs::default()
    } else {
        EnabledActs {
            laptop: cli.acts.contains(&ActChoice::Laptop),
            agents: cli.acts.contains(&ActChoice::Agents),
            graveyard: cli.acts.contains(&ActChoice::Graveyard),
            torture: cli.acts.contains(&ActChoice::Torture),
        }
    }
}

fn build_scan_config(
    cli: &Cli,
    quick: bool,
    deadline: Option<Instant>,
    hook: Option<String>,
) -> ScanConfig {
    let enabled_acts = enabled_acts_from(cli);
    let home = default_home_dir();
    let dev_roots = if cli.dev_roots.is_empty() && quick {
        discover_dev_roots(home.as_deref())
    } else {
        cli.dev_roots.clone()
    };
    let ics_paths = if cli.ics_paths.is_empty() && quick {
        discover_ics_files(home.as_deref(), None)
    } else {
        cli.ics_paths.clone()
    };
    ScanConfig {
        year: cli.year,
        dev_roots,
        ics_paths,
        browser_paths: cli.browser_paths.clone(),
        enabled_acts,
        redact: cli.redact,
        quick,
        deadline,
        hook_template: hook,
        ..ScanConfig::default()
    }
}

/// Writes the deck; on failure (e.g. read-only cwd) falls back to the home folder.
/// Returns the absolute path actually written.
fn write_html(report: &WrappedReport, path: &Path) -> PathBuf {
    let html = render_html(report);
    let try_write = |p: &Path| -> std::io::Result<()> {
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        // Write a temp file next to the target and rename it into place: a pre-planted
        // symlink at the target is replaced, never written through.
        let dir = match p.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let mut tmp = tempfile::Builder::new()
            .prefix(".workwrapped-")
            .suffix(".tmp")
            .tempfile_in(&dir)?;
        std::io::Write::write_all(&mut tmp, html.as_bytes())?;
        tmp.persist(p).map(|_| ()).map_err(|e| e.error)
    };
    match try_write(path) {
        Ok(()) => absolute(path),
        Err(e) => {
            let fallback = default_home_dir().map(|h| {
                h.join(
                    path.file_name()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| format!("workwrapped-{}.html", report.year).into()),
                )
            });
            if let Some(fb) = fallback.filter(|fb| fb != path) {
                if try_write(&fb).is_ok() {
                    eprintln!(
                        "note: couldn't write {} ({e}); wrote {} instead",
                        path.display(),
                        fb.display()
                    );
                    return absolute(&fb);
                }
            }
            eprintln!(
                "error: failed to write HTML report to {}: {e}",
                path.display()
            );
            std::process::exit(1);
        }
    }
}

fn absolute(path: &Path) -> PathBuf {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => abs,
    }
}

/// `./workwrapped-<year>.html` when the current folder is writable and not a system
/// folder, else `~/workwrapped-<year>.html`.
fn default_output_path(year: i32) -> PathBuf {
    let name = format!("workwrapped-{year}.html");
    if let Ok(cwd) = std::env::current_dir() {
        if !is_system_dir(&cwd) && dir_writable(&cwd) {
            return cwd.join(name);
        }
    }
    default_home_dir()
        .map(|h| h.join(&name))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".workwrapped-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn is_system_dir(dir: &Path) -> bool {
    if dir.parent().is_none() {
        return true; // filesystem / drive root
    }
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let d = norm(dir);
    let under = |base: &str| {
        let base = base.trim_end_matches('/');
        !base.is_empty() && (d == base || d.starts_with(&format!("{base}/")))
    };
    if cfg!(windows) {
        [
            "SystemRoot",
            "windir",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
        ]
        .iter()
        .filter_map(std::env::var_os)
        .any(|v| under(&norm(Path::new(&v))))
    } else {
        [
            "/bin",
            "/sbin",
            "/usr",
            "/etc",
            "/lib",
            "/boot",
            "/dev",
            "/proc",
            "/sys",
            "/system",
            "/library",
            "/applications",
        ]
        .iter()
        .any(|b| under(b))
    }
}

fn punchline(report: &WrappedReport) -> String {
    let f = &report.finale;
    let title = if f.archetype_title.is_empty() {
        "Unclassifiable".to_string()
    } else {
        f.archetype_title.clone()
    };
    let emoji = if f.archetype_emoji.is_empty() {
        String::new()
    } else {
        format!("{} ", f.archetype_emoji)
    };
    format!("Your {} is wrapped: {emoji}{title}", report.year)
}

/// Short stdout recap for the zero-flag run (the full one is `--summary` / `scan`).
fn render_recap(report: &WrappedReport, deck: Option<&Path>, color: bool) -> String {
    let (b, d, m, a, r) = if color {
        ("\x1b[1m", "\x1b[2m", "\x1b[95m", "\x1b[33m", "\x1b[0m")
    } else {
        ("", "", "", "", "")
    };
    let f = &report.finale;
    let mut out = String::new();
    out.push('\n');
    if !f.archetype_title.is_empty() {
        let emoji = if f.archetype_emoji.is_empty() {
            String::new()
        } else {
            format!("{} ", f.archetype_emoji)
        };
        out.push_str(&format!("  {b}{m}{emoji}{}{r}\n", f.archetype_title));
        if !f.archetype_subtitle.is_empty() {
            out.push_str(&format!("  {d}{}{r}\n", f.archetype_subtitle));
        }
    }
    if !f.hook.is_empty() {
        out.push_str(&format!("\n  {b}\"{}\"{r}\n", f.hook));
    }
    if !f.headline_stats.is_empty() {
        out.push('\n');
        for s in f.headline_stats.iter().take(5) {
            out.push_str(&format!("  {b}{:>12}{r}  {}\n", s.value, s.label));
        }
    }
    out.push_str(&format!(
        "\n  {d}Chaos score{r} {b}{}{r}/100   {d}Caffeine index{r} {b}{}{r}/100\n",
        f.chaos_score, f.caffeine_index
    ));
    if !report.partial_acts.is_empty() {
        out.push_str(&format!(
            "\n  {a}Time-boxed:{r} {} ran out of time. {d}Run{r} {b}workwrapped scan{r} {d}for the full, unhurried version.{r}\n",
            report.partial_acts.join(", ")
        ));
    }
    if let Some(path) = deck {
        out.push_str(&format!("\n  {d}Story deck:{r} {b}{}{r}\n", path.display()));
        if let Some(nudge) = workwrapped::summary::board_nudge(report) {
            out.push_str(&format!("  {b}{a}{nudge}{r}\n"));
        }
    }
    out.push_str(&format!(
        "  {d}Full terminal recap:{r} workwrapped --summary   {d}Custom cover line:{r} workwrapped hooks\n\n"
    ));
    out
}

/// `workwrapped hooks`: list template variables with demo values, and preview `--hook`.
fn print_hook_vars(cli: &Cli, hook: Option<&str>) {
    let mut demo = build_demo_report(cli.year, false);
    finalize_report(&mut demo, hook);
    let vars = &demo.finale.hook_vars;
    println!("Hook template variables (values shown from the demo report):\n");
    let names = workwrapped::archetype::hook_var_names();
    let w = names.iter().map(|k| k.len()).max().unwrap_or(0) + 2;
    for k in names {
        let v = vars.get(*k).map(String::as_str).unwrap_or("");
        println!("  {:<w$}  {v}", format!("{{{k}}}"));
    }
    println!();
    if let Some(h) = hook {
        println!("Your template:  {h}");
        println!("Demo preview:   {}", demo.finale.hook);
    } else {
        if !demo.finale.hook_template.is_empty() {
            println!("Auto-picked template: {}", demo.finale.hook_template);
            println!("Rendered:             {}", demo.finale.hook);
            println!();
        }
        println!("Use it:  workwrapped --hook \"You sent {{prompts}} prompts and said please {{polite_prompts}} times\"");
        println!("   or:   WORKWRAPPED_HOOK=\"...\" workwrapped");
        println!("Preview: workwrapped hooks --hook \"...\"");
    }
}

fn open_in_browser(path: &Path) {
    let abs = absolute(path);
    #[cfg(target_os = "windows")]
    {
        // ShellExecuteW, not `cmd /C start`: cmd would interpret &, | and %VAR% in the path.
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                op: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> *mut std::ffi::c_void;
        }
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let op = wide(std::ffi::OsStr::new("open"));
        let file = wide(abs.as_os_str());
        const SW_SHOWNORMAL: i32 = 1;
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(&abs).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let wsl = is_wsl();
        // On WSL the deck lives on the Linux side; Windows browsers need the
        // `\\wsl.localhost\...` form of the path.
        let windows_path = if wsl { wslpath_windows(&abs) } else { None };
        let opened = if wsl {
            run_opener("wslview", abs.as_os_str())
                || windows_path
                    .as_ref()
                    .is_some_and(|w| run_opener_ignoring_status("explorer.exe", w.as_ref()))
                || run_opener("xdg-open", abs.as_os_str())
        } else {
            run_opener("xdg-open", abs.as_os_str())
        };
        if !opened {
            eprintln!("couldn't open a browser — open: {}", abs.display());
            if let Some(w) = &windows_path {
                eprintln!("  from Windows: {w}");
            }
        } else if let Some(w) = &windows_path {
            eprintln!("Windows path: {w}");
        }
    }
}

/// Runs a browser opener with all stdio detached. True if it exited successfully, or
/// is still running after a few seconds (some `xdg-open` fallbacks run the browser in
/// the foreground; we leave it be rather than block on it).
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn run_opener(program: &str, arg: &std::ffi::OsStr) -> bool {
    spawn_opener(program, arg).is_some_and(|ok| ok)
}

/// `explorer.exe` exits 1 even when it opened the file: only "it ran" counts.
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn run_opener_ignoring_status(program: &str, arg: &std::ffi::OsStr) -> bool {
    spawn_opener(program, arg).is_some()
}

/// None = couldn't start it; Some(success-or-still-running).
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn spawn_opener(program: &str, arg: &std::ffi::OsStr) -> Option<bool> {
    let mut child = Command::new(program)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let give_up = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if Instant::now() < give_up => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => return Some(true),
            Err(_) => return Some(false),
        }
    }
}

/// Running under Windows Subsystem for Linux.
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn is_wsl() -> bool {
    std::env::var_os("WSL_DISTRO_NAME").is_some_and(|v| !v.is_empty())
        || Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists()
        || std::fs::read_to_string("/proc/version")
            .is_ok_and(|v| v.to_ascii_lowercase().contains("microsoft"))
}

/// `wslpath -w <path>`: the Windows view of a WSL path (`\\wsl.localhost\Distro\...`).
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn wslpath_windows(path: &Path) -> Option<String> {
    let out = Command::new("wslpath")
        .arg("-w")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}
