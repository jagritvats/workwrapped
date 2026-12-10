use crate::model::ScanConfig;
use chrono::{DateTime, Datelike, TimeZone, Utc};
use serde::Deserialize;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SQLITE_VISIT_LIMIT: usize = 500_000;
/// Quick mode keeps only the newest visits per profile (enough for every Act I/IV stat).
const SQLITE_VISIT_LIMIT_QUICK: usize = 120_000;
const SQLITE_BOOKMARK_LIMIT: usize = 100_000;
/// Default wall-clock budget for one SQLite helper process.
const SQLITE_QUERY_TIMEOUT_MS: u64 = 20_000;

/// Normalized browser visit event extracted from Chromium or Firefox/Safari SQLite DBs.
#[derive(Debug, Clone)]
pub struct BrowserVisit {
    pub browser: String,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub visited_at: DateTime<Utc>,
}

/// Normalized bookmark item extracted from Chromium JSON Bookmarks or Firefox `places.sqlite`.
#[derive(Debug, Clone)]
pub struct BookmarkItem {
    pub browser: String,
    pub url: String,
    pub title: String,
    pub added_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default)]
pub struct BrowserDump {
    pub browsers_found: Vec<String>,
    pub visits: Vec<BrowserVisit>,
    pub bookmarks: Vec<BookmarkItem>,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawSqliteRow {
    url: Option<String>,
    title: Option<String>,
    ts_utc: Option<i64>,
}

/// Collects browser visits and bookmarks for `config.year` across discovered or configured browsers.
/// Always copies SQLite files to a temporary directory before querying so running browsers are never locked.
pub fn collect_browser_dump(config: &ScanConfig) -> BrowserDump {
    let mut dump = BrowserDump::default();
    let targets = discover_browser_targets(config);
    if targets.is_empty() {
        dump.notes
            .push("No readable browser history databases discovered.".to_string());
        return dump;
    }

    let tmp_dir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => {
            dump.notes.push(format!(
                "Failed to create temp dir for browser DB copy: {e}"
            ));
            return dump;
        }
    };

    let total_targets = targets.len();
    let visit_limit = if config.quick {
        SQLITE_VISIT_LIMIT_QUICK
    } else {
        SQLITE_VISIT_LIMIT
    };
    // Profiles are independent (copy + one helper process each): read them in parallel,
    // a few at a time, and merge in discovery order so output stays deterministic.
    let tmp_root = tmp_dir.path().to_path_buf();
    let indexed: Vec<(usize, BrowserTarget)> = targets.into_iter().enumerate().collect();
    let mut partials: Vec<Option<BrowserDump>> = Vec::with_capacity(total_targets);
    for chunk in indexed.chunks(6) {
        let results: Vec<Option<BrowserDump>> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(idx, target)| {
                    let tmp_root = &tmp_root;
                    s.spawn(move || {
                        read_browser_target(*idx, target, tmp_root, config, visit_limit)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or(None))
                .collect()
        });
        partials.extend(results);
    }

    let mut skipped = 0usize;
    for part in partials {
        let Some(part) = part else {
            skipped += 1;
            continue;
        };
        for name in part.browsers_found {
            if !dump.browsers_found.contains(&name) {
                dump.browsers_found.push(name);
            }
        }
        dump.visits.extend(part.visits);
        dump.bookmarks.extend(part.bookmarks);
        dump.notes.extend(part.notes);
    }
    if skipped > 0 {
        dump.notes.push(format!(
            "time budget hit: read {} of {} browser profiles",
            total_targets - skipped,
            total_targets
        ));
    }

    dump
}

