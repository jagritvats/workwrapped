use crate::collectors::browser_db::{extract_domain, BrowserDump};
use crate::model::{LaptopAct, NamedCount, ScanConfig, ShameFile};
use crate::scrub::{scrub_all, scrub_paths};
use crate::text::{group, plural};
use chrono::{DateTime, Datelike, Duration, Local, Timelike, Utc, Weekday};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

const TOP_JOB_SITES_LIMIT: usize = 5;
const TOP_SHOPPING_SITES_LIMIT: usize = 5;
const TOP_DOMAINS_LIMIT: usize = 8;
const BOOKMARK_SAMPLE_LIMIT: usize = 6;
const SHAME_FILES_LIMIT: usize = 6;
const MAX_SCAN_DEPTH: usize = 2;
/// Max filesystem entries visited across Downloads/Desktop (and again across screenshot dirs).
const MAX_WALK_ENTRIES: usize = 60_000;
const MAX_WALK_ENTRIES_QUICK: usize = 6_000;

const JOB_DOMAINS: &[&str] = &[
    "greenhouse.io",
    "lever.co",
    "ashbyhq.com",
    "wellfound.com",
    "indeed.com",
    "glassdoor.com",
    "levels.fyi",
    "teamblind.com",
    "workatastartup.com",
    "naukri.com",
    "instahyre.com",
];

const SHOPPING_DOMAINS: &[&str] = &[
    "flipkart.com",
    "myntra.com",
    "ebay.com",
    "etsy.com",
    "target.com",
    "walmart.com",
    "swiggy.com",
    "zomato.com",
    "doordash.com",
    "ubereats.com",
    "instacart.com",
    "blinkit.com",
    "zeptonow.com",
    "aliexpress.com",
    "shopify.com",
];

const SCREENSHOT_KEYWORDS: &[&str] = &[
    "screenshot",
    "screen shot",
    "screen_shot",
    "snip",
    "capture",
    "cleanshot",
    "flameshot",
    "shottr",
    "greenshot",
    "lightshot",
    "sharex",
];

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];
const INSTALLER_EXTENSIONS: &[&str] = &["exe", "msi", "dmg", "pkg", "deb", "rpm", "appimage"];

/// Collects Act I ("Laptop & Browser Forensics") from pre-dumped browser data plus
/// shallow Downloads, Desktop, and Screenshots filesystem archaeology.
pub fn collect_laptop_act(config: &ScanConfig, browser_dump: &BrowserDump) -> LaptopAct {
    let mut act = LaptopAct {
        browsers_scanned: browser_dump.browsers_found.clone(),
        hourly_activity: vec![0u64; 24],
        notes: browser_dump.notes.clone(),
        ..LaptopAct::default()
    };

    // ------------------------------------------------------------------------
    // 1. Browser History Forensics
    // ------------------------------------------------------------------------
    let mut domain_counts: HashMap<String, u64> = HashMap::new();
    let mut job_site_counts: HashMap<String, u64> = HashMap::new();
    let mut shopping_site_counts: HashMap<String, u64> = HashMap::new();
    let mut latest_visit_by_url: HashMap<String, DateTime<Utc>> = HashMap::new();

    let mut fri_afternoon_visits: u64 = 0;
    let mut mon_thu_afternoon_visits: u64 = 0;

    act.total_visits = browser_dump.visits.len() as u64;

    for visit in &browser_dump.visits {
        let domain = if visit.domain.is_empty() {
            extract_domain(&visit.url)
        } else {
            let lower = visit.domain.to_ascii_lowercase();
            lower.strip_prefix("www.").unwrap_or(&lower).to_string()
        };

        if !domain.is_empty() {
            *domain_counts.entry(domain.clone()).or_insert(0) += 1;
        }

        let norm_url = normalize_url(&visit.url);
        if !norm_url.is_empty() {
            latest_visit_by_url
                .entry(norm_url)
                .and_modify(|prev| {
                    if visit.visited_at > *prev {
                        *prev = visit.visited_at;
                    }
                })
                .or_insert(visit.visited_at);
        }

        let local_dt: DateTime<Local> = visit.visited_at.with_timezone(&Local);
        let hour = local_dt.hour() as usize;
        let weekday = local_dt.weekday();

        if hour < 24 {
            act.hourly_activity[hour] += 1;
        }

        if hour <= 4 {
            act.late_night_visits += 1;
        }

        if is_work_hour(weekday, hour) && !domain.is_empty() {
            if let Some(job_site) = match_job_site(&domain, &visit.url) {
                act.work_hour_job_hunting_visits += 1;
                *job_site_counts.entry(job_site.to_string()).or_insert(0) += 1;
            }
            if let Some(shop_site) = match_shopping_site(&domain) {
                act.work_hour_shopping_visits += 1;
                *shopping_site_counts.entry(shop_site).or_insert(0) += 1;
            }
        }

        if (14..=17).contains(&hour) {
            match weekday {
                Weekday::Fri => fri_afternoon_visits += 1,
                Weekday::Mon | Weekday::Tue | Weekday::Wed | Weekday::Thu => {
                    mon_thu_afternoon_visits += 1;
                }
                Weekday::Sat | Weekday::Sun => {}
            }
        }
    }

    act.unique_domains = domain_counts.len() as u64;
    act.top_domains = top_n_named_counts(domain_counts, TOP_DOMAINS_LIMIT);
    act.top_job_sites = top_n_named_counts(job_site_counts, TOP_JOB_SITES_LIMIT);
    act.top_shopping_sites = top_n_named_counts(shopping_site_counts, TOP_SHOPPING_SITES_LIMIT);

    act.friday_afternoon_ratio = if mon_thu_afternoon_visits == 0 {
        0.0
    } else {
        let mon_thu_avg = mon_thu_afternoon_visits as f64 / 4.0;
        let raw = fri_afternoon_visits as f64 / mon_thu_avg;
        ((raw * 100.0).round() / 100.0).clamp(0.0, 100.0)
    };

    // ------------------------------------------------------------------------
    // 2. Bookmark Graveyard Forensics
    // ------------------------------------------------------------------------
    let mut seen_bookmark_samples: HashSet<String> = HashSet::new();

    for bm in &browser_dump.bookmarks {
        let Some(added_at) = bm.added_at else {
            continue;
        };
        if added_at.year() != config.year {
            continue;
        }

        act.bookmarks_added_in_year += 1;

        let norm_url = normalize_url(&bm.url);
        let revisit_cutoff = added_at + Duration::minutes(5);
        let opened_later = latest_visit_by_url
            .get(&norm_url)
            .is_some_and(|&last_visit| last_visit > revisit_cutoff);

        if !opened_later {
            act.bookmarks_never_opened += 1;
            if act.bookmark_graveyard_samples.len() < BOOKMARK_SAMPLE_LIMIT {
                let raw_label = if bm.title.trim().is_empty() {
                    bm.url.trim()
                } else {
                    bm.title.trim()
                };
                if !raw_label.is_empty() {
                    let label = truncate_chars(&scrub_paths(raw_label), 90);
                    if seen_bookmark_samples.insert(label.clone()) {
                        act.bookmark_graveyard_samples.push(label);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // 3. Downloads & Desktop Archaeology
    // ------------------------------------------------------------------------
    let file_hours = scan_downloads_and_desktop(config, &mut act);

    // If no browser visits were found, fall back to file modification timestamps for hourly activity.
    if act.total_visits == 0 && !file_hours.is_empty() {
        for h in file_hours {
            if (h as usize) < 24 {
                act.hourly_activity[h as usize] += 1;
            }
        }
    }

    act.peak_hour = compute_peak_hour(&act.hourly_activity);

    // ------------------------------------------------------------------------
    // 4. Availability & Roast Line
    // ------------------------------------------------------------------------
    act.available = act.total_visits > 0
        || act.downloads_total_files > 0
        || act.bookmarks_added_in_year > 0
        || act.screenshot_count > 0;
    act.roast_line = scrub_paths(&build_roast_line(&act));
    for shame in &mut act.final_v2_shame_files {
        shame.name = scrub_paths(&shame.name);
    }
    scrub_all(&mut act.notes);

    act
}

fn is_work_hour(weekday: Weekday, hour: usize) -> bool {
    matches!(
        weekday,
        Weekday::Mon | Weekday::Tue | Weekday::Wed | Weekday::Thu | Weekday::Fri
    ) && (9..=17).contains(&hour)
}

fn matches_domain(domain: &str, target: &str) -> bool {
    domain == target
        || (domain.len() > target.len()
            && domain.ends_with(target)
            && domain.as_bytes()[domain.len() - target.len() - 1] == b'.')
}

fn extract_path_lower(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .split_once("://")
        .map(|(_, after)| after)
        .unwrap_or(&lower);
    match rest.find('/') {
        Some(idx) => rest[idx..].to_string(),
        None => String::new(),
    }
}

fn has_jobs_path(path: &str) -> bool {
    path == "/jobs"
        || path.starts_with("/jobs/")
        || path.starts_with("/jobs?")
        || path.contains("/jobs/")
}

fn match_job_site(domain: &str, url: &str) -> Option<&'static str> {
    if matches_domain(domain, "linkedin.com") {
        let path = extract_path_lower(url);
        return has_jobs_path(&path).then_some("linkedin.com/jobs");
    }
    if matches_domain(domain, "ycombinator.com") {
        let path = extract_path_lower(url);
        return has_jobs_path(&path).then_some("ycombinator.com/jobs");
    }
    JOB_DOMAINS
        .iter()
        .find(|&&target| matches_domain(domain, target))
        .copied()
        .map(|v| v as _)
}

fn match_shopping_site(domain: &str) -> Option<String> {
    // Exclude AWS and Amazon developer/cloud portals so work infra visits are not misclassified.
    let is_amazon_work = domain.starts_with("aws.")
        || domain.contains(".aws.amazon.")
        || domain.starts_with("developer.amazon.")
        || domain.starts_with("docs.amazon.")
        || domain.starts_with("sellercentral.amazon.")
        || domain.starts_with("advertising.amazon.");

    if !is_amazon_work {
        if domain.starts_with("amazon.") {
            return Some(domain.to_string());
        }
        if let Some(idx) = domain.find(".amazon.") {
            return Some(domain[idx + 1..].to_string());
        }
    }

    for &target in SHOPPING_DOMAINS {
        if matches_domain(domain, target) {
            return Some(target.to_string());
        }
    }
    if domain.ends_with(".myshopify.com") {
        return Some("shopify.com".to_string());
    }

    None
}

fn normalize_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    without_fragment.trim_end_matches('/').to_string()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn top_n_named_counts(counts: HashMap<String, u64>, limit: usize) -> Vec<NamedCount> {
    let mut items: Vec<NamedCount> = counts
        .into_iter()
        .map(|(name, count)| NamedCount { name, count })
        .collect();
    items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    items.truncate(limit);
    items
}

fn compute_peak_hour(hourly: &[u64]) -> u8 {
    let mut best_hour = 0u8;
    let mut best_count = 0u64;
    for (idx, &count) in hourly.iter().enumerate() {
        if count > best_count {
            best_count = count;
            best_hour = idx as u8;
        }
    }
    best_hour
}

#[derive(Debug, Clone)]
struct ScannedFile {
    canonical_path: PathBuf,
    file_name: String,
    size_bytes: u64,
    modified_year: Option<i32>,
    modified_hour: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenshotMatchMode {
    AnyImage,
    KeywordOnly,
}

fn resolve_target_dirs(config: &ScanConfig) -> Vec<PathBuf> {
    let home = config.resolved_home();
    let candidates = [
        config
            .downloads_dir
            .clone()
            .or_else(|| home.as_ref().map(|h| h.join("Downloads"))),
        config
            .desktop_dir
            .clone()
            .or_else(|| home.as_ref().map(|h| h.join("Desktop"))),
    ];

    let mut dirs = Vec::new();
    let mut seen_canonical: HashSet<PathBuf> = HashSet::new();

    for dir in candidates.into_iter().flatten() {
        if !dir.is_dir() {
            continue;
        }
        let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen_canonical.insert(key) {
            dirs.push(dir);
        }
    }

    dirs
}

fn resolve_screenshot_dirs(config: &ScanConfig) -> Vec<(PathBuf, ScreenshotMatchMode)> {
    let Some(home) = config.resolved_home() else {
        return Vec::new();
    };

    // Order matters: dedicated screenshot folders (`AnyImage`) MUST precede `Pictures` (`KeywordOnly`)
    // so renamed screenshots inside `Pictures/Screenshots` are matched first and never double-counted.
    let mut candidates: Vec<(PathBuf, ScreenshotMatchMode)> = vec![
        (
            home.join("Pictures").join("Screenshots"),
            ScreenshotMatchMode::AnyImage,
        ),
        (
            home.join("OneDrive").join("Pictures").join("Screenshots"),
            ScreenshotMatchMode::AnyImage,
        ),
    ];

    #[cfg(target_os = "windows")]
    if config.home_dir.is_none() {
        for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            if let Some(od) = std::env::var_os(env_key) {
                candidates.push((
                    PathBuf::from(od).join("Pictures").join("Screenshots"),
                    ScreenshotMatchMode::AnyImage,
                ));
            }
        }
    }

    candidates.push((
        home.join("Videos").join("Captures"),
        ScreenshotMatchMode::AnyImage,
    ));
    candidates.push((home.join("Pictures"), ScreenshotMatchMode::KeywordOnly));

    let mut dirs = Vec::new();
    let mut seen_canonical: HashSet<PathBuf> = HashSet::new();

    for (dir, mode) in candidates {
        if !dir.is_dir() {
            continue;
        }
        let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen_canonical.insert(key) {
            dirs.push((dir, mode));
        }
    }

    dirs
}

fn is_ignored_system_file(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "desktop.ini" | ".ds_store" | "thumbs.db" | ".localized"
    )
}

fn is_ignored_screenshot_dir(entry: &walkdir::DirEntry) -> bool {
    if !entry.file_type().is_dir() || entry.depth() == 0 {
        return false;
    }
    entry
        .file_name()
        .to_str()
        .map(|s| s.to_ascii_lowercase().ends_with(".photoslibrary"))
        .unwrap_or(false)
}

/// Canonical path for de-duplication. Quick mode skips the (slow on Windows) canonicalize call:
/// roots are already de-duplicated canonically and links are never followed.
fn dedup_key(config: &ScanConfig, path: &Path) -> PathBuf {
    if config.quick {
        path.to_path_buf()
    } else {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }
}

fn scan_downloads_and_desktop(config: &ScanConfig, act: &mut LaptopAct) -> Vec<u8> {
    let dirs = resolve_target_dirs(config);
    let mut all_files: Vec<ScannedFile> = Vec::new();
    let mut seen_dl_paths: HashSet<PathBuf> = HashSet::new();
    let max_entries = if config.quick {
        MAX_WALK_ENTRIES_QUICK
    } else {
        MAX_WALK_ENTRIES
    };
    let mut visited = 0usize;
    let mut budget_note: Option<String> = None;

    'dirs: for dir in dirs {
        for entry in WalkDir::new(&dir)
            .max_depth(MAX_SCAN_DEPTH)
            .follow_links(false)
            .into_iter()
            .flatten()
        {
            visited += 1;
            if visited > max_entries || (visited.is_multiple_of(64) && config.out_of_time()) {
                budget_note = Some(format!(
                    "time budget hit: Downloads/Desktop walk stopped after {} entries",
                    group(visited as u64 - 1)
                ));
                break 'dirs;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(file_name) = entry.file_name().to_str() else {
                continue;
            };
            let lower_name = file_name.to_ascii_lowercase();
            if is_ignored_system_file(&lower_name) {
                continue;
            }
            let canonical_path = dedup_key(config, entry.path());
            if !seen_dl_paths.insert(canonical_path.clone()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };

            let (modified_year, modified_hour) = match meta.modified() {
                Ok(mtime) => {
                    let local_dt: DateTime<Local> = DateTime::<Local>::from(mtime);
                    (Some(local_dt.year()), Some(local_dt.hour() as u8))
                }
                Err(_) => (None, None),
            };

            all_files.push(ScannedFile {
                canonical_path,
                file_name: file_name.to_string(),
                size_bytes: meta.len(),
                modified_year,
                modified_hour,
            });
        }
    }

    if let Some(note) = budget_note.take() {
        act.notes.push(note);
    }

    let mut file_hours: Vec<u8> = Vec::new();
    let mut seen_screenshot_paths: HashSet<PathBuf> = HashSet::new();
    let mut downloads_had_year_files = false;

    if !all_files.is_empty() {
        let year_files: Vec<&ScannedFile> = all_files
            .iter()
            .filter(|f| f.modified_year == Some(config.year))
            .collect();

        downloads_had_year_files = !year_files.is_empty();

        let selected: Vec<&ScannedFile> = if year_files.is_empty() {
            act.notes.push(format!(
                "No Downloads/Desktop files modified in {}; included all {} discovered files across years.",
                config.year,
                all_files.len()
            ));
            all_files.iter().collect()
        } else {
            year_files
        };

        let mut shame_groups: HashMap<(String, String), ShameGroup> = HashMap::new();

        for file in selected {
            act.downloads_total_files += 1;
            act.downloads_total_bytes = act.downloads_total_bytes.saturating_add(file.size_bytes);

            if let Some(h) = file.modified_hour {
                file_hours.push(h);
            }

            let lower = file.file_name.to_ascii_lowercase();
            let ext = Path::new(&file.file_name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();

            if is_screenshot(&lower, &ext)
                && seen_screenshot_paths.insert(file.canonical_path.clone())
            {
                act.screenshot_count += 1;
                act.screenshot_bytes = act.screenshot_bytes.saturating_add(file.size_bytes);
            }

            if is_installer(&ext) {
                act.installer_hoard_count += 1;
                act.installer_hoard_bytes =
                    act.installer_hoard_bytes.saturating_add(file.size_bytes);
            }

            let analysis = analyze_shame_filename(&file.file_name, &ext);
            let group = shame_groups
                .entry((analysis.normalized_stem, ext))
                .or_default();
            group.file_count = group.file_count.saturating_add(1);
            group.total_bytes = group.total_bytes.saturating_add(file.size_bytes);
            group.has_shame_marker |= analysis.has_shame_marker;
            group.max_version = group.max_version.max(analysis.max_version);
            group.max_copy_paren = group.max_copy_paren.max(analysis.max_copy_paren);

            let candidate_rank = (analysis.shame_score, file.size_bytes, file.file_name.len());
            let should_replace_rep = match &group.representative {
                None => true,
                Some((best_rank, best_name)) => {
                    candidate_rank > *best_rank
                        || (candidate_rank == *best_rank && file.file_name < *best_name)
                }
            };
            if should_replace_rep {
                group.representative = Some((candidate_rank, file.file_name.clone()));
            }
        }

        let mut shame_files: Vec<ShameFile> = shame_groups
            .into_values()
            .filter(|g| g.file_count >= 2 || g.has_shame_marker)
            .filter_map(|g| {
                let (_, rep_name) = g.representative?;
                let copy_count_from_paren = if g.max_copy_paren > 0 {
                    g.max_copy_paren.saturating_add(1)
                } else {
                    0
                };
                let copies_or_version = g
                    .file_count
                    .max(g.max_version)
                    .max(copy_count_from_paren)
                    .max(1);
                Some(ShameFile {
                    name: rep_name,
                    copies_or_version,
                    size_bytes: g.total_bytes,
                })
            })
            .collect();

        shame_files.sort_by(|a, b| {
            b.copies_or_version
                .cmp(&a.copies_or_version)
                .then_with(|| b.size_bytes.cmp(&a.size_bytes))
                .then_with(|| a.name.cmp(&b.name))
        });
        shame_files.truncate(SHAME_FILES_LIMIT);
        act.final_v2_shame_files = shame_files;
    }

    // Scan dedicated screenshot folders (Pictures/Screenshots, OneDrive/Pictures/Screenshots,
    // Videos/Captures, and keyword-filtered Pictures) without polluting downloads_total_files/bytes.
    let screenshot_dirs = resolve_screenshot_dirs(config);
    let mut extra_screenshots: Vec<ScannedFile> = Vec::new();

    let mut shot_visited = 0usize;
    'shots: for (dir, mode) in screenshot_dirs {
        for entry in WalkDir::new(&dir)
            .max_depth(MAX_SCAN_DEPTH)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !is_ignored_screenshot_dir(e))
            .flatten()
        {
            shot_visited += 1;
            if shot_visited > max_entries
                || (shot_visited.is_multiple_of(64) && config.out_of_time())
            {
                act.notes.push(format!(
                    "time budget hit: screenshot folder walk stopped after {} entries",
                    group(shot_visited as u64 - 1)
                ));
                break 'shots;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(file_name) = entry.file_name().to_str() else {
                continue;
            };
            let lower_name = file_name.to_ascii_lowercase();
            if is_ignored_system_file(&lower_name) {
                continue;
            }
            let ext = Path::new(file_name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();

            let matches = match mode {
                ScreenshotMatchMode::AnyImage => is_image(&ext),
                ScreenshotMatchMode::KeywordOnly => is_screenshot(&lower_name, &ext),
            };
            if !matches {
                continue;
            }

            let canonical_path = dedup_key(config, entry.path());
            if !seen_screenshot_paths.insert(canonical_path.clone()) {
                continue;
            }

            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let (modified_year, modified_hour) = match meta.modified() {
                Ok(mtime) => {
                    let local_dt: DateTime<Local> = DateTime::<Local>::from(mtime);
                    (Some(local_dt.year()), Some(local_dt.hour() as u8))
                }
                Err(_) => (None, None),
            };

            extra_screenshots.push(ScannedFile {
                canonical_path,
                file_name: file_name.to_string(),
                size_bytes: meta.len(),
                modified_year,
                modified_hour,
            });
        }
    }

    if !extra_screenshots.is_empty() {
        let year_extra: Vec<&ScannedFile> = extra_screenshots
            .iter()
            .filter(|f| f.modified_year == Some(config.year))
            .collect();

        let selected_extra: Vec<&ScannedFile> = if !year_extra.is_empty() {
            year_extra
        } else if downloads_had_year_files {
            Vec::new()
        } else {
            extra_screenshots.iter().collect()
        };

        for file in selected_extra {
            act.screenshot_count += 1;
            act.screenshot_bytes = act.screenshot_bytes.saturating_add(file.size_bytes);
            if let Some(h) = file.modified_hour {
                file_hours.push(h);
            }
        }
    }

    file_hours
}

fn is_image(ext: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&ext)
}

fn is_screenshot(lower_name: &str, ext: &str) -> bool {
    is_image(ext) && SCREENSHOT_KEYWORDS.iter().any(|kw| lower_name.contains(kw))
}

fn is_installer(ext: &str) -> bool {
    INSTALLER_EXTENSIONS.contains(&ext)
}

#[derive(Debug, Default)]
struct ShameGroup {
    file_count: u32,
    total_bytes: u64,
    has_shame_marker: bool,
    max_version: u32,
    max_copy_paren: u32,
    representative: Option<((u32, u64, usize), String)>,
}

#[derive(Debug)]
struct ShameAnalysis {
    normalized_stem: String,
    has_shame_marker: bool,
    max_version: u32,
    max_copy_paren: u32,
    shame_score: u32,
}

fn copy_paren_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\(\s*(\d+)\s*\)").expect("valid copy_paren regex"))
}