/// Reads one browser profile into a partial dump. `None` = skipped because time ran out.
fn read_browser_target(
    idx: usize,
    target: &BrowserTarget,
    tmp_root: &Path,
    config: &ScanConfig,
    visit_limit: usize,
) -> Option<BrowserDump> {
    if config.out_of_time() {
        return None;
    }
    let mut dump = BrowserDump::default();
    if let Some(ref bm_path) = target.bookmarks_path {
        if bm_path.is_file() {
            let bms = parse_chromium_bookmarks(&target.browser_name, bm_path);
            if !bms.is_empty() {
                dump.browsers_found.push(target.browser_name.clone());
                dump.bookmarks.extend(bms);
            }
        }
    }

    let Some(ref hist_path) = target.history_path else {
        return Some(dump);
    };
    if !hist_path.is_file() {
        return Some(dump);
    }
    let copy_path = tmp_root.join(format!(
        "hist_{idx}_{}.sqlite",
        sanitize_name(&target.browser_name)
    ));
    if std::fs::copy(hist_path, &copy_path).is_err() {
        dump.notes.push(crate::scrub::scrub_paths(&format!(
            "Could not copy locked browser DB for {} ({})",
            target.browser_name,
            hist_path.display()
        )));
        return Some(dump);
    }
    // Copy WAL/SHM sidecars if present so recent uncommitted visits are visible.
    for ext in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", hist_path.display(), ext));
        if sidecar.is_file() {
            let dst = PathBuf::from(format!("{}{}", copy_path.display(), ext));
            let _ = std::fs::copy(&sidecar, &dst);
        }
    }

    let timeout_ms = query_budget_ms(config)?;
    let mut visits_ok = false;
    match query_sqlite_visits(
        &copy_path,
        target.kind,
        config.year,
        visit_limit,
        timeout_ms,
    ) {
        Ok(rows) => {
            visits_ok = true;
            if !dump.browsers_found.contains(&target.browser_name) {
                dump.browsers_found.push(target.browser_name.clone());
            }
            for row in rows {
                let Some(url) = row.url else {
                    continue;
                };
                let Some(ts_utc) = row.ts_utc else {
                    continue;
                };
                if let Some(dt) = Utc.timestamp_opt(ts_utc, 0).single() {
                    if dt.year() == config.year {
                        let domain = extract_domain(&url);
                        if !domain.is_empty() {
                            dump.visits.push(BrowserVisit {
                                browser: target.browser_name.clone(),
                                url,
                                domain,
                                title: row.title.unwrap_or_default(),
                                visited_at: dt,
                            });
                        }
                    }
                }
            }
        }
        Err(msg) => {
            dump.notes.push(crate::scrub::scrub_paths(&format!(
                "Browser {} SQLite read skipped: {}",
                target.browser_name,
                first_line(&msg)
            )));
        }
    }

    if target.kind == BrowserDbKind::Firefox && !config.out_of_time() {
        let timeout_ms = query_budget_ms(config).unwrap_or(500);
        match query_firefox_bookmarks(&copy_path, &target.browser_name, timeout_ms) {
            Ok(bms) => {
                if !bms.is_empty() {
                    if !dump.browsers_found.contains(&target.browser_name) {
                        dump.browsers_found.push(target.browser_name.clone());
                    }
                    dump.bookmarks.extend(bms);
                }
            }
            Err(msg) => {
                if visits_ok {
                    dump.notes.push(crate::scrub::scrub_paths(&format!(
                        "Browser {} bookmarks read skipped: {}",
                        target.browser_name,
                        first_line(&msg)
                    )));
                }
            }
        }
    }
    Some(dump)
}

/// Time one SQLite helper may take: shorter in quick mode and never past the scan deadline.
fn query_budget_ms(config: &ScanConfig) -> Option<u64> {
    let mut ms = if config.quick {
        6_000
    } else {
        SQLITE_QUERY_TIMEOUT_MS
    };
    if let Some(left) = config.time_left() {
        let left_ms = left.as_millis() as u64;
        if left_ms < 300 {
            return None;
        }
        ms = ms.min(left_ms.saturating_sub(150));
    }
    Some(ms)
}

fn first_line(msg: &str) -> String {
    let line = msg
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    line.chars().take(160).collect()
}

/// Runs a command, killing it once `timeout_ms` passes. Returns (success, stdout, stderr).
fn output_with_timeout(
    cmd: &mut Command,
    timeout_ms: u64,
) -> std::io::Result<(bool, Vec<u8>, Vec<u8>)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_h = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_h = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait()? {
            Some(st) => break Some(st),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let out = out_h.join().unwrap_or_default();
    let mut err = err_h.join().unwrap_or_default();
    match status {
        Some(st) => Ok((st.success(), out, err)),
        None => {
            err.extend_from_slice(format!("timed out after {timeout_ms}ms").as_bytes());
            Ok((false, Vec::new(), err))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BrowserDbKind {
    Chromium,
    Firefox,
    Safari,
}

#[derive(Debug, Clone)]
struct BrowserTarget {
    browser_name: String,
    kind: BrowserDbKind,
    history_path: Option<PathBuf>,
    bookmarks_path: Option<PathBuf>,
}

fn discover_browser_targets(config: &ScanConfig) -> Vec<BrowserTarget> {
    let mut targets = Vec::new();
    let mut seen: HashSet<(BrowserDbKind, PathBuf)> = HashSet::new();

    if !config.browser_paths.is_empty() {
        for p in &config.browser_paths {
            if p.is_file() {
                let fname = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if fname == "bookmarks" {
                    let key = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                    if seen.insert((BrowserDbKind::Chromium, key)) {
                        targets.push(BrowserTarget {
                            browser_name: "Browser".to_string(),
                            kind: BrowserDbKind::Chromium,
                            history_path: None,
                            bookmarks_path: Some(p.clone()),
                        });
                    }
                    continue;
                }
                let (kind, name) = if fname.contains("places") {
                    (BrowserDbKind::Firefox, "Firefox".to_string())
                } else if fname.contains("safari") || fname == "history.db" {
                    (BrowserDbKind::Safari, "Safari".to_string())
                } else {
                    (BrowserDbKind::Chromium, "Browser".to_string())
                };
                let bookmarks = if kind == BrowserDbKind::Chromium {
                    p.parent()
                        .map(|d| d.join("Bookmarks"))
                        .filter(|b| b.is_file())
                } else {
                    None
                };
                let key = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                if seen.insert((kind, key)) {
                    targets.push(BrowserTarget {
                        browser_name: name,
                        kind,
                        history_path: Some(p.clone()),
                        bookmarks_path: bookmarks,
                    });
                }
            } else if p.is_dir() {
                collect_chromium_profiles("Chromium", p, &mut targets, &mut seen);
                collect_gecko_profiles("Firefox", p, &mut targets, &mut seen);
                let safari_db = p.join("History.db");
                if safari_db.is_file() {
                    let key =
                        std::fs::canonicalize(&safari_db).unwrap_or_else(|_| safari_db.clone());
                    if seen.insert((BrowserDbKind::Safari, key)) {
                        targets.push(BrowserTarget {
                            browser_name: "Safari".to_string(),
                            kind: BrowserDbKind::Safari,
                            history_path: Some(safari_db),
                            bookmarks_path: None,
                        });
                    }
                }
            }
        }
        return targets;
    }

    let Some(home) = config.resolved_home() else {
        return targets;
    };

    // Candidate Chromium-family profile roots across Windows, macOS, and Linux.
    let mut chromium_roots: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut gecko_roots: Vec<(&'static str, PathBuf)> = Vec::new();

    #[cfg(target_os = "windows")]
    {
        let local = if config.home_dir.is_some() {
            home.join("AppData").join("Local")
        } else {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Local"))
        };
        let roaming = if config.home_dir.is_some() {
            home.join("AppData").join("Roaming")
        } else {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"))
        };

        chromium_roots.push((
            "Chrome",
            local.join("Google").join("Chrome").join("User Data"),
        ));
        chromium_roots.push((
            "Chrome Beta",
            local.join("Google").join("Chrome Beta").join("User Data"),
        ));
        chromium_roots.push((
            "Chrome Canary",
            local.join("Google").join("Chrome SxS").join("User Data"),
        ));
        chromium_roots.push((
            "Edge",
            local.join("Microsoft").join("Edge").join("User Data"),
        ));
        chromium_roots.push((
            "Edge Beta",
            local.join("Microsoft").join("Edge Beta").join("User Data"),
        ));
        chromium_roots.push((
            "Brave",
            local
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
        ));
        chromium_roots.push(("Vivaldi", local.join("Vivaldi").join("User Data")));
        chromium_roots.push(("Opera", roaming.join("Opera Software").join("Opera Stable")));
        chromium_roots.push((
            "Opera GX",
            roaming.join("Opera Software").join("Opera GX Stable"),
        ));
        collect_arc_uwp_roots(&local.join("Packages"), &mut chromium_roots);

        gecko_roots.push((
            "Firefox",
            roaming.join("Mozilla").join("Firefox").join("Profiles"),
        ));
        gecko_roots.push(("Zen", roaming.join("zen").join("Profiles")));
        gecko_roots.push(("LibreWolf", roaming.join("librewolf").join("Profiles")));
        gecko_roots.push(("Floorp", roaming.join("Floorp").join("Profiles")));
    }

    #[cfg(target_os = "macos")]
    {
        let app_sup = home.join("Library").join("Application Support");
        chromium_roots.push(("Chrome", app_sup.join("Google").join("Chrome")));
        chromium_roots.push((
            "Chrome Canary",
            app_sup.join("Google").join("Chrome Canary"),
        ));
        chromium_roots.push(("Arc", app_sup.join("Arc").join("User Data")));
        chromium_roots.push(("Brave", app_sup.join("BraveSoftware").join("Brave-Browser")));
        chromium_roots.push(("Edge", app_sup.join("Microsoft Edge")));
        chromium_roots.push(("Vivaldi", app_sup.join("Vivaldi")));
        chromium_roots.push(("Opera", app_sup.join("com.operasoftware.Opera")));
        chromium_roots.push(("Opera GX", app_sup.join("com.operasoftware.OperaGX")));
        chromium_roots.push(("Chromium", app_sup.join("Chromium")));

        collect_orion_profiles(&app_sup.join("Orion"), &mut targets, &mut seen);

        let safari_db = home.join("Library").join("Safari").join("History.db");
        if safari_db.is_file() {
            let key = std::fs::canonicalize(&safari_db).unwrap_or_else(|_| safari_db.clone());
            if seen.insert((BrowserDbKind::Safari, key)) {
                targets.push(BrowserTarget {
                    browser_name: "Safari".to_string(),
                    kind: BrowserDbKind::Safari,
                    history_path: Some(safari_db),
                    bookmarks_path: None,
                });
            }
        }

        gecko_roots.push(("Firefox", app_sup.join("Firefox").join("Profiles")));
        gecko_roots.push(("Zen", app_sup.join("zen").join("Profiles")));
        gecko_roots.push(("LibreWolf", app_sup.join("LibreWolf").join("Profiles")));
        gecko_roots.push(("Floorp", app_sup.join("Floorp").join("Profiles")));
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let cfg = if config.home_dir.is_some() {
            home.join(".config")
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"))
        };

        chromium_roots.push(("Chrome", cfg.join("google-chrome")));
        chromium_roots.push(("Chromium", cfg.join("chromium")));
        chromium_roots.push(("Brave", cfg.join("BraveSoftware").join("Brave-Browser")));
        chromium_roots.push(("Edge", cfg.join("microsoft-edge")));
        chromium_roots.push(("Vivaldi", cfg.join("vivaldi")));
        chromium_roots.push(("Opera", cfg.join("opera")));
        chromium_roots.push(("Thorium", cfg.join("thorium")));

        // Flatpak Chromium-family browsers
        chromium_roots.push((
            "Chrome",
            home.join(".var")
                .join("app")
                .join("com.google.Chrome")
                .join("config")
                .join("google-chrome"),
        ));
        chromium_roots.push((
            "Brave",
            home.join(".var")
                .join("app")
                .join("com.brave.Browser")
                .join("config")
                .join("BraveSoftware")
                .join("Brave-Browser"),
        ));
        // Snap Chromium
        chromium_roots.push((
            "Chromium",
            home.join("snap")
                .join("chromium")
                .join("common")
                .join("chromium"),
        ));

        // Native Gecko browsers
        gecko_roots.push(("Firefox", home.join(".mozilla").join("firefox")));
        gecko_roots.push(("Zen", home.join(".zen")));
        gecko_roots.push(("LibreWolf", home.join(".librewolf")));
        gecko_roots.push(("Floorp", home.join(".floorp")));

        // Flatpak & Snap Gecko browsers
        gecko_roots.push((
            "Firefox",
            home.join(".var")
                .join("app")
                .join("org.mozilla.firefox")
                .join(".mozilla")
                .join("firefox"),
        ));
        gecko_roots.push((
            "Zen",
            home.join(".var")
                .join("app")
                .join("io.github.zen_browser.zen")
                .join(".zen"),
        ));
        gecko_roots.push((
            "Firefox",
            home.join("snap")
                .join("firefox")
                .join("common")
                .join(".mozilla")
                .join("firefox"),
        ));
    }

    for (name, root) in chromium_roots {
        collect_chromium_profiles(name, &root, &mut targets, &mut seen);
    }

    for (name, root) in gecko_roots {
        collect_gecko_profiles(name, &root, &mut targets, &mut seen);
    }

    targets
}

#[cfg(any(target_os = "windows", test))]
fn collect_arc_uwp_roots(packages_dir: &Path, chromium_roots: &mut Vec<(&'static str, PathBuf)>) {
    if !packages_dir.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(packages_dir) {
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name().and_then(|s| s.to_str()).is_some_and(|name| {
                        name.to_ascii_lowercase()
                            .starts_with("thebrowsercompany.arc_")
                    })
            })
            .collect();
        matches.sort();
        for pkg in matches {
            chromium_roots.push((
                "Arc",
                pkg.join("LocalCache")
                    .join("Local")
                    .join("Arc")
                    .join("User Data"),
            ));
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn collect_orion_profiles(
    root: &Path,
    targets: &mut Vec<BrowserTarget>,
    seen: &mut HashSet<(BrowserDbKind, PathBuf)>,
) {
    if !root.is_dir() {
        return;
    }
    let mut candidates = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();
        candidates.extend(subdirs);
    }

    for prof in candidates {
        for fname in ["history", "History.db"] {
            let db = prof.join(fname);
            if !db.is_file() {
                continue;
            }
            let key = std::fs::canonicalize(&db).unwrap_or_else(|_| db.clone());
            if !seen.insert((BrowserDbKind::Safari, key)) {
                continue;
            }
            targets.push(BrowserTarget {
                browser_name: "Orion".to_string(),
                kind: BrowserDbKind::Safari,
                history_path: Some(db),
                bookmarks_path: None,
            });
        }
    }
}

/// Discovers Chromium profiles under `root`: checks `root` itself (for Opera / Opera GX / flat roots)
/// plus every immediate subdirectory containing a `History` or `Bookmarks` file.
fn collect_chromium_profiles(
    browser_name: &str,
    root: &Path,
    targets: &mut Vec<BrowserTarget>,
    seen: &mut HashSet<(BrowserDbKind, PathBuf)>,
) {
    if !root.is_dir() {
        return;
    }

    let mut candidates = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();
        candidates.extend(subdirs);
    }

    for prof in candidates {
        let hist = prof.join("History");
        let bm = prof.join("Bookmarks");
        let has_hist = hist.is_file();
        let has_bm = bm.is_file();
        if !has_hist && !has_bm {
            continue;
        }
        let key = std::fs::canonicalize(&prof).unwrap_or_else(|_| prof.clone());
        if !seen.insert((BrowserDbKind::Chromium, key)) {
            continue;
        }
        targets.push(BrowserTarget {
            browser_name: browser_name.to_string(),
            kind: BrowserDbKind::Chromium,
            history_path: has_hist.then_some(hist),
            bookmarks_path: has_bm.then_some(bm),
        });
    }
}

/// Discovers Gecko (Firefox, Zen, LibreWolf, Floorp) profiles containing `places.sqlite`.
fn collect_gecko_profiles(
    browser_name: &str,
    root: &Path,
    targets: &mut Vec<BrowserTarget>,
    seen: &mut HashSet<(BrowserDbKind, PathBuf)>,
) {
    if !root.is_dir() {
        return;
    }

    let mut candidates = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();
        candidates.extend(subdirs);
    }

    for prof in candidates {
        let places = prof.join("places.sqlite");
        if !places.is_file() {
            continue;
        }
        let key = std::fs::canonicalize(&places).unwrap_or_else(|_| places.clone());
        if !seen.insert((BrowserDbKind::Firefox, key)) {
            continue;
        }
        targets.push(BrowserTarget {
            browser_name: browser_name.to_string(),
            kind: BrowserDbKind::Firefox,
            history_path: Some(places),
            bookmarks_path: None,
        });
    }
}

/// Queries SQLite visits cleanly via Python's built-in `sqlite3` or `sqlite3` CLI (`-json`).
fn query_sqlite_visits(
    db_path: &Path,
    kind: BrowserDbKind,
    year: i32,
    limit: usize,
    timeout_ms: u64,
) -> Result<Vec<RawSqliteRow>, String> {
    let start_ts = Utc
        .with_ymd_and_hms(year, 1, 1, 0, 0, 0)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or(0);
    let end_ts = Utc
        .with_ymd_and_hms(year + 1, 1, 1, 0, 0, 0)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or(i64::MAX);

    let sql = match kind {
        BrowserDbKind::Chromium => {
            // Chromium WebKit epoch: microseconds since 1601-01-01 (offset 11644473600s from Unix epoch).
            let c_start = start_ts
                .saturating_add(11_644_473_600)
                .saturating_mul(1_000_000);
            let c_end = end_ts
                .saturating_add(11_644_473_600)
                .saturating_mul(1_000_000);
            format!(
                "SELECT u.url AS url, COALESCE(u.title, '') AS title, \
                 CAST((v.visit_time / 1000000) - 11644473600 AS INTEGER) AS ts_utc \
                 FROM visits v JOIN urls u ON v.url = u.id \
                 WHERE v.visit_time >= {c_start} AND v.visit_time < {c_end} \
                 ORDER BY v.visit_time DESC LIMIT {limit}"
            )
        }
        BrowserDbKind::Firefox => {
            // Firefox PRTime: microseconds since Unix epoch.
            let f_start = start_ts.saturating_mul(1_000_000);
            let f_end = end_ts.saturating_mul(1_000_000);
            format!(
                "SELECT p.url AS url, COALESCE(p.title, '') AS title, \
                 CAST(v.visit_date / 1000000 AS INTEGER) AS ts_utc \
                 FROM moz_historyvisits v JOIN moz_places p ON v.place_id = p.id \
                 WHERE v.visit_date >= {f_start} AND v.visit_date < {f_end} \
                 ORDER BY v.visit_date DESC LIMIT {limit}"
            )
        }
        BrowserDbKind::Safari => {
            // Safari CoreData epoch: seconds since 2001-01-01 (offset 978307200s from Unix epoch).
            let s_start = start_ts.saturating_sub(978_307_200);
            let s_end = end_ts.saturating_sub(978_307_200);
            format!(
                "SELECT i.url AS url, COALESCE(v.title, '') AS title, \
                 CAST(v.visit_time + 978307200 AS INTEGER) AS ts_utc \
                 FROM history_visits v JOIN history_items i ON v.history_item = i.id \
                 WHERE v.visit_time >= {s_start} AND v.visit_time < {s_end} \
                 ORDER BY v.visit_time DESC LIMIT {limit}"
            )
        }
    };

    run_sqlite_query(db_path, &sql, timeout_ms)
}

/// Extracts bookmarks from Firefox/Gecko `places.sqlite` (`moz_bookmarks JOIN moz_places`),
/// converting `dateAdded` (microseconds since Unix epoch) to `DateTime<Utc>`.
fn query_firefox_bookmarks(
    db_path: &Path,
    browser: &str,
    timeout_ms: u64,
) -> Result<Vec<BookmarkItem>, String> {
    let sql = format!(
        "SELECT p.url AS url, \
         COALESCE(NULLIF(b.title, ''), p.title, '') AS title, \
         CASE WHEN b.dateAdded IS NOT NULL AND b.dateAdded > 0 \
              THEN CAST(b.dateAdded / 1000000 AS INTEGER) \
              ELSE NULL END AS ts_utc \
         FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id \
         WHERE COALESCE(b.type, 1) = 1 \
           AND p.url IS NOT NULL \
           AND p.url NOT LIKE 'place:%' \
         ORDER BY b.dateAdded DESC LIMIT {SQLITE_BOOKMARK_LIMIT}"
    );

    let rows = run_sqlite_query(db_path, &sql, timeout_ms)?;
    let mut bookmarks = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(url) = row.url else {
            continue;
        };
        if url.trim().is_empty() {
            continue;
        }
        let added_at = row
            .ts_utc
            .filter(|&ts| ts > 0)
            .and_then(|ts| Utc.timestamp_opt(ts, 0).single());
        bookmarks.push(BookmarkItem {
            browser: browser.to_string(),
            url,
            title: row.title.unwrap_or_default(),
            added_at,
        });
    }
    Ok(bookmarks)
}

fn run_sqlite_query(
    db_path: &Path,
    sql: &str,
    timeout_ms: u64,
) -> Result<Vec<RawSqliteRow>, String> {
    let started = Instant::now();
    let remaining =
        |started: Instant| timeout_ms.saturating_sub(started.elapsed().as_millis() as u64);
    let py_script = r#"
import json, pathlib, sqlite3, sys
db_path, sql = sys.argv[1], sys.argv[2]
try:
    uri = pathlib.Path(db_path).resolve().as_uri() + "?mode=ro"
    conn = sqlite3.connect(uri, uri=True)
except Exception:
    conn = sqlite3.connect(db_path)
cur = conn.cursor()
rows = []
for url, title, ts in cur.execute(sql):
    if not url:
        continue
    url_s = url.decode("utf-8", "replace") if isinstance(url, bytes) else str(url)
    if title is None:
        title_s = ""
    elif isinstance(title, bytes):
        title_s = title.decode("utf-8", "replace")
    else:
        title_s = str(title)
    ts_val = int(ts) if ts is not None else None
    rows.append({"url": url_s, "title": title_s, "ts_utc": ts_val})
conn.close()
print(json.dumps(rows))
"#;

    let py_candidates: &[&str] = if cfg!(target_os = "windows") {
        &["python", "python3", "py"]
    } else {
        &["python3", "python", "py"]
    };

    let mut last_err = String::from("no python or sqlite3 CLI available");

    // macOS ships sqlite3 (with -json) but its /usr/bin/python3 is a stub that pops an
    // "install Command Line Developer Tools" dialog on machines without them: try sqlite3 first.
    if cfg!(target_os = "macos") {
        match output_with_timeout(
            Command::new("sqlite3")
                .current_dir(std::env::temp_dir())
                .arg("-readonly")
                .arg("-json")
                .arg(db_path)
                .arg(sql),
            remaining(started).max(1),
        ) {
            Ok((true, stdout, _)) => {
                return parse_sqlite_json_rows(&String::from_utf8_lossy(&stdout));
            }
            Ok((false, _, stderr)) => {
                let stderr = String::from_utf8_lossy(&stderr).trim().to_string();
                if !stderr.is_empty() {
                    last_err = stderr;
                }
            }
            Err(e) => last_err = e.to_string(),
        }
    }

    for bin in py_candidates {
        let left = remaining(started);
        if left == 0 {
            return Err(format!("SQLite helper timed out after {timeout_ms}ms"));
        }
        let out = output_with_timeout(
            // -I: isolated mode. Without it, `-c` puts the cwd first on sys.path, so a
            // json.py / sqlite3.py in the folder the user runs us from would be imported.
            Command::new(bin)
                .current_dir(std::env::temp_dir())
                .arg("-I")
                .arg("-c")
                .arg(py_script)
                .arg(db_path)
                .arg(sql),
            left,
        );
        match out {
            Ok((true, stdout, _)) => {
                let text = String::from_utf8_lossy(&stdout);
                return parse_sqlite_json_rows(&text);
            }
            Ok((false, _, stderr)) => {
                let stderr = String::from_utf8_lossy(&stderr).trim().to_string();
                if !stderr.is_empty() {
                    if stderr.contains("OperationalError")
                        || stderr.contains("DatabaseError")
                        || stderr.contains("timed out after")
                    {
                        return Err(stderr);
                    }
                    last_err = stderr;
                }
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    // Fallback to `sqlite3` CLI (`-readonly -json`) if Python isn't installed.
    match output_with_timeout(
        Command::new("sqlite3")
            .current_dir(std::env::temp_dir())
            .arg("-readonly")
            .arg("-json")
            .arg(db_path)
            .arg(sql),
        remaining(started).max(1),
    ) {
        Ok((true, stdout, _)) => {
            let text = String::from_utf8_lossy(&stdout);
            return parse_sqlite_json_rows(&text);
        }
        Ok((false, _, stderr)) => {
            let stderr = String::from_utf8_lossy(&stderr).trim().to_string();
            if !stderr.is_empty() {
                last_err = stderr;
            }
        }
        Err(e) => {
            last_err = format!("{last_err}; sqlite3 CLI fallback failed: {e}");
        }
    }

    Err(last_err)
}

fn parse_sqlite_json_rows(text: &str) -> Result<Vec<RawSqliteRow>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<RawSqliteRow>>(trimmed)
        .map_err(|e| format!("JSON parse error from sqlite helper: {e}"))
}

fn parse_chromium_bookmarks(browser: &str, path: &Path) -> Vec<BookmarkItem> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&content) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(roots) = root.get("roots").and_then(|v| v.as_object()) {
        for val in roots.values() {
            walk_bookmark_node(browser, val, &mut out);
        }
    }
    out
}

fn walk_bookmark_node(browser: &str, node: &serde_json::Value, out: &mut Vec<BookmarkItem>) {
    if let Some(obj) = node.as_object() {
        let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "url" {
            if let Some(url) = obj.get("url").and_then(|v| v.as_str()) {
                let title = obj
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let added_at = obj
                    .get("date_added")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<i64>().ok())
                    .and_then(|micros| {
                        let unix_s = (micros / 1_000_000) - 11_644_473_600;
                        Utc.timestamp_opt(unix_s, 0).single()
                    });
                out.push(BookmarkItem {
                    browser: browser.to_string(),
                    url: url.to_string(),
                    title,
                    added_at,
                });
            }
        }
        if let Some(children) = obj.get("children").and_then(|v| v.as_array()) {
            for child in children {
                walk_bookmark_node(browser, child, out);
            }
        }
    }
}

pub fn extract_domain(url: &str) -> String {
    let trimmed = url.trim();
    let after_scheme = match trimmed.split_once("://") {
        Some((scheme, rest)) => {
            let scheme_lower = scheme.to_ascii_lowercase();
            if matches!(
                scheme_lower.as_str(),
                "chrome"
                    | "edge"
                    | "about"
                    | "file"
                    | "data"
                    | "javascript"
                    | "chrome-extension"
                    | "chrome-search"
                    | "moz-extension"
                    | "safari-extension"
                    | "brave"
                    | "opera"
                    | "vivaldi"
                    | "arc"
                    | "place"
                    | "devtools"
                    | "blob"
                    | "view-source"
            ) {
                return String::new();
            }
            rest
        }
        None => return String::new(),
    };
    let host_port = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(host_port)
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn extracts_clean_domains() {
        assert_eq!(
            extract_domain("https://www.linkedin.com/jobs/view/123"),
            "linkedin.com"
        );
        assert_eq!(
            extract_domain("https://boards.greenhouse.io/openai"),
            "boards.greenhouse.io"
        );
        assert_eq!(extract_domain("http://localhost:3000/test"), "localhost");
        assert_eq!(extract_domain("chrome://settings"), "");
        assert_eq!(extract_domain("moz-extension://abc-123/popup.html"), "");
    }

    #[test]
    fn parses_sqlite_json_rows_including_empty_and_nulls() {
        assert!(parse_sqlite_json_rows("").unwrap().is_empty());
        assert!(parse_sqlite_json_rows("   \n\t ").unwrap().is_empty());

        let rows = parse_sqlite_json_rows(
            r#"[
                {"url": "https://example.com", "title": "Example", "ts_utc": 1773144000},
                {"url": "https://rust-lang.org", "title": null, "ts_utc": null}
            ]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url.as_deref(), Some("https://example.com"));
        assert_eq!(rows[0].title.as_deref(), Some("Example"));
        assert_eq!(rows[0].ts_utc, Some(1773144000));
        assert_eq!(rows[1].title, None);
        assert_eq!(rows[1].ts_utc, None);
    }

    #[test]
    fn discovers_multi_profile_chromium_opera_arc_and_orion() {
        let tmp = tempdir().unwrap();

        // Standard Chromium User Data with Default, Profile 1, custom "Work", and a cache dir
        let chrome_root = tmp.path().join("Chrome").join("User Data");
        fs::create_dir_all(chrome_root.join("Default")).unwrap();
        fs::create_dir_all(chrome_root.join("Profile 1")).unwrap();
        fs::create_dir_all(chrome_root.join("Work")).unwrap();
        fs::create_dir_all(chrome_root.join("BookmarksOnly")).unwrap();
        fs::create_dir_all(chrome_root.join("ShaderCache")).unwrap();

        fs::write(chrome_root.join("Default").join("History"), b"stub").unwrap();
        fs::write(chrome_root.join("Profile 1").join("History"), b"stub").unwrap();
        fs::write(chrome_root.join("Work").join("History"), b"stub").unwrap();
        fs::write(chrome_root.join("Work").join("Bookmarks"), b"{}").unwrap();
        fs::write(chrome_root.join("BookmarksOnly").join("Bookmarks"), b"{}").unwrap();
        fs::write(chrome_root.join("ShaderCache").join("cache.bin"), b"stub").unwrap();

        // Opera flat root (History + Bookmarks directly in root dir)
        let opera_root = tmp.path().join("Opera Stable");
        fs::create_dir_all(&opera_root).unwrap();
        fs::write(opera_root.join("History"), b"stub").unwrap();
        fs::write(opera_root.join("Bookmarks"), b"{}").unwrap();

        // Arc UWP Packages layout
        let packages = tmp.path().join("Packages");
        let arc_default = packages
            .join("TheBrowserCompany.Arc_ttt1ap7aakyb4")
            .join("LocalCache")
            .join("Local")
            .join("Arc")
            .join("User Data")
            .join("Default");
        fs::create_dir_all(&arc_default).unwrap();
        fs::write(arc_default.join("History"), b"stub").unwrap();

        // Orion macOS layout
        let orion_root = tmp.path().join("Orion");
        fs::create_dir_all(orion_root.join("Defaults")).unwrap();
        fs::write(orion_root.join("Defaults").join("history"), b"stub").unwrap();

        let mut targets = Vec::new();
        let mut seen = HashSet::new();

        collect_chromium_profiles("Chrome", &chrome_root, &mut targets, &mut seen);
        // Calling twice should not duplicate profiles
        collect_chromium_profiles("Chrome", &chrome_root, &mut targets, &mut seen);
        collect_chromium_profiles("Opera", &opera_root, &mut targets, &mut seen);

        let mut arc_roots = Vec::new();
        collect_arc_uwp_roots(&packages, &mut arc_roots);
        assert_eq!(arc_roots.len(), 1);
        for (name, root) in arc_roots {
            collect_chromium_profiles(name, &root, &mut targets, &mut seen);
        }

        collect_orion_profiles(&orion_root, &mut targets, &mut seen);

        let chrome_targets: Vec<&BrowserTarget> = targets
            .iter()
            .filter(|t| t.browser_name == "Chrome")
            .collect();
        assert_eq!(chrome_targets.len(), 4);
        assert!(chrome_targets.iter().any(|t| {
            t.history_path.as_ref().is_some_and(|p| {
                p.parent()
                    .and_then(|d| d.file_name())
                    .and_then(|s| s.to_str())
                    == Some("Work")
            }) && t.bookmarks_path.is_some()
        }));
        assert!(chrome_targets
            .iter()
            .any(|t| { t.history_path.is_none() && t.bookmarks_path.is_some() }));

        assert_eq!(
            targets.iter().filter(|t| t.browser_name == "Opera").count(),
            1
        );
        assert_eq!(
            targets.iter().filter(|t| t.browser_name == "Arc").count(),
            1
        );
        assert_eq!(
            targets.iter().filter(|t| t.browser_name == "Orion").count(),
            1
        );
    }

    fn create_test_sqlite_db(db_path: &Path, sql_script: &str) -> bool {
        let py_create = r#"
import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
conn.executescript(sys.argv[2])
conn.commit()
conn.close()
"#;
        let py_candidates: &[&str] = if cfg!(target_os = "windows") {
            &["python", "python3", "py"]
        } else {
            &["python3", "python", "py"]
        };
        for bin in py_candidates {
            if let Ok(o) = Command::new(bin)
                .arg("-c")
                .arg(py_create)
                .arg(db_path)
                .arg(sql_script)
                .output()
            {
                if o.status.success() {
                    return true;
                }
            }
        }
        if let Ok(o) = Command::new("sqlite3")
            .arg(db_path)
            .arg(sql_script)
            .output()
        {
            if o.status.success() {
                return true;
            }
        }
        false
    }

    #[test]
    fn extracts_firefox_visits_and_moz_bookmarks() {
        let tmp = tempdir().unwrap();
        let places = tmp.path().join("places.sqlite");

        // 2026-04-15T10:30:00Z in Unix seconds and PRTime microseconds
        let visit_ts = Utc
            .with_ymd_and_hms(2026, 4, 15, 10, 30, 0)
            .single()
            .unwrap()
            .timestamp();
        let visit_us = visit_ts * 1_000_000;

        let bm_ts = Utc
            .with_ymd_and_hms(2026, 3, 10, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let bm_us = bm_ts * 1_000_000;

        let schema_and_seed = format!(
            "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
             CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, place_id INTEGER, visit_date INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, title TEXT, dateAdded INTEGER);
             INSERT INTO moz_places (id, url, title) VALUES
               (1, 'https://doc.rust-lang.org/book/', 'The Rust Book'),
               (2, 'https://tokio.rs/tokio/tutorial', 'Tokio Tutorial'),
               (3, 'place:sort=8&maxResults=10', 'Most Visited');
             INSERT INTO moz_historyvisits (id, place_id, visit_date) VALUES
               (1, 1, {visit_us});
             INSERT INTO moz_bookmarks (id, type, fk, title, dateAdded) VALUES
               (1, 1, 1, 'Custom Rust Bookmark', {bm_us}),
               (2, 1, 2, '', {bm_us}),
               (3, 2, NULL, 'Bookmarks Folder', {bm_us}),
               (4, 1, 3, 'Most Visited', {bm_us});"
        );

        if !create_test_sqlite_db(&places, &schema_and_seed) {
            // Skip if test environment has neither Python nor sqlite3 CLI installed.
            return;
        }

        let config = ScanConfig {
            year: 2026,
            browser_paths: vec![places],
            ..ScanConfig::default()
        };

        let dump = collect_browser_dump(&config);
        assert_eq!(dump.browsers_found, vec!["Firefox"]);
        assert_eq!(dump.visits.len(), 1);
        assert_eq!(dump.visits[0].domain, "doc.rust-lang.org");
        assert_eq!(dump.visits[0].visited_at.timestamp(), visit_ts);

        assert_eq!(dump.bookmarks.len(), 2);
        let custom_bm = dump
            .bookmarks
            .iter()
            .find(|b| b.url == "https://doc.rust-lang.org/book/")
            .expect("expected Rust Book bookmark");
        assert_eq!(custom_bm.browser, "Firefox");
        assert_eq!(custom_bm.title, "Custom Rust Bookmark");
        assert_eq!(custom_bm.added_at.map(|d| d.timestamp()), Some(bm_ts));

        let fallback_title_bm = dump
            .bookmarks
            .iter()
            .find(|b| b.url == "https://tokio.rs/tokio/tutorial")
            .expect("expected Tokio bookmark with fallback title");
        assert_eq!(fallback_title_bm.title, "Tokio Tutorial");
        assert_eq!(
            fallback_title_bm.added_at.map(|d| d.timestamp()),
            Some(bm_ts)
        );
    }

    #[test]
    fn sqlite_budget_and_timeout_are_enforced() {
        let past = ScanConfig {
            deadline: Some(std::time::Instant::now()),
            ..ScanConfig::default()
        };
        assert!(query_budget_ms(&past).is_none());
        let quick = ScanConfig {
            quick: true,
            ..ScanConfig::default()
        };
        assert_eq!(query_budget_ms(&quick), Some(6_000));

        let mut cmd = if cfg!(target_os = "windows") {
            let mut c = Command::new("ping");
            c.args(["-n", "6", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("5");
            c
        };
        let started = std::time::Instant::now();
        if let Ok((ok, _, err)) = output_with_timeout(&mut cmd, 300) {
            assert!(!ok);
            assert!(String::from_utf8_lossy(&err).contains("timed out"));
        }
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn dump_returns_partial_when_out_of_time() {
        let tmp = tempfile::tempdir().unwrap();
        let hist = tmp.path().join("History");
        std::fs::write(&hist, b"not really sqlite").unwrap();
        let config = ScanConfig {
            home_dir: Some(tmp.path().to_path_buf()),
            browser_paths: vec![hist],
            deadline: Some(std::time::Instant::now()),
            ..ScanConfig::default()
        };
        let dump = collect_browser_dump(&config);
        assert!(dump.visits.is_empty());
    }
}