fn copy_of_prefix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^copy\s+of\b").expect("valid copy_of regex"))
}

fn version_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-()])v(\d+)(?:$|[\s._\-()])").expect("valid version regex")
    })
}

fn shame_keyword_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-()])(final\d*|copy\d*|draft\d*|new\d*|old\d*)(?:$|[\s._\-()])")
            .expect("valid shame_keyword regex")
    })
}

fn sep_collapse_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\s._\-()]+").expect("valid sep_collapse regex"))
}

fn analyze_shame_filename(file_name: &str, ext: &str) -> ShameAnalysis {
    let raw_stem = if ext.is_empty() {
        file_name
    } else {
        file_name
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(file_name)
    };
    let lower_stem = raw_stem.to_ascii_lowercase();

    let mut max_copy_paren = 0u32;
    let mut shame_score = 0u32;
    let mut has_shame_marker = false;

    for caps in copy_paren_regex().captures_iter(&lower_stem) {
        if let Some(m) = caps.get(1) {
            if let Ok(n) = m.as_str().parse::<u32>() {
                if n > 0 {
                    max_copy_paren = max_copy_paren.max(n);
                    has_shame_marker = true;
                    shame_score += 2 + n.min(20);
                }
            }
        }
    }

    // Strip `(1)`, `(2)` into spaces first so adjacent tokens like `final(2)` keep clean boundaries.
    let mut cleaned = copy_paren_regex()
        .replace_all(&lower_stem, " ")
        .into_owned();

    if copy_of_prefix_regex().is_match(&cleaned) {
        has_shame_marker = true;
        shame_score += 2;
        cleaned = copy_of_prefix_regex().replace(&cleaned, " ").into_owned();
    }

    let mut max_version = 0u32;
    let mut scan_ver = cleaned.clone();
    loop {
        let mut found_any = false;
        for caps in version_token_regex().captures_iter(&scan_ver) {
            if let Some(m) = caps.get(1) {
                if let Ok(v) = m.as_str().parse::<u32>() {
                    if v >= 2 {
                        max_version = max_version.max(v);
                        has_shame_marker = true;
                        shame_score += 2 + v.min(20);
                    }
                }
            }
            found_any = true;
        }
        if !found_any {
            break;
        }
        let next = version_token_regex()
            .replace_all(&scan_ver, " ")
            .into_owned();
        if next == scan_ver {
            break;
        }
        scan_ver = next;
    }

    cleaned = scan_ver;

    loop {
        let mut found_kw = false;
        for caps in shame_keyword_regex().captures_iter(&cleaned) {
            if let Some(m) = caps.get(1) {
                has_shame_marker = true;
                shame_score += if m.as_str().starts_with("final") {
                    4
                } else {
                    2
                };
            }
            found_kw = true;
        }
        if !found_kw {
            break;
        }
        let next = shame_keyword_regex()
            .replace_all(&cleaned, " ")
            .into_owned();
        if next == cleaned {
            break;
        }
        cleaned = next;
    }

    // Run one more version cleanup pass in case removing a keyword exposed another token.
    cleaned = version_token_regex()
        .replace_all(&cleaned, " ")
        .into_owned();

    let collapsed = sep_collapse_regex()
        .replace_all(&cleaned, " ")
        .trim()
        .to_string();

    let normalized_stem = if collapsed.is_empty() {
        lower_stem
    } else {
        collapsed
    };

    ShameAnalysis {
        normalized_stem,
        has_shame_marker,
        max_version,
        max_copy_paren,
        shame_score,
    }
}

fn format_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{:.0} MB", mb)
    } else {
        format!("{:.1} MB", mb)
    }
}

fn build_roast_line(act: &LaptopAct) -> String {
    if !act.available {
        return "Either you nuked your history before running this, or you actually keep a burner laptop for work.".to_string();
    }

    let mut candidates: Vec<(f64, String)> = Vec::new();

    if act.work_hour_job_hunting_visits > 0 {
        let top_site = act
            .top_job_sites
            .first()
            .map(|s| s.name.as_str())
            .unwrap_or("job boards");
        let line = format!(
            "{} to {} and friends. HR's DLP dashboard just sat up in its chair.",
            plural(
                act.work_hour_job_hunting_visits,
                "work-hour visit",
                "work-hour visits"
            ),
            top_site
        );
        candidates.push((act.work_hour_job_hunting_visits as f64 * 3.0, line));
    }

    if act.work_hour_shopping_visits > 0 {
        let top_shop = act
            .top_shopping_sites
            .first()
            .map(|s| s.name.as_str())
            .unwrap_or("online stores");
        let line = format!(
            "{} on {}. Your work laptop is basically a very expensive checkout terminal.",
            plural(
                act.work_hour_shopping_visits,
                "work-hour tab",
                "work-hour tabs"
            ),
            top_shop
        );
        candidates.push((act.work_hour_shopping_visits as f64 * 1.5, line));
    }

    if act.bookmarks_never_opened > 0 && act.bookmarks_added_in_year > 0 {
        let line = if act.bookmarks_never_opened == act.bookmarks_added_in_year {
            format!(
                "You bookmarked {} to 'read later' and never opened a single one. A museum of pure optimism.",
                plural(act.bookmarks_added_in_year, "page", "pages")
            )
        } else {
            format!(
                "You bookmarked {} to 'read later' and never opened {} of them. A museum of pure optimism.",
                plural(act.bookmarks_added_in_year, "page", "pages"),
                group(act.bookmarks_never_opened)
            )
        };
        candidates.push((act.bookmarks_never_opened as f64 * 1.2, line));
    }

    if act.screenshot_count > 0 {
        let line = format!(
            "{} ({}) rotting across Desktop, Downloads and Screenshots. Your snipping tool deserves hazard pay.",
            plural(act.screenshot_count, "screenshot", "screenshots"),
            format_mb(act.screenshot_bytes)
        );
        candidates.push((act.screenshot_count as f64 * 1.0, line));
    }

    if act.late_night_visits > 0 {
        let line = format!(
            "{} between midnight and 5 AM. Your circadian rhythm has filed a formal complaint.",
            plural(act.late_night_visits, "browser visit", "browser visits")
        );
        candidates.push((act.late_night_visits as f64 * 1.1, line));
    }

    if act.installer_hoard_count > 0 {
        let line = format!(
            "{} ({}) still camping in Downloads. You are legally allowed to delete the installer after installing.",
            plural(act.installer_hoard_count, "installer", "installers"),
            format_mb(act.installer_hoard_bytes)
        );
        candidates.push((act.installer_hoard_count as f64 * 1.3, line));
    }

    if let Some(shame) = act.final_v2_shame_files.first() {
        if shame.copies_or_version >= 2 {
            let line = format!(
                "'{}' reached copy/version {}. Nothing in human history has ever been less 'final'.",
                shame.name, shame.copies_or_version
            );
            candidates.push((shame.copies_or_version as f64 * 5.0, line));
        }
    }

    if let Some((_, best_line)) = candidates.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
        return best_line;
    }

    if let Some(top_domain) = act.top_domains.first() {
        return format!(
            "{} led by {} ({}). Suspiciously well-behaved, or suspiciously good with Incognito.",
            plural(act.total_visits, "visit", "visits"),
            top_domain.name,
            plural(top_domain.count, "hit", "hits")
        );
    }

    format!(
        "{} ({}) piling up in Downloads and Desktop. Your hard drive is quietly asking for Marie Kondo.",
        plural(act.downloads_total_files, "file", "files"),
        format_mb(act.downloads_total_bytes)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collectors::browser_db::{BookmarkItem, BrowserVisit};
    use chrono::TimeZone;
    use std::fs;
    use tempfile::tempdir;

    fn local_utc(year: i32, month: u32, day: u32, hour: u32, min: u32) -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(year, month, day, hour, min, 0)
            .earliest()
            .expect("valid local datetime")
            .with_timezone(&Utc)
    }

    fn make_visit(url: &str, visited_at: DateTime<Utc>) -> BrowserVisit {
        BrowserVisit {
            browser: "Chrome".to_string(),
            domain: extract_domain(url),
            url: url.to_string(),
            title: "Test Page".to_string(),
            visited_at,
        }
    }

    fn isolated_config(year: i32, dir: &Path) -> ScanConfig {
        ScanConfig {
            year,
            home_dir: Some(dir.to_path_buf()),
            downloads_dir: Some(dir.join("Downloads")),
            desktop_dir: Some(dir.join("Desktop")),
            ..ScanConfig::default()
        }
    }

    #[test]
    fn detects_work_hour_job_hunting_and_shopping() {
        let tmp = tempdir().unwrap();
        let config = isolated_config(2026, tmp.path());

        // 2026-05-06 is Wednesday; 2026-05-09 is Saturday.
        let wed_10am = local_utc(2026, 5, 6, 10, 15);
        let wed_14pm = local_utc(2026, 5, 6, 14, 30);
        let wed_20pm = local_utc(2026, 5, 6, 20, 0);
        let sat_11am = local_utc(2026, 5, 9, 11, 0);

        assert_eq!(wed_10am.with_timezone(&Local).weekday(), Weekday::Wed);
        assert_eq!(sat_11am.with_timezone(&Local).weekday(), Weekday::Sat);

        let dump = BrowserDump {
            browsers_found: vec!["Chrome".to_string()],
            visits: vec![
                // Work-hour job hunting (counted: 4)
                make_visit("https://www.linkedin.com/jobs/view/999", wed_10am),
                make_visit("https://boards.greenhouse.io/acme/jobs/42", wed_10am),
                make_visit("https://jobs.ashbyhq.com/coolco/123", wed_14pm),
                make_visit("https://www.ycombinator.com/jobs/role/eng", wed_14pm),
                // Non-job LinkedIn feed during work hours (NOT counted)
                make_visit("https://www.linkedin.com/feed/", wed_10am),
                // After-hours and weekend job hunting (NOT work-hour)
                make_visit("https://levels.fyi/t/software-engineer", wed_20pm),
                make_visit("https://wellfound.com/jobs", sat_11am),
                // Work-hour shopping (counted: 3)
                make_visit("https://www.amazon.com/dp/B012345", wed_10am),
                make_visit("https://www.amazon.in/gp/cart", wed_14pm),
                make_visit("https://www.swiggy.com/restaurants", wed_14pm),
                // AWS console on amazon.com (NOT shopping!)
                make_visit("https://console.aws.amazon.com/ec2", wed_10am),
                // After-hours shopping (NOT work-hour)
                make_visit("https://www.flipkart.com/item", wed_20pm),
            ],
            bookmarks: Vec::new(),
            notes: Vec::new(),
        };

        let act = collect_laptop_act(&config, &dump);

        assert!(act.available);
        assert_eq!(act.browsers_scanned, vec!["Chrome"]);
        assert_eq!(act.total_visits, 12);
        assert_eq!(act.work_hour_job_hunting_visits, 4);
        assert_eq!(act.work_hour_shopping_visits, 3);
        assert!(act
            .top_job_sites
            .iter()
            .any(|s| s.name == "linkedin.com/jobs" && s.count == 1));
        assert!(act
            .top_job_sites
            .iter()
            .any(|s| s.name == "greenhouse.io" && s.count == 1));
        assert!(act
            .top_shopping_sites
            .iter()
            .any(|s| s.name == "amazon.com" && s.count == 1));
        assert!(act
            .top_shopping_sites
            .iter()
            .any(|s| s.name == "swiggy.com" && s.count == 1));
        assert!(!act
            .top_shopping_sites
            .iter()
            .any(|s| s.name.contains("aws")));
        assert!(!act.roast_line.is_empty());
    }

    #[test]
    fn detects_bookmark_graveyard() {
        let tmp = tempdir().unwrap();
        let config = isolated_config(2026, tmp.path());

        let added = Utc
            .with_ymd_and_hms(2026, 3, 10, 12, 0, 0)
            .single()
            .expect("valid utc datetime");
        let visited_within_5m = added + Duration::minutes(3);
        let visited_next_day = added + Duration::hours(24);
        let added_prev_year = Utc
            .with_ymd_and_hms(2025, 11, 5, 12, 0, 0)
            .single()
            .expect("valid utc datetime");

        let dump = BrowserDump {
            browsers_found: vec!["Chrome".to_string()],
            visits: vec![
                // Visited only 3 mins after bookmarking -> counts as never reopened
                make_visit("https://rust-lang.org/learn/", visited_within_5m),
                // Visited next day -> opened!
                make_visit("https://tokio.rs/tokio/tutorial", visited_next_day),
            ],
            bookmarks: vec![
                BookmarkItem {
                    browser: "Chrome".to_string(),
                    url: "https://never-visited.example.com/guide".to_string(),
                    title: "Read This Distributed Systems Paper".to_string(),
                    added_at: Some(added),
                },
                BookmarkItem {
                    browser: "Chrome".to_string(),
                    url: "https://rust-lang.org/learn".to_string(),
                    title: "Rust Async Deep Dive".to_string(),
                    added_at: Some(added),
                },
                BookmarkItem {
                    browser: "Chrome".to_string(),
                    url: "https://tokio.rs/tokio/tutorial/".to_string(),
                    title: "Tokio Tutorial".to_string(),
                    added_at: Some(added),
                },
                // Added in 2025 -> should be ignored for 2026
                BookmarkItem {
                    browser: "Chrome".to_string(),
                    url: "https://old-2025.example.com".to_string(),
                    title: "Old 2025 Bookmark".to_string(),
                    added_at: Some(added_prev_year),
                },
            ],
            notes: Vec::new(),
        };

        let act = collect_laptop_act(&config, &dump);

        assert!(act.available);
        assert_eq!(act.bookmarks_added_in_year, 3);
        assert_eq!(act.bookmarks_never_opened, 2);
        assert_eq!(act.bookmark_graveyard_samples.len(), 2);
        assert!(act
            .bookmark_graveyard_samples
            .contains(&"Read This Distributed Systems Paper".to_string()));
        assert!(act
            .bookmark_graveyard_samples
            .contains(&"Rust Async Deep Dive".to_string()));
    }

    #[test]
    fn scans_downloads_archaeology_shame_screenshots_and_installers() {
        let tmp = tempdir().unwrap();
        let dl = tmp.path().join("Downloads");
        let desk = tmp.path().join("Desktop");
        fs::create_dir_all(&dl).unwrap();
        fs::create_dir_all(&desk).unwrap();

        // Grouped resume shame files across Downloads + Desktop
        fs::write(dl.join("Resume.pdf"), vec![0u8; 1000]).unwrap();
        fs::write(dl.join("Resume (1).pdf"), vec![0u8; 1200]).unwrap();
        fs::write(desk.join("Resume_FINAL_v2 (3).pdf"), vec![0u8; 1500]).unwrap();

        // Standalone shame file
        fs::write(dl.join("Q4_Roadmap_draft_v3.pptx"), vec![0u8; 2000]).unwrap();

        // Screenshots
        fs::write(desk.join("Screenshot 2026-04-01.png"), vec![0u8; 5000]).unwrap();
        fs::write(dl.join("CleanShot_bug.webp"), vec![0u8; 3000]).unwrap();

        // Installers
        fs::write(dl.join("VSCodeUserSetup.exe"), vec![0u8; 8000]).unwrap();
        fs::write(dl.join("Docker.dmg"), vec![0u8; 9000]).unwrap();

        // Normal file (not screenshot, installer, or shame)
        fs::write(dl.join("quarterly_report.csv"), vec![0u8; 400]).unwrap();

        // Use current local year so newly written temp files match config.year directly.
        let current_year = Local::now().year();
        let config = isolated_config(current_year, tmp.path());
        let act = collect_laptop_act(&config, &BrowserDump::default());

        assert!(act.available);
        assert_eq!(act.downloads_total_files, 9);
        assert_eq!(
            act.downloads_total_bytes,
            1000 + 1200 + 1500 + 2000 + 5000 + 3000 + 8000 + 9000 + 400
        );
        assert_eq!(act.screenshot_count, 2);
        assert_eq!(act.screenshot_bytes, 8000);
        assert_eq!(act.installer_hoard_count, 2);
        assert_eq!(act.installer_hoard_bytes, 17000);

        assert_eq!(act.final_v2_shame_files.len(), 2);
        let top_shame = &act.final_v2_shame_files[0];
        assert_eq!(top_shame.name, "Resume_FINAL_v2 (3).pdf");
        assert_eq!(top_shame.copies_or_version, 4);
        assert_eq!(top_shame.size_bytes, 3700);

        let second_shame = &act.final_v2_shame_files[1];
        assert_eq!(second_shame.name, "Q4_Roadmap_draft_v3.pptx");
        assert_eq!(second_shame.copies_or_version, 3);
        assert_eq!(second_shame.size_bytes, 2000);
    }

    #[test]
    fn tracks_hourly_activity_late_night_and_friday_ratio() {
        let tmp = tempdir().unwrap();
        let config = isolated_config(2026, tmp.path());

        // 2026-05-04 Mon, 2026-05-05 Tue, 2026-05-06 Wed, 2026-05-07 Thu, 2026-05-08 Fri
        let mon_15 = local_utc(2026, 5, 4, 15, 0);
        let tue_15 = local_utc(2026, 5, 5, 15, 0);
        let wed_15 = local_utc(2026, 5, 6, 15, 0);
        let thu_15 = local_utc(2026, 5, 7, 15, 0);
        let fri_15 = local_utc(2026, 5, 8, 15, 0);
        let fri_16 = local_utc(2026, 5, 8, 16, 0);
        let late_2am = local_utc(2026, 5, 6, 2, 30);
        let late_4am = local_utc(2026, 5, 7, 4, 45);

        assert_eq!(fri_15.with_timezone(&Local).weekday(), Weekday::Fri);

        let dump = BrowserDump {
            browsers_found: vec!["Firefox".to_string()],
            visits: vec![
                // Mon-Thu afternoon: 4 visits total -> average = 1.0/day
                make_visit("https://github.com/a", mon_15),
                make_visit("https://github.com/b", tue_15),
                make_visit("https://github.com/c", wed_15),
                make_visit("https://github.com/d", thu_15),
                // Friday afternoon: 3 visits -> ratio = 3.0 / 1.0 = 3.0
                make_visit("https://news.ycombinator.com/1", fri_15),
                make_visit("https://news.ycombinator.com/2", fri_15),
                make_visit("https://news.ycombinator.com/3", fri_16),
                // Late-night visits (hours 0..=4): 2 visits
                make_visit("https://stackoverflow.com/q/1", late_2am),
                make_visit("https://stackoverflow.com/q/2", late_4am),
            ],
            bookmarks: Vec::new(),
            notes: Vec::new(),
        };

        let act = collect_laptop_act(&config, &dump);

        assert_eq!(act.hourly_activity.len(), 24);
        assert_eq!(act.hourly_activity[15], 6);
        assert_eq!(act.hourly_activity[16], 1);
        assert_eq!(act.hourly_activity[2], 1);
        assert_eq!(act.hourly_activity[4], 1);
        assert_eq!(act.peak_hour, 15);
        assert_eq!(act.late_night_visits, 2);
        assert!((act.friday_afternoon_ratio - 3.0).abs() < 1e-6);
    }

    #[test]
    fn scans_pictures_screenshots_onedrive_captures_without_double_counting() {
        let tmp = tempdir().unwrap();
        let dl = tmp.path().join("Downloads");
        let desk = tmp.path().join("Desktop");
        let pic = tmp.path().join("Pictures");
        let pic_shots = pic.join("Screenshots");
        let onedrive_shots = tmp
            .path()
            .join("OneDrive")
            .join("Pictures")
            .join("Screenshots");
        let captures = tmp.path().join("Videos").join("Captures");

        fs::create_dir_all(&dl).unwrap();
        fs::create_dir_all(&desk).unwrap();
        fs::create_dir_all(&pic_shots).unwrap();
        fs::create_dir_all(&onedrive_shots).unwrap();
        fs::create_dir_all(&captures).unwrap();

        // Downloads + Desktop (count toward downloads_total_files/bytes)
        fs::write(dl.join("installer.exe"), vec![0u8; 2000]).unwrap();
        fs::write(desk.join("Screenshot 2026-04-01.png"), vec![0u8; 1000]).unwrap();

        // Pictures/Screenshots: ANY image counts (even renamed .bmp), and must not be double-counted by Pictures scan
        fs::write(pic_shots.join("renamed_diagram.bmp"), vec![0u8; 3000]).unwrap();
        fs::write(pic_shots.join("Screenshot 2026-04-02.png"), vec![0u8; 4000]).unwrap();

        // OneDrive/Pictures/Screenshots: ANY image counts even if renamed
        fs::write(onedrive_shots.join("bug_repro.jpg"), vec![0u8; 5000]).unwrap();

        // Videos/Captures: images count, video clips do not
        fs::write(captures.join("game_frame.png"), vec![0u8; 6000]).unwrap();
        fs::write(captures.join("gameplay_clip.mp4"), vec![0u8; 50_000]).unwrap();

        // Pictures root: only screenshot-named images count; personal photos are excluded
        fs::write(pic.join("Screenshot from 2026-04-03.webp"), vec![0u8; 7000]).unwrap();
        fs::write(pic.join("IMG_20260403_vacation.jpg"), vec![0u8; 9000]).unwrap();

        let current_year = Local::now().year();
        let config = ScanConfig {
            year: current_year,
            home_dir: Some(tmp.path().to_path_buf()),
            ..ScanConfig::default()
        };
        let act = collect_laptop_act(&config, &BrowserDump::default());

        assert!(act.available);
        // downloads_total_* remain strictly scoped to Downloads + Desktop
        assert_eq!(act.downloads_total_files, 2);
        assert_eq!(act.downloads_total_bytes, 3000);
        assert_eq!(act.installer_hoard_count, 1);

        // 1 Desktop + 2 Pictures/Screenshots + 1 OneDrive/Pictures/Screenshots + 1 Videos/Captures + 1 Pictures keyword
        assert_eq!(act.screenshot_count, 6);
        assert_eq!(
            act.screenshot_bytes,
            1000 + 3000 + 4000 + 5000 + 6000 + 7000
        );
    }

    #[test]
    fn laptop_roast_uses_real_plurals() {
        let act = LaptopAct {
            available: true,
            screenshot_count: 1,
            screenshot_bytes: 1024 * 1024,
            ..LaptopAct::default()
        };
        let line = build_roast_line(&act);
        assert!(line.starts_with("1 screenshot ("), "{line}");
        assert!(!line.contains("(s)"));

        let act = LaptopAct {
            available: true,
            bookmarks_added_in_year: 3,
            bookmarks_never_opened: 3,
            ..LaptopAct::default()
        };
        assert!(build_roast_line(&act).contains("never opened a single one"));
    }

    #[test]
    fn downloads_walk_respects_deadline() {
        let tmp = tempdir().unwrap();
        let dl = tmp.path().join("Downloads");
        fs::create_dir_all(&dl).unwrap();
        for i in 0..200 {
            fs::write(dl.join(format!("f{i}.txt")), "x").unwrap();
        }
        let mut config = isolated_config(2026, tmp.path());
        config.deadline = Some(std::time::Instant::now());
        let mut act = LaptopAct::default();
        scan_downloads_and_desktop(&config, &mut act);
        assert!(act.downloads_total_files < 200);
        assert!(act.notes.iter().any(|n| n.starts_with("time budget hit")));
    }
}
