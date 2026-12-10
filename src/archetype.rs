//! Finale synthesis: archetype, tiers, badges, roast, compliment, story hooks, the
//! programmable cover hook, and the PII-free share payload + caption.
//!
//! Everything here is deterministic: variants are picked by thresholds on the data,
//! never by randomness, so the same machine always gets the same recap.

use crate::model::{
    AgentTherapyAct, ArchetypeShare, AwardBadge, DevGraveyardAct, FinaleSummary, HeadlineStat,
    LaptopAct, ShareMetric, SharePayload, StoryHook, TierLabel, TortureAndCalendarAct,
    WrappedReport, ARCHETYPES, BADGE_TITLES, KNOWN_AGENTS, SHARE_METRIC_KEYS, TIER_NAMES,
};
use crate::text::{group, plural};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// Bytes on a 3.5" HD floppy disk ("1.44 MB" = 1,474,560 bytes).
const FLOPPY_BYTES: f64 = 1_474_560.0;
/// War and Peace: ~587k English words at ~1.33 tokens/word ≈ 780k tokens.
const WAR_AND_PEACE_TOKENS: f64 = 780_000.0;
/// Nonstop New York -> Tokyo flight, hours.
const NYC_TOKYO_HOURS: f64 = 14.0;
/// Max hooks kept on the finale.
const MAX_HOOKS: usize = 14;
const MAX_BADGES: usize = 6;
const CAPTION_MAX_CHARS: usize = 280;

// ============================================================================
// ARCHETYPES
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arch {
    VibeArchitect,
    PromptCommander,
    WeekendFounder,
    CorporatePhantom,
    MeetingSurvivor,
    SiliconTaskmaster,
}

impl Arch {
    const ALL: [Arch; 6] = [
        Arch::VibeArchitect,
        Arch::PromptCommander,
        Arch::WeekendFounder,
        Arch::CorporatePhantom,
        Arch::MeetingSurvivor,
        Arch::SiliconTaskmaster,
    ];

    /// Index into [`ARCHETYPES`] (same order as `Arch::ALL`).
    fn index(self) -> usize {
        match self {
            Arch::VibeArchitect => 0,
            Arch::PromptCommander => 1,
            Arch::WeekendFounder => 2,
            Arch::CorporatePhantom => 3,
            Arch::MeetingSurvivor => 4,
            Arch::SiliconTaskmaster => 5,
        }
    }

    fn title(self) -> &'static str {
        ARCHETYPES[self.index()].0
    }

    fn subtitle(self) -> &'static str {
        match self {
            Arch::VibeArchitect => "Nocturnal Builder & Circadian Rebel",
            Arch::PromptCommander => "Chief AI Supervisor & Sunk-Cost Negotiator",
            Arch::WeekendFounder => "Patron Saint of Abandoned Side Projects",
            Arch::CorporatePhantom => "Master of Calendar Optics & Stealth Browsing",
            Arch::MeetingSurvivor => "Endurance Calendar Athlete",
            Arch::SiliconTaskmaster => "Relentless Uptime Enforcer",
        }
    }

    fn emoji(self) -> &'static str {
        ARCHETYPES[self.index()].1
    }

    fn from_title(title: &str) -> Option<Arch> {
        Arch::ALL.into_iter().find(|a| a.title() == title)
    }
}

/// Existing per-archetype scoring (unchanged weights), in `Arch::ALL` order.
fn archetype_scores(
    act1: &LaptopAct,
    act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
) -> [(Arch, f64); 6] {
    // peak_hour defaults to 0 when Act I found nothing: only trust it with real data.
    let night_peak_bonus =
        if act1.available && act1.total_visits > 0 && (act1.peak_hour >= 22 || act1.peak_hour <= 4)
        {
            25.0
        } else {
            0.0
        };
    let lid_late_bonus = if act4.latest_lid_close_time.is_some() {
        15.0
    } else {
        0.0
    };

    let vibe_architect_score = (act1.late_night_visits as f64 / 200.0).min(35.0)
        + (act3.late_night_commits as f64 / 8.0).min(30.0)
        + (act2.total_user_prompts as f64 / 150.0).min(25.0)
        + night_peak_bonus
        + lid_late_bonus;

    let dead_gb = act3.dead_artifact_bytes as f64 / GIB;
    let weekend_founder_score = (act3.weekend_startups_abandoned as f64 * 12.0).min(60.0)
        + (dead_gb * 2.5).min(25.0)
        + (act3.total_stashes as f64 * 0.8).min(15.0)
        + (act1.bookmarks_never_opened as f64 / 25.0).min(15.0);

    let retry_streak = act2
        .longest_retry_loop
        .as_ref()
        .map(|r| r.streak as f64)
        .unwrap_or(0.0);
    let prompt_commander_score = if act2.available {
        (act2.rage_prompts as f64 / 12.0).min(35.0)
            + (act2.all_caps_prompts as f64 / 4.0).min(20.0)
            + (act2.sycophancy_count as f64 / 40.0).min(25.0)
            + (act2.total_user_prompts as f64 / 180.0).min(20.0)
            + (retry_streak * 2.0).min(20.0)
            + (act2.zombie_mcp_servers.len() as f64 * 4.0).min(12.0)
    } else {
        0.0
    };

    let corporate_phantom_score = (act1.work_hour_job_hunting_visits as f64 / 5.0).min(45.0)
        + (act1.work_hour_shopping_visits as f64 / 8.0).min(35.0)
        + if act1.friday_afternoon_ratio > 0.0 && act1.friday_afternoon_ratio < 0.65 {
            (1.0 - act1.friday_afternoon_ratio) * 30.0
        } else {
            0.0
        };

    let meeting_survivor_score = (act4.total_meeting_hours / 8.0).min(45.0)
        + (act4.friday_after_4pm_ambushes as f64 * 3.5).min(25.0)
        + (act4.back_to_back_marathons as f64 * 1.2).min(20.0)
        + (act1.bookmarks_never_opened as f64 / 15.0).min(15.0)
        + (act4.wikipedia_or_docs_spirals as f64 * 0.6).min(15.0);

    let silicon_taskmaster_score = (act4.longest_uptime_streak_days * 3.0).min(45.0)
        + (act4.unexpected_reboots_or_crashes as f64 * 3.5).min(25.0)
        + (act4.total_sleep_wake_cycles as f64 / 15.0).min(20.0)
        + ((act3.kill_9_count + act3.force_push_count + act3.rm_rf_count) as f64 / 8.0).min(25.0);

    [
        (Arch::VibeArchitect, vibe_architect_score),
        (Arch::PromptCommander, prompt_commander_score),
        (Arch::WeekendFounder, weekend_founder_score),
        (Arch::CorporatePhantom, corporate_phantom_score),
        (Arch::MeetingSurvivor, meeting_survivor_score),
        (Arch::SiliconTaskmaster, silicon_taskmaster_score),
    ]
}

fn winner(scores: &[(Arch, f64); 6]) -> Arch {
    scores
        .iter()
        .copied()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(a, _)| a)
        .unwrap_or(Arch::SiliconTaskmaster)
}

/// All 6 archetypes as percentages (1 decimal) summing to exactly 100, winner first, rest desc.
fn archetype_mix(scores: &[(Arch, f64); 6], win: Arch) -> Vec<ArchetypeShare> {
    let total: f64 = scores.iter().map(|(_, s)| s.max(0.0)).sum();
    let mut rest: Vec<(Arch, f64)> = scores.iter().copied().filter(|(a, _)| *a != win).collect();
    rest.sort_by(|a, b| b.1.total_cmp(&a.1));
    let pct_of = |s: f64| {
        if total > 0.0 {
            (s.max(0.0) / total * 1000.0).round() / 10.0
        } else {
            0.0
        }
    };
    let rest_pcts: Vec<(Arch, f64)> = rest.iter().map(|(a, s)| (*a, pct_of(*s))).collect();
    let rest_sum: f64 = rest_pcts.iter().map(|(_, p)| p).sum();
    let win_pct = ((100.0 - rest_sum) * 10.0).round() / 10.0;
    std::iter::once((win, win_pct.max(0.0)))
        .chain(rest_pcts)
        .map(|(a, pct)| ArchetypeShare {
            title: a.title().to_string(),
            emoji: a.emoji().to_string(),
            pct,
        })
        .collect()
}

// ============================================================================
// FACTS: every derived number, computed once
// ============================================================================

#[derive(Clone)]
struct Facts {
    year: i32,
    days: f64,
    // Act I
    laptop_on: bool,
    total_visits: u64,
    job: u64,
    shop: u64,
    late_visits: u64,
    unread_bm: u64,
    screenshots: u64,
    // Act II
    agents_on: bool,
    prompts: u64,
    rage: u64,
    polite: u64,
    caps: u64,
    sessions: u64,
    tokens: u64,
    spend: f64,
    syco: u64,
    rage_pct: f64,
    polite_pct: f64,
    polite_start: Option<f64>,
    polite_end: Option<f64>,
    died: Option<String>,
    zombie_n: u64,
    zombie_usd: f64,
    retry: u64,
    // Act III
    graveyard_on: bool,
    repos: u64,
    commits: u64,
    agent_commits: u64,
    agent_pct: f64,
    late_commits: u64,
    late_pct: f64,
    abandoned: u64,
    dead_bytes: u64,
    dead_gb: f64,
    stashes: u64,
    oldest_stash_days: i64,
    force: u64,
    rmrf: u64,
    kill9: u64,
    // Act IV
    hardware_on: bool,
    uptime_days: f64,
    crashes: u64,
    sleep_wake: u64,
    meetings: u64,
    meeting_hours: f64,
    fri: u64,
    b2b: u64,
    amnesia_top: u64,
    spirals: u64,
}

fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

fn days_in_year(year: i32) -> f64 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    if year != 0 && leap {
        366.0
    } else {
        365.0
    }
}

impl Facts {
    fn new(
        act1: &LaptopAct,
        act2: &AgentTherapyAct,
        act3: &DevGraveyardAct,
        act4: &TortureAndCalendarAct,
        year: i32,
    ) -> Facts {
        // Politeness start/end from monthly data (preferred) or quarterly data.
        let months: Vec<f64> = act2
            .politeness_by_month
            .iter()
            .filter(|m| m.prompts >= 10)
            .map(|m| m.polite_rate_pct)
            .collect();
        let quarters: Vec<f64> = act2
            .politeness_by_quarter
            .iter()
            .filter(|q| q.prompts > 0)
            .map(|q| q.polite_rate_pct)
            .collect();
        let series = if months.len() >= 2 { months } else { quarters };
        let (polite_start, polite_end) = if series.len() >= 2 {
            (series.first().copied(), series.last().copied())
        } else {
            (None, None)
        };

        Facts {
            year,
            days: days_in_year(year),
            laptop_on: act1.available,
            total_visits: act1.total_visits,
            job: act1.work_hour_job_hunting_visits,
            shop: act1.work_hour_shopping_visits,
            late_visits: act1.late_night_visits,
            unread_bm: act1.bookmarks_never_opened,
            screenshots: act1.screenshot_count,
            agents_on: act2.available,
            prompts: act2.total_user_prompts,
            rage: act2.rage_prompts,
            polite: act2.polite_prompts,
            caps: act2.all_caps_prompts,
            sessions: act2.sessions_scanned,
            tokens: act2.total_tokens_reported,
            spend: act2.estimated_spend_usd.max(0.0),
            syco: act2.sycophancy_count,
            rage_pct: pct(act2.rage_prompts, act2.total_user_prompts),
            polite_pct: pct(act2.polite_prompts, act2.total_user_prompts),
            polite_start,
            polite_end,
            died: act2.month_politeness_died.clone(),
            zombie_n: act2.zombie_mcp_servers.len() as u64,
            zombie_usd: act2.zombie_mcp_estimated_usd.max(0.0),
            retry: act2
                .longest_retry_loop
                .as_ref()
                .map(|r| r.streak as u64)
                .unwrap_or(0),
            graveyard_on: act3.available,
            repos: act3.repos_scanned,
            commits: act3.total_commits_in_year,
            agent_commits: act3.agent_authored_commits,
            agent_pct: pct(act3.agent_authored_commits, act3.total_commits_in_year),
            late_commits: act3.late_night_commits,
            late_pct: pct(act3.late_night_commits, act3.total_commits_in_year),
            abandoned: act3.weekend_startups_abandoned,
            dead_bytes: act3.dead_artifact_bytes,
            dead_gb: act3.dead_artifact_bytes as f64 / GIB,
            stashes: act3.total_stashes,
            oldest_stash_days: act3.oldest_stash.as_ref().map(|s| s.age_days).unwrap_or(0),
            force: act3.force_push_count,
            rmrf: act3.rm_rf_count,
            kill9: act3.kill_9_count,
            hardware_on: act4.available,
            uptime_days: act4.longest_uptime_streak_days.max(0.0),
            crashes: act4.unexpected_reboots_or_crashes,
            sleep_wake: act4.total_sleep_wake_cycles,
            meetings: act4.total_meetings,
            meeting_hours: act4.total_meeting_hours.max(0.0),
            fri: act4.friday_after_4pm_ambushes,
            b2b: act4.back_to_back_marathons,
            amnesia_top: act4
                .repeated_search_amnesia
                .first()
                .map(|q| q.count)
                .unwrap_or(0),
            spirals: act4.wikipedia_or_docs_spirals,
        }
    }

    fn from_report(r: &WrappedReport) -> Facts {
        Facts::new(
            &r.act1_laptop,
            &r.act2_agents,
            &r.act3_graveyard,
            &r.act4_torture,
            r.year,
        )
    }

    fn weeks(&self) -> f64 {
        self.days / 7.0
    }

    /// Enough prompts for ratios to mean anything.
    fn prompts_ok(&self) -> bool {
        self.prompts >= 20
    }

    fn polite_drop(&self) -> f64 {
        match (self.polite_start, self.polite_end) {
            (Some(a), Some(b)) => a - b,
            _ => 0.0,
        }
    }

    fn danger(&self) -> u64 {
        self.force + self.rmrf + self.kill9
    }

    /// Copy with every browsing / job / shopping / calendar number zeroed, so text built
    /// from it can never mention those (used for share-safe copy).
    fn share_safe(&self) -> Facts {
        Facts {
            total_visits: 0,
            job: 0,
            shop: 0,
            late_visits: 0,
            unread_bm: 0,
            screenshots: 0,
            meetings: 0,
            meeting_hours: 0.0,
            fri: 0,
            b2b: 0,
            amnesia_top: 0,
            spirals: 0,
            ..self.clone()
        }
    }
}

// ============================================================================
// FORMATTING HELPERS
// ============================================================================

fn round_u(x: f64) -> u64 {
    if x.is_finite() && x > 0.0 {
        x.round() as u64
    } else {
        0
    }
}

/// One decimal, thousands-grouped integer part: 1234.56 -> "1,234.6".
fn dec1(x: f64) -> String {
    let tenths = round_u(x * 10.0);
    format!("{}.{}", group(tenths / 10), tenths % 10)
}

/// "$8,360" for >= $100, "$42.75" below.
fn usd(x: f64) -> String {
    if x >= 100.0 {
        format!("${}", group(round_u(x)))
    } else {
        format!("${:.2}", x.max(0.0))
    }
}

/// 18_500_000_000 -> "18.5B", 148_920_400 -> "148.9M".
fn compact(n: u64) -> String {
    let (v, suffix) = if n >= 1_000_000_000 {
        (n as f64 / 1e9, "B")
    } else if n >= 1_000_000 {
        (n as f64 / 1e6, "M")
    } else if n >= 10_000 {
        (n as f64 / 1e3, "K")
    } else {
        return group(n);
    };
    let s = format!("{v:.1}");
    format!("{}{suffix}", s.trim_end_matches(".0"))
}

/// Whole-number percentage string, but "<1" for tiny nonzero shares.
fn pct_str(p: f64) -> String {
    if p > 0.0 && p < 0.5 {
        "<1".to_string()
    } else {
        round_u(p).to_string()
    }
}

/// "a", "a and b", "a, b and c".
fn join_and(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    }
}

/// "≈ one every 2.3 weeks" style cadence for `n` events in the year.
fn cadence(f: &Facts, n: u64, noun_plural: &str) -> String {
    if n == 0 {
        return String::new();
    }
    let per_day = n as f64 / f.days;
    let per_week = n as f64 / f.weeks();
    if per_day >= 1.5 {
        format!(
            "≈ {} {noun_plural} a day, every day of the year.",
            group(round_u(per_day))
        )
    } else if per_week >= 1.5 {
        format!("≈ {} {noun_plural} a week.", group(round_u(per_week)))
    } else if per_week >= 0.9 {
        "≈ one a week, like clockwork.".to_string()
    } else {
        let every = f.weeks() / n as f64;
        format!("≈ one every {} weeks.", dec1(every))
    }
}

fn spend_comparison(spend: f64) -> String {
    if spend < 40.0 {
        let lattes = round_u(spend / 5.0).max(1);
        format!("≈ {} at $5 each.", plural(lattes, "latte", "lattes"))
    } else if spend < 480.0 {
        let months = round_u(spend / 20.0).max(1);
        format!(
            "≈ {} of a $20/month AI subscription.",
            plural(months, "month", "months")
        )
    } else {
        format!(
            "≈ {} years of a $20/month AI subscription.",
            dec1(spend / 240.0)
        )
    }
}

fn war_and_peace(tokens: u64) -> String {
    let copies = tokens as f64 / WAR_AND_PEACE_TOKENS;
    if copies >= 10.0 {
        group(round_u(copies))
    } else {
        dec1(copies)
    }
}

/// Map `x` on a log scale from `lo..hi` to `0..=1`.
fn mag(x: f64, lo: f64, hi: f64) -> f64 {
    if x.is_nan() || x <= lo {
        return 0.0;
    }
    if x >= hi {
        return 1.0;
    }
    ((x / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

// ============================================================================
// FINALE SYNTHESIS
// ============================================================================

/// Synthesizes the Finale archetype, scores, tiers, badges, headline stats, executive roast
/// and compliment. Hooks/share/caption are filled later by [`finalize_report`].
pub fn synthesize_finale(
    act1: &LaptopAct,
    act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
) -> FinaleSummary {
    let scores = archetype_scores(act1, act2, act3, act4);
    let arch = winner(&scores);
    let f = Facts::new(act1, act2, act3, act4, 0);

    FinaleSummary {
        archetype_title: arch.title().to_string(),
        archetype_subtitle: arch.subtitle().to_string(),
        archetype_tagline: tagline(arch, &f),
        chaos_score: compute_chaos_score(act1, act2, act3, act4),
        caffeine_index: compute_caffeine_index(act1, act2, act3, act4),
        badges: build_badges(act1, act2, act3, act4, &f),
        headline_stats: build_headline_stats(act1, act2, act3, act4, &f),
        executive_roast: build_executive_roast(arch, &f),
        executive_roast_safe: build_executive_roast(arch, &f.share_safe()),
        archetype_emoji: arch.emoji().to_string(),
        archetype_mix: archetype_mix(&scores, arch),
        compliment: build_compliment(arch, &f),
        tiers: build_tiers(&f),
        ..Default::default()
    }
}

/// Fill every derived, share-facing field on a finished report: `share`, `links`,
/// finale hooks/hook text/caption (and archetype mix/emoji/tiers/compliment if missing).
/// Call once after acts + finale exist (scan and demo); calling again is safe and
/// recomputes everything (e.g. with a user hook template).
/// `hook_template` = user override (`--hook` / WORKWRAPPED_HOOK); None = auto-pick.
pub fn finalize_report(report: &mut WrappedReport, hook_template: Option<&str>) {
    report.links = crate::links::share_links();

    let f = Facts::from_report(report);
    let scores = archetype_scores(
        &report.act1_laptop,
        &report.act2_agents,
        &report.act3_graveyard,
        &report.act4_torture,
    );
    let computed = winner(&scores);
    // Prefer the archetype already on the finale (if it is one of ours).
    let arch = Arch::from_title(&report.finale.archetype_title).unwrap_or(computed);

    let fin = &mut report.finale;
    if fin.archetype_title.is_empty() {
        fin.archetype_title = arch.title().to_string();
        fin.archetype_subtitle = arch.subtitle().to_string();
        fin.archetype_tagline = tagline(arch, &f);
    }
    if fin.archetype_emoji.is_empty() {
        fin.archetype_emoji = Arch::from_title(&fin.archetype_title)
            .map(|a| a.emoji())
            .unwrap_or("✨")
            .to_string();
    }
    if fin.archetype_mix.is_empty() {
        fin.archetype_mix = archetype_mix(&scores, arch);
    }
    if fin.compliment.is_empty() {
        fin.compliment = build_compliment(arch, &f);
    }
    if fin.tiers.is_empty() {
        fin.tiers = build_tiers(&f);
    }
    if fin.executive_roast_safe.is_empty() {
        fin.executive_roast_safe = build_executive_roast(arch, &f.share_safe());
    }

    let candidates = build_hook_candidates(&f);
    fin.hooks = candidates.iter().map(|c| c.hook.clone()).collect();

    let tiers = build_tiers(&f);
    fin.hook_vars = build_hook_vars(&f, arch, fin.chaos_score, fin.caffeine_index, &tiers);

    // The top non-sensitive BUILT-IN template. This is the only template whose rendering
    // may ever leave the machine (`share.hook`).
    let auto_template = candidates
        .iter()
        .find(|c| !c.hook.sensitive)
        .map(|c| c.template.clone())
        .unwrap_or_else(|| {
            "My {year}: chaos score {chaos}/100, caffeine index {caffeine}/100.".to_string()
        });
    let share_hook = render_hook(&auto_template, &fin.hook_vars);

    // A user template (`--hook` / WORKWRAPPED_HOOK) is free text: local display only.
    let user_template = hook_template.map(str::trim).filter(|t| !t.is_empty());
    fin.hook_template = match user_template {
        Some(t) => t.to_string(),
        None => auto_template,
    };
    fin.hook = render_hook(&fin.hook_template, &fin.hook_vars);

    report.share = build_share(report, arch, &scores, &tiers, share_hook);
    report.finale.share_caption = build_caption(report, arch, &candidates);
}

// ============================================================================
// TAGLINE / ROAST / COMPLIMENT
// ============================================================================

fn tagline(arch: Arch, f: &Facts) -> String {
    match arch {
        Arch::VibeArchitect => {
            if f.late_commits >= 10 {
                format!(
                    "Shipped {} between midnight and 5 AM while everyone else slept and the fan curve hit takeoff.",
                    plural(f.late_commits, "commit", "commits")
                )
            } else {
                "Ships the cleanest refactors after midnight while everyone else is asleep and the fan curve hits takeoff.".to_string()
            }
        }
        Arch::PromptCommander => match &f.died {
            Some(m) => format!(
                "Started the year saying \"please\". By {m}, it was ALL CAPS and no punctuation."
            ),
            None => "Started January saying \"please\" and ended December arguing with a reasoning model in ALL CAPS.".to_string(),
        },
        Arch::WeekendFounder => {
            if f.dead_gb >= 0.1 {
                format!(
                    "Every Friday night is a billion-dollar repo; every Monday it joins {} GB of orphaned build artifacts.",
                    dec1(f.dead_gb)
                )
            } else {
                "Every Friday night is a billion-dollar repo; every Monday morning is a tombstone.".to_string()
            }
        }
        Arch::CorporatePhantom => "Green dot on Slack, three tabs of Levels.fyi, and a mysteriously active delivery tracker before lunch.".to_string(),
        Arch::MeetingSurvivor => {
            if f.meeting_hours >= 1.0 {
                format!(
                    "Sat through {} hours of could-have-been-an-email while bookmarking tutorials for a future lifetime.",
                    group(round_u(f.meeting_hours))
                )
            } else {
                "Turned \"could have been an email\" into a full-contact sport while bookmarking tutorials for a future lifetime.".to_string()
            }
        }
        Arch::SiliconTaskmaster => {
            if f.uptime_days >= 1.0 {
                format!(
                    "Kept the laptop awake {} days straight and treats every reboot prompt as a personal insult.",
                    dec1(f.uptime_days)
                )
            } else {
                "Treats reboot prompts as personal insults and solves every software disagreement with kill -9.".to_string()
            }
        }
    }
}

/// Stat keys an archetype's own roast variants talk about (excluded from the bonus line).
fn arch_keys(arch: Arch) -> &'static [&'static str] {
    match arch {
        Arch::VibeArchitect => &["late", "late_visits"],
        Arch::PromptCommander => &["rage", "decay", "spend", "prompts"],
        Arch::WeekendFounder => &["abandoned", "dead_gb", "stashes"],
        Arch::CorporatePhantom => &["job", "shop"],
        Arch::MeetingSurvivor => &["meet_hours", "fri", "b2b"],
        Arch::SiliconTaskmaster => &["uptime", "crashes", "danger"],
    }
}

fn main_roast(arch: Arch, f: &Facts) -> String {
    match arch {
        Arch::VibeArchitect => {
            if f.commits >= 100 && f.late_pct >= 20.0 {
                format!(
                    "{}% of your commits landed between midnight and 5 AM. Your circadian rhythm filed for divorce and your git log got custody.",
                    pct_str(f.late_pct)
                )
            } else if f.late_commits >= 30 {
                format!(
                    "{} after midnight. Sleep is apparently a feature you scoped out of the MVP.",
                    plural(f.late_commits, "commit", "commits")
                )
            } else if f.late_visits >= 500 {
                format!(
                    "{} after dark. Your browser has seen more of 2 AM than your pillow has.",
                    plural(f.late_visits, "page load", "page loads")
                )
            } else {
                "Your best ideas arrive after midnight, which is rough on everyone who books standups at 9.".to_string()
            }
        }
        Arch::PromptCommander => {
            if f.prompts >= 100 && f.rage_pct >= 15.0 {
                let syco = if f.syco >= 10 {
                    format!(
                        " The model apologized {}, which somehow made it worse.",
                        plural(f.syco, "time", "times")
                    )
                } else {
                    String::new()
                };
                format!(
                    "{}% of your {} prompts were pure rage.{syco}",
                    pct_str(f.rage_pct),
                    group(f.prompts)
                )
            } else if f.polite_drop() >= 20.0 {
                format!(
                    "You opened the year {}% polite and closed it at {}%. That's not a decay curve, that's a cliff dive.",
                    pct_str(f.polite_start.unwrap_or(0.0)),
                    pct_str(f.polite_end.unwrap_or(0.0))
                )
            } else if f.spend >= 500.0 {
                format!(
                    "You spent ≈{} on tokens arguing with autocomplete, and it argued back {} times.",
                    usd(f.spend),
                    group(f.prompts.max(f.syco))
                )
            } else if f.prompts > 0 {
                format!(
                    "{} across {}: less a workflow, more a long-distance relationship with a model.",
                    plural(f.prompts, "prompt", "prompts"),
                    plural(f.sessions, "session", "sessions")
                )
            } else {
                "You manage your agents like a startup CEO manages interns: loudly and at all hours.".to_string()
            }
        }
        Arch::WeekendFounder => {
            if f.abandoned >= 10 {
                format!(
                    "{} went from \"this is the one\" to tombstone within 72 hours. Your domain registrar thanks you for your service.",
                    plural(f.abandoned, "side project", "side projects")
                )
            } else if f.dead_gb >= 5.0 {
                format!(
                    "{} GB of node_modules and target/ folders still guard projects nobody will open again. That's not a graveyard, it's a mausoleum.",
                    dec1(f.dead_gb)
                )
            } else if f.abandoned >= 2 {
                format!(
                    "{} started with total conviction and abandoned before the first Monday standup.",
                    plural(f.abandoned, "weekend project", "weekend projects")
                )
            } else if f.stashes >= 10 {
                format!(
                    "{} aging like wine nobody will ever drink.",
                    plural(f.stashes, "git stash", "git stashes")
                )
            } else {
                "You start things with incredible energy. Finishing them is a next-quarter problem."
                    .to_string()
            }
        }
        Arch::CorporatePhantom => {
            if f.job >= 50 {
                format!(
                    "{} during business hours. Your green Slack dot is doing heroic, unpaid work.",
                    plural(f.job, "job-board visit", "job-board visits")
                )
            } else if f.shop >= 50 {
                format!(
                    "{} between 9 and 6. Procurement would like a word.",
                    plural(f.shop, "shopping visit", "shopping visits")
                )
            } else {
                "Present in every channel, accountable in none: a true ghost in the org chart."
                    .to_string()
            }
        }
        Arch::MeetingSurvivor => {
            if f.meeting_hours >= 100.0 {
                format!(
                    "{} hours of meetings, or {} full 40-hour work weeks. Your calendar is a hostage situation with recurring invites.",
                    group(round_u(f.meeting_hours)),
                    dec1(f.meeting_hours / 40.0)
                )
            } else if f.fri >= 5 {
                format!(
                    "{} survived. You deserve hazard pay and a long weekend.",
                    plural(
                        f.fri,
                        "Friday-after-4pm meeting",
                        "Friday-after-4pm meetings"
                    )
                )
            } else if f.b2b >= 10 {
                format!(
                    "{}. Bathroom breaks are now a calendar block.",
                    plural(f.b2b, "back-to-back marathon", "back-to-back marathons")
                )
            } else {
                "You have more recurring invites than your codebase has tests.".to_string()
            }
        }
        Arch::SiliconTaskmaster => {
            if f.uptime_days >= 7.0 {
                format!(
                    "{} days without a reboot. Your laptop is drafting a complaint to HR.",
                    dec1(f.uptime_days)
                )
            } else if f.crashes >= 5 {
                format!(
                    "{} and you kept going like nothing happened. Resilience or denial? Yes.",
                    plural(f.crashes, "crash", "crashes")
                )
            } else if f.danger() >= 20 {
                let mut parts = Vec::new();
                if f.force > 0 {
                    parts.push(plural(f.force, "force-push", "force-pushes"));
                }
                if f.rmrf > 0 {
                    parts.push(format!("{} rm -rf", group(f.rmrf)));
                }
                if f.kill9 > 0 {
                    parts.push(format!("{} kill -9", group(f.kill9)));
                }
                format!(
                    "{}: you don't debug, you negotiate with force.",
                    capitalize(&join_and(&parts))
                )
            } else {
                "You treat reboot prompts as personal insults and every hung process as a hostage negotiation.".to_string()
            }
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Strongest cross-act jab that the main roast didn't already cover.
fn bonus_roast(arch: Arch, f: &Facts) -> Option<String> {
    let own = arch_keys(arch);
    // (key, strength = value / threshold, line)
    let mut cands: Vec<(&str, f64, String)> = Vec::new();
    if f.spend >= 50.0 {
        cands.push((
            "spend",
            f.spend / 50.0,
            format!(
                "Meanwhile your agents ran up ≈{} in tokens, which is a lot to pay to be told you're absolutely right.",
                usd(f.spend)
            ),
        ));
    }
    if f.agent_commits >= 10 && f.agent_pct >= 5.0 {
        cands.push((
            "agent_commits",
            f.agent_pct / 5.0,
            format!(
                "Bright side: agents co-signed {}% of your commits, so the pair programming is going great.",
                pct_str(f.agent_pct)
            ),
        ));
    }
    if f.uptime_days >= 3.0 {
        cands.push((
            "uptime",
            f.uptime_days / 3.0,
            format!(
                "All on a laptop that went {} days without a reboot.",
                dec1(f.uptime_days)
            ),
        ));
    }
    if f.meeting_hours >= 40.0 {
        cands.push((
            "meet_hours",
            f.meeting_hours / 40.0,
            format!(
                "And you still found time for {} hours of meetings.",
                group(round_u(f.meeting_hours))
            ),
        ));
    }
    if f.abandoned >= 3 {
        cands.push((
            "abandoned",
            f.abandoned as f64 / 3.0,
            format!(
                "Plus {} that never saw a second Monday.",
                plural(f.abandoned, "weekend project", "weekend projects")
            ),
        ));
    }
    if f.late_commits >= 20 && f.late_pct >= 10.0 {
        cands.push((
            "late",
            f.late_pct / 10.0,
            format!(
                "And {} landed after midnight, so sleep was clearly optional.",
                plural(f.late_commits, "commit", "commits")
            ),
        ));
    }
    if f.rage >= 50 && f.rage_pct >= 10.0 {
        cands.push((
            "rage",
            f.rage_pct / 10.0,
            format!(
                "And {} were typed in pure rage.",
                plural(f.rage, "prompt", "prompts")
            ),
        ));
    }
    if f.dead_gb >= 2.0 {
        cands.push((
            "dead_gb",
            f.dead_gb / 2.0,
            format!(
                "Also: {} GB of build artifacts are still haunting your disk.",
                dec1(f.dead_gb)
            ),
        ));
    }
    if f.crashes >= 5 {
        cands.push((
            "crashes",
            f.crashes as f64 / 5.0,
            format!(
                "{} didn't slow you down either.",
                capitalize(&plural(f.crashes, "crash", "crashes"))
            ),
        ));
    }
    cands
        .into_iter()
        .filter(|(k, _, _)| !own.contains(k))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(_, _, line)| line)
}

fn build_executive_roast(arch: Arch, f: &Facts) -> String {
    let main = main_roast(arch, f);
    match bonus_roast(arch, f) {
        Some(b) => format!("{main} {b}"),
        None => main,
    }
}

fn build_compliment(arch: Arch, f: &Facts) -> String {
    let shipped = if f.commits >= 50 {
        format!(
            "{} this year. Whatever else happened, you shipped. ",
            plural(f.commits, "commit", "commits")
        )
    } else {
        String::new()
    };
    let warm = match arch {
        Arch::VibeArchitect => "Real builders build when the idea shows up, and yours kept showing up. Now go get some sleep.",
        Arch::PromptCommander => "You never stopped pushing the tools until they worked for you. That's not rage, that's standards.",
        Arch::WeekendFounder => "Every abandoned repo taught the next one something. Founders don't fail; they iterate.",
        Arch::CorporatePhantom => "You kept the lights on and your options open. That's not slacking, that's strategy.",
        Arch::MeetingSurvivor => "You absorbed the meetings so your team could focus. Unsung hero energy.",
        Arch::SiliconTaskmaster => "Your machine never quit because you never did. Reboot it, then reboot yourself.",
    };
    format!("{shipped}{warm}")
}

// ============================================================================
// TIERS
// ============================================================================

fn tier(metric: &str, tier: &str, emoji: &str) -> TierLabel {
    debug_assert!(
        TIER_NAMES.contains(&(metric, tier, emoji)),
        "tier ({metric}, {tier}, {emoji}) missing from model::TIER_NAMES"
    );
    TierLabel {
        metric: metric.to_string(),
        tier: tier.to_string(),
        emoji: emoji.to_string(),
    }
}

fn rage_tier(f: &Facts) -> Option<TierLabel> {
    if !f.prompts_ok() {
        return None;
    }
    let p = f.rage_pct;
    Some(match p {
        _ if p < 2.0 => tier("Rage", "Zen", "🧘"),
        _ if p < 8.0 => tier("Rage", "Testy", "😤"),
        _ if p < 20.0 => tier("Rage", "Feral", "🐺"),
        _ => tier("Rage", "Unhinged", "🌋"),
    })
}

fn night_tier(f: &Facts) -> Option<TierLabel> {
    if f.commits < 20 {
        return None;
    }
    let p = f.late_pct;
    Some(match p {
        _ if p < 2.0 => tier("Night Owl", "Early Bird", "🐦"),
        _ if p < 8.0 => tier("Night Owl", "Night Shift", "🌙"),
        _ if p < 20.0 => tier("Night Owl", "Night Owl", "🦉"),
        _ => tier("Night Owl", "Vampire", "🧛"),
    })
}

fn uptime_tier(f: &Facts) -> Option<TierLabel> {
    if !f.hardware_on || f.uptime_days <= 0.0 {
        return None;
    }
    let d = f.uptime_days;
    Some(match d {
        _ if d < 1.0 => tier("Uptime", "Well Rested", "😴"),
        _ if d < 3.0 => tier("Uptime", "Light Sleeper", "💡"),
        _ if d < 7.0 => tier("Uptime", "Marathoner", "🏃"),
        _ if d < 14.0 => tier("Uptime", "Iron Laptop", "🔋"),
        _ => tier("Uptime", "Undead", "🧟"),
    })
}

fn graveyard_tier(f: &Facts) -> Option<TierLabel> {
    if !f.graveyard_on || f.repos == 0 {
        return None;
    }
    Some(match f.abandoned {
        0 => tier("Graveyard", "Finisher", "✅"),
        1..=2 => tier("Graveyard", "Tinkerer", "🔧"),
        3..=9 => tier("Graveyard", "Serial Starter", "🚀"),
        10..=24 => tier("Graveyard", "Graveyard Keeper", "🪦"),
        _ => tier("Graveyard", "Necromancer", "💀"),
    })
}

fn spend_tier(f: &Facts) -> Option<TierLabel> {
    if f.spend <= 0.0 {
        return None;
    }
    let s = f.spend;
    Some(match s {
        _ if s < 20.0 => tier("Spend", "Free Tier", "🆓"),
        _ if s < 200.0 => tier("Spend", "Hobbyist", "☕"),
        _ if s < 1000.0 => tier("Spend", "Power User", "⚡"),
        _ if s < 5000.0 => tier("Spend", "Whale", "🐋"),
        _ => tier("Spend", "Kraken", "🦑"),
    })
}

fn politeness_tier(f: &Facts) -> Option<TierLabel> {
    if !f.prompts_ok() {
        return None;
    }
    let p = f.polite_pct;
    Some(match p {
        _ if p < 2.0 => tier("Politeness", "Drill Sergeant", "🪖"),
        _ if p < 8.0 => tier("Politeness", "Straight Shooter", "🎯"),
        _ if p < 20.0 => tier("Politeness", "Professional", "💼"),
        _ if p < 40.0 => tier("Politeness", "Courteous", "🎩"),
        _ => tier("Politeness", "Saint", "😇"),
    })
}

fn build_tiers(f: &Facts) -> Vec<TierLabel> {
    [
        rage_tier(f),
        politeness_tier(f),
        spend_tier(f),
        night_tier(f),
        graveyard_tier(f),
        uptime_tier(f),
    ]
    .into_iter()
    .flatten()
    .collect()
}

// ============================================================================
// SCORES
// ============================================================================

fn compute_chaos_score(
    act1: &LaptopAct,
    act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
) -> u8 {
    let mut score = 0.0_f64;

    // Act I chaos: stealth browsing, shame files, screenshot hoard
    score += ((act1.work_hour_job_hunting_visits + act1.work_hour_shopping_visits) as f64 / 35.0)
        .min(18.0);
    score += (act1.final_v2_shame_files.len() as f64 * 2.5).min(10.0);
    score += (act1.screenshot_count as f64 / 150.0).min(6.0);

    // Act II chaos: rage prompts, ALL CAPS, retry loops, zombie MCPs
    score += (act2.rage_prompts as f64 / 45.0).min(14.0);
    score += (act2.all_caps_prompts as f64 / 20.0).min(6.0);
    if let Some(ref rl) = act2.longest_retry_loop {
        score += (rl.streak as f64 * 0.7).min(8.0);
    }
    score += (act2.zombie_mcp_servers.len() as f64 * 1.5).min(6.0);

    // Act III chaos: force pushes, rm -rf, swear commits, weekend startups, stashes
    score += (act3.force_push_count as f64 / 4.0).min(8.0);
    score += (act3.rm_rf_count as f64 / 25.0).min(6.0);
    score += (act3.swear_commits as f64 / 8.0).min(8.0);
    score += (act3.weekend_startups_abandoned as f64 * 1.2).min(8.0);

    // Act IV chaos: crashes, Friday ambushes, repeated search amnesia
    score += (act4.unexpected_reboots_or_crashes as f64 * 1.2).min(8.0);
    score += (act4.friday_after_4pm_ambushes as f64 * 0.8).min(6.0);
    score += (act4.repeated_search_amnesia.len() as f64 * 0.8).min(6.0);

    score.round().clamp(0.0, 100.0) as u8
}

fn compute_caffeine_index(
    act1: &LaptopAct,
    act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
) -> u8 {
    let mut index = 0.0_f64;

    index += (act1.late_night_visits as f64 / 350.0).min(24.0);
    if act1.available && (act1.peak_hour >= 22 || act1.peak_hour <= 4) {
        index += 14.0;
    }
    index += (act2.total_user_prompts as f64 / 240.0).min(18.0);
    index += (act3.late_night_commits as f64 / 15.0).min(20.0);
    index += (act4.longest_uptime_streak_days * 1.1).min(18.0);
    index += (act4.back_to_back_marathons as f64 * 0.4).min(10.0);
    if act4.latest_lid_close_time.is_some() {
        index += 8.0;
    }

    index.round().clamp(0.0, 100.0) as u8
}

// ============================================================================
// BADGES (only unlock on meaningful numbers; details mention nonzero parts only)
// ============================================================================

/// Every badge title this module can award locally. Only those also in
/// [`BADGE_TITLES`] (no job/shopping/calendar badges) ever reach the share payload.
#[cfg(test)]
const ALL_BADGE_TITLES: &[&str] = &[
    "AI Couple's Counseling",
    "Prompt Machine",
    "Pair Programming Pro",
    "Graveyard Curator",
    "Commit Archeologist",
    "Live Dangerously",
    "Silicon Endurance",
    "Calendar Gladiator",
    "Goldfish Search Memory",
    "Docs Spelunker",
    "On-The-Clock Strategist",
    "Digital Packrat",
    "Nocturnal Committer",
    "Local Legend",
];

fn badge(icon: &str, title: &str, detail: String) -> AwardBadge {
    AwardBadge {
        icon: icon.to_string(),
        title: title.to_string(),
        detail,
    }
}

fn build_badges(
    _act1: &LaptopAct,
    _act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
    f: &Facts,
) -> Vec<AwardBadge> {
    let mut badges = Vec::new();

    // Agents
    if f.prompts >= 50 && (f.died.is_some() || f.rage >= 10) {
        let mut parts = Vec::new();
        if f.rage > 0 {
            parts.push(plural(f.rage, "rage prompt", "rage prompts"));
        }
        if f.syco > 0 {
            parts.push(plural(f.syco, "agent apology", "agent apologies"));
        }
        let detail = match (&f.died, parts.is_empty()) {
            (Some(m), true) => format!("Politeness flatlined in {m}"),
            (Some(m), false) => format!("Politeness flatlined in {m} ({})", join_and(&parts)),
            (None, _) => format!(
                "{} out of {}",
                capitalize(&join_and(&parts)),
                plural(f.prompts, "prompt", "prompts")
            ),
        };
        badges.push(badge("🤖", "AI Couple's Counseling", detail));
    } else if f.prompts >= 50 {
        let spend = if f.spend >= 1.0 {
            format!(" (≈{} est. token burn)", usd(f.spend))
        } else {
            String::new()
        };
        badges.push(badge(
            "🤖",
            "Prompt Machine",
            format!(
                "{} across {}{spend}",
                plural(f.prompts, "prompt", "prompts"),
                plural(f.sessions, "session", "sessions")
            ),
        ));
    }

    // Agent co-authorship (a good thing)
    if f.agent_commits >= 10 {
        badges.push(badge(
            "🤝",
            "Pair Programming Pro",
            format!(
                "{} co-signed by coding agents ({}% of your year)",
                plural(f.agent_commits, "commit", "commits"),
                pct_str(f.agent_pct)
            ),
        ));
    }

    // Graveyard
    if f.abandoned >= 2 || f.dead_gb >= 1.0 {
        let mut parts = Vec::new();
        if f.abandoned > 0 {
            parts.push(plural(
                f.abandoned,
                "abandoned weekend project",
                "abandoned weekend projects",
            ));
        }
        if f.dead_gb >= 0.1 {
            parts.push(format!("{} GB of dormant build fossils", dec1(f.dead_gb)));
        }
        badges.push(badge(
            "🪦",
            "Graveyard Curator",
            capitalize(&join_and(&parts)),
        ));
    } else if f.commits >= 100 {
        badges.push(badge(
            "🪦",
            "Commit Archeologist",
            format!(
                "{} dug up across {}",
                plural(f.commits, "commit", "commits"),
                plural(act3.repos_scanned, "local repository", "local repositories")
            ),
        ));
    }

    // Terminal danger
    if f.danger() >= 5 {
        let mut parts = Vec::new();
        if f.force > 0 {
            parts.push(plural(f.force, "force-push", "force-pushes"));
        }
        if f.rmrf > 0 {
            parts.push(plural(f.rmrf, "rm -rf invocation", "rm -rf invocations"));
        }
        if f.kill9 > 0 {
            parts.push(plural(f.kill9, "kill -9 verdict", "kill -9 verdicts"));
        }
        badges.push(badge(
            "🔥",
            "Live Dangerously",
            capitalize(&join_and(&parts)),
        ));
    }

    // Hardware endurance
    if f.uptime_days >= 3.0 || f.crashes >= 3 {
        let mut parts = Vec::new();
        if f.uptime_days >= 1.0 {
            parts.push(format!("{}-day uptime streak", dec1(f.uptime_days)));
        }
        if f.sleep_wake > 0 {
            parts.push(plural(
                f.sleep_wake,
                "sleep/wake cycle",
                "sleep/wake cycles",
            ));
        }
        if f.crashes > 0 {
            parts.push(plural(f.crashes, "crash survived", "crashes survived"));
        }
        badges.push(badge(
            "🔋",
            "Silicon Endurance",
            capitalize(&join_and(&parts)),
        ));
    }

    // Calendar / search amnesia / docs
    if f.meeting_hours >= 10.0 {
        let mut parts = vec![format!("{} meeting hours", group(round_u(f.meeting_hours)))];
        if f.b2b > 0 {
            parts.push(plural(
                f.b2b,
                "back-to-back marathon",
                "back-to-back marathons",
            ));
        }
        if f.fri > 0 {
            parts.push(plural(f.fri, "Friday 4pm ambush", "Friday 4pm ambushes"));
        }
        badges.push(badge("📅", "Calendar Gladiator", join_and(&parts)));
    } else if f.amnesia_top >= 5 {
        let q = act4
            .repeated_search_amnesia
            .first()
            .map(|q| q.name.as_str())
            .unwrap_or("the same thing");
        badges.push(badge(
            "🧠",
            "Goldfish Search Memory",
            format!(
                "Searched \"{q}\" {} without committing it to long-term RAM",
                plural(f.amnesia_top, "time", "times")
            ),
        ));
    } else if f.spirals >= 5 {
        badges.push(badge(
            "📚",
            "Docs Spelunker",
            format!(
                "{} deep enough to need a rope",
                capitalize(&plural(
                    f.spirals,
                    "documentation spiral",
                    "documentation spirals"
                ))
            ),
        ));
    }

    // Stealth browsing / packrat
    if f.job + f.shop >= 10 {
        let mut parts = Vec::new();
        if f.job > 0 {
            parts.push(plural(f.job, "job-board visit", "job-board visits"));
        }
        if f.shop > 0 {
            parts.push(plural(f.shop, "shopping tab", "shopping tabs"));
        }
        badges.push(badge(
            "🕵️",
            "On-The-Clock Strategist",
            format!("{} during business hours", capitalize(&join_and(&parts))),
        ));
    } else if f.screenshots >= 50 || f.unread_bm >= 20 {
        let mut parts = Vec::new();
        if f.screenshots > 0 {
            parts.push(plural(f.screenshots, "screenshot", "screenshots"));
        }
        if f.unread_bm > 0 {
            parts.push(plural(
                f.unread_bm,
                "unopened bookmark",
                "unopened bookmarks",
            ));
        }
        badges.push(badge(
            "📸",
            "Digital Packrat",
            format!("{} archived for eternity", capitalize(&join_and(&parts))),
        ));
    }

    // Night commits
    if f.late_commits >= 50 {
        badges.push(badge(
            "🦉",
            "Nocturnal Committer",
            format!(
                "{} pushed between midnight and 5 AM",
                capitalize(&plural(f.late_commits, "commit", "commits"))
            ),
        ));
    }

    badges.truncate(MAX_BADGES);
    if badges.is_empty() {
        badges.push(badge(
            "🏠",
            "Local Legend",
            "This whole recap was computed on your own machine. Zero bytes uploaded.".to_string(),
        ));
    }
    badges
}

// ============================================================================
// HEADLINE STATS (weak/empty stats are skipped)
// ============================================================================

fn stat(label: &str, value: String, act: &str) -> HeadlineStat {
    HeadlineStat {
        label: label.to_string(),
        value,
        act: act.to_string(),
    }
}

fn build_headline_stats(
    act1: &LaptopAct,
    act2: &AgentTherapyAct,
    act3: &DevGraveyardAct,
    act4: &TortureAndCalendarAct,
    f: &Facts,
) -> Vec<HeadlineStat> {
    let mut stats = Vec::with_capacity(8);

    // Receipt lines are share-safe by construction: nothing here derives from job
    // hunting, shopping, meetings or classified browsing domains / search queries.
    if act1.available {
        if f.screenshots > 0 {
            stats.push(stat("Screenshots Hoarded", group(f.screenshots), "Act I"));
        } else if f.late_visits > 0 {
            stats.push(stat("Late-Night Page Loads", group(f.late_visits), "Act I"));
        }
        if f.unread_bm > 0 {
            stats.push(stat(
                "Bookmark Graveyard",
                format!("{} unread", group(f.unread_bm)),
                "Act I",
            ));
        } else if act1.total_visits > 0 {
            stats.push(stat("Pages Visited", group(act1.total_visits), "Act I"));
        }
    }

    if act2.available && f.prompts > 0 {
        stats.push(stat("Agent Prompts Sent", group(f.prompts), "Act II"));
        if f.spend >= 1.0 {
            stats.push(stat("Est. Token Spend", usd(f.spend), "Act II"));
        } else if f.zombie_usd >= 0.01 {
            stats.push(stat("Zombie MCP Tax", usd(f.zombie_usd), "Act II"));
        }
    }

    if act3.available {
        if f.dead_gb >= 0.1 {
            stats.push(stat(
                "Dead Artifact Tax",
                format!("{} GB", dec1(f.dead_gb)),
                "Act III",
            ));
        }
        if f.abandoned > 0 {
            stats.push(stat("Abandoned Startups", group(f.abandoned), "Act III"));
        } else if f.commits > 0 {
            stats.push(stat("Commits", group(f.commits), "Act III"));
        }
    }

    if act4.available {
        if f.uptime_days > 0.0 {
            stats.push(stat(
                "Longest Uptime Streak",
                format!("{} days", dec1(f.uptime_days)),
                "Act IV",
            ));
        }
        if f.crashes > 0 {
            stats.push(stat("Crashes Survived", group(f.crashes), "Act IV"));
        } else if f.sleep_wake > 0 {
            stats.push(stat("Sleep/Wake Cycles", group(f.sleep_wake), "Act IV"));
        }
    }

    stats.truncate(8);
    stats
}

// ============================================================================
// STORY HOOKS
// ============================================================================

struct HookCand {
    hook: StoryHook,
    /// Cover template using only `hook_vars` placeholders.
    template: String,
    /// Short first-person fragment for the share caption ("23 dead side projects").
    caption: String,
}

#[allow(clippy::too_many_arguments)]
fn cand(
    id: &str,
    act: &str,
    setup: String,
    value: String,
    value_num: f64,
    punchline: String,
    comparison: String,
    score: f64,
    sensitive: bool,
    template: &str,
    caption: String,
) -> HookCand {
    HookCand {
        hook: StoryHook {
            id: id.to_string(),
            act: act.to_string(),
            setup,
            value,
            value_num,
            punchline,
            comparison,
            score: (score.clamp(0.0, 100.0) * 10.0).round() / 10.0,
            sensitive,
        },
        template: template.to_string(),
        caption,
    }
}

fn build_hook_candidates(f: &Facts) -> Vec<HookCand> {
    let mut c: Vec<HookCand> = Vec::new();
    let yr = if f.year > 0 {
        format!(" in {}", f.year)
    } else {
        String::new()
    };

    // ---------------- Act II: agents ----------------
    if f.agents_on && f.prompts >= 50 {
        let per_day = f.prompts as f64 / f.days;
        let comparison = if per_day >= 1.0 {
            format!("≈ {} a day, weekends included.", group(round_u(per_day)))
        } else {
            format!(
                "≈ {} a week.",
                group(round_u(f.prompts as f64 / f.weeks()).max(1))
            )
        };
        let (punch, tpl) = if f.rage > 0 {
            (
                format!(
                    "prompts. {} of them were angry.",
                    group(f.rage)
                ),
                "You sent your coding agents {prompts} prompts in {year}. {rage_prompts} of them were angry.",
            )
        } else {
            (
                "prompts. Not one of them angry. Who raised you?".to_string(),
                "You sent your coding agents {prompts} prompts in {year}.",
            )
        };
        c.push(cand(
            "prompts",
            "act2",
            "This year you sent your coding agents".to_string(),
            group(f.prompts),
            f.prompts as f64,
            punch,
            comparison,
            60.0 + 30.0 * mag(f.prompts as f64, 50.0, 10_000.0),
            false,
            tpl,
            format!("{} prompts to my coding agents", group(f.prompts)),
        ));
    }

    if f.prompts >= 50 && f.rage >= 20 {
        c.push(cand(
            "rage",
            "act2",
            "Prompts typed in pure, undiluted rage:".to_string(),
            group(f.rage),
            f.rage as f64,
            format!(
                "rage prompts. That's {}% of everything you typed at a model.",
                pct_str(f.rage_pct)
            ),
            cadence(f, f.rage, "rage prompts"),
            55.0 + 35.0 * mag(f.rage_pct, 5.0, 40.0),
            false,
            "{rage_prompts} of your {prompts} prompts were pure rage. That's {rage_pct}%.",
            format!("{} rage prompts", group(f.rage)),
        ));
    }

    if f.spend >= 5.0 {
        c.push(cand(
            "spend",
            "act2",
            "Your coding agents quietly ran up an estimated".to_string(),
            usd(f.spend),
            (f.spend * 100.0).round() / 100.0,
            "in tokens (estimated at API list prices).".to_string(),
            spend_comparison(f.spend),
            50.0 + 45.0 * mag(f.spend, 5.0, 5_000.0),
            false,
            "Your coding agents burned ≈{spend_usd} in tokens{year_suffix}.",
            format!("≈{} of tokens", usd(f.spend)),
        ));
    }

    if f.tokens >= 1_000_000 {
        c.push(cand(
            "tokens",
            "act2",
            "Tokens your agents chewed through:".to_string(),
            compact(f.tokens),
            f.tokens as f64,
            "tokens read, written and re-read on your behalf.".to_string(),
            format!(
                "≈ {} copies of War and Peace (~780k tokens each).",
                war_and_peace(f.tokens)
            ),
            45.0 + 40.0 * mag(f.tokens as f64, 1e6, 2e10),
            false,
            "Your agents chewed through {tokens} tokens. That's {war_and_peace} copies of War and Peace.",
            format!("{} tokens", compact(f.tokens)),
        ));
    }

    if let (Some(start), Some(end)) = (f.polite_start, f.polite_end) {
        let drop = start - end;
        if drop >= 15.0 && f.prompts >= 50 {
            let punch = match &f.died {
                Some(m) => format!("polite. Politeness officially died in {m}."),
                None => "polite. Manners: deprecated.".to_string(),
            };
            c.push(cand(
                "politeness_decay",
                "act2",
                format!("You started the year {}% polite to your agents. You finished at", pct_str(start)),
                format!("{}%", pct_str(end)),
                (end * 10.0).round() / 10.0,
                punch,
                format!("A {}-point drop in one year.", round_u(drop)),
                50.0 + 40.0 * mag(drop, 15.0, 70.0),
                false,
                "You started {year} {polite_start_pct}% polite to your agents. You ended it at {polite_end_pct}%.",
                format!("politeness down from {}% to {}%", pct_str(start), pct_str(end)),
            ));
        }
    }

    if f.syco >= 20 {
        c.push(cand(
            "sycophancy",
            "act2",
            "Times your agent apologized or told you you were absolutely right:".to_string(),
            group(f.syco),
            f.syco as f64,
            "apologies and \"You're absolutely right!\"s.".to_string(),
            cadence(f, f.syco, "of them"),
            40.0 + 40.0 * mag(f.syco as f64, 20.0, 5_000.0),
            false,
            "Your agents told you you were absolutely right {sycophancy} times.",
            format!("{} \"you're absolutely right\"s", group(f.syco)),
        ));
    }

    if f.zombie_n > 0 && f.zombie_usd >= 5.0 {
        c.push(cand(
            "zombie_mcp",
            "act2",
            format!(
                "Context rent paid for {} you never called once:",
                plural(f.zombie_n, "MCP server", "MCP servers")
            ),
            usd(f.zombie_usd),
            (f.zombie_usd * 100.0).round() / 100.0,
            "spent loading tools nobody used.".to_string(),
            spend_comparison(f.zombie_usd),
            30.0 + 30.0 * mag(f.zombie_usd, 5.0, 200.0),
            false,
            &format!(
                "You paid {} in context rent for MCP servers you never called.",
                usd(f.zombie_usd)
            ),
            format!("{} on MCP servers I never called", usd(f.zombie_usd)),
        ));
    }

    if f.retry >= 5 {
        c.push(cand(
            "retry_loop",
            "act2",
            "Longest streak of the exact same failing attempt:".to_string(),
            format!("{}×", group(f.retry)),
            f.retry as f64,
            "identical retries in a row. Same command, same error.".to_string(),
            "Definition of insanity, speedrun edition.".to_string(),
            30.0 + 35.0 * mag(f.retry as f64, 5.0, 50.0),
            false,
            &format!(
                "Your agent retried the same failing thing {} times in a row.",
                group(f.retry)
            ),
            format!("a {}× retry loop", group(f.retry)),
        ));
    }

    // ---------------- Act III: graveyard ----------------
    if f.agent_commits > 0 && f.commits > 0 {
        c.push(cand(
            "agent_commits",
            "act3",
            "Commits co-signed by your coding agents:".to_string(),
            group(f.agent_commits),
            f.agent_commits as f64,
            format!(
                "commits. That's {}% of your {}.",
                pct_str(f.agent_pct),
                plural(f.commits, "commit", "commits")
            ),
            cadence(f, f.agent_commits, "agent-signed commits"),
            50.0 + 40.0 * mag(f.agent_pct, 1.0, 60.0),
            false,
            "Agents co-wrote {agent_commit_pct}% of your {commits} commits this year.",
            format!(
                "{}% of my commits co-written by agents",
                pct_str(f.agent_pct)
            ),
        ));
    } else if f.commits >= 100 {
        c.push(cand(
            "commits",
            "act3",
            format!("Commits you made{yr}:"),
            group(f.commits),
            f.commits as f64,
            format!(
                "commits across {}.",
                plural(f.repos, "local repo", "local repos")
            ),
            cadence(f, f.commits, "commits"),
            40.0 + 30.0 * mag(f.commits as f64, 100.0, 10_000.0),
            false,
            "You made {commits} commits in {year}.",
            format!("{} commits", group(f.commits)),
        ));
    }

    if f.late_commits >= 20 && f.commits > 0 {
        c.push(cand(
            "late_night_commits",
            "act3",
            "Commits pushed between midnight and 5 AM:".to_string(),
            group(f.late_commits),
            f.late_commits as f64,
            format!(
                "late-night commits. {}% of your year happened after midnight.",
                pct_str(f.late_pct)
            ),
            cadence(f, f.late_commits, "after-midnight commits"),
            45.0 + 40.0 * mag(f.late_pct, 5.0, 40.0),
            false,
            "{late_night_commits} of your {commits} commits landed after midnight.",
            format!("{} commits after midnight", group(f.late_commits)),
        ));
    }

    if f.abandoned >= 2 {
        let every = f.weeks() / f.abandoned as f64;
        let comparison = if every < 1.0 {
            "More than one a week.".to_string()
        } else {
            format!("≈ one every {} weeks.", dec1(every))
        };
        c.push(cand(
            "abandoned",
            "act3",
            "Weekend projects started with total conviction and abandoned within 72 hours:".to_string(),
            group(f.abandoned),
            f.abandoned as f64,
            "side projects. Rest in pieces.".to_string(),
            comparison,
            50.0 + 40.0 * mag(f.abandoned as f64, 2.0, 30.0),
            false,
            "{abandoned} side projects started with total conviction. All abandoned within 72 hours.",
            format!("{} dead side projects", group(f.abandoned)),
        ));
    }

    if f.dead_gb >= 1.0 {
        let floppies = round_u(f.dead_bytes as f64 / FLOPPY_BYTES);
        c.push(cand(
            "dead_artifacts",
            "act3",
            "Build artifacts rotting in repos you haven't touched in 45+ days:".to_string(),
            format!("{} GB", dec1(f.dead_gb)),
            (f.dead_gb * 10.0).round() / 10.0,
            "of node_modules, target/ and .venv, guarding nothing.".to_string(),
            format!("≈ {} floppy disks (1.44 MB each).", group(floppies)),
            40.0 + 40.0 * mag(f.dead_gb, 1.0, 50.0),
            false,
            "{dead_gb} GB of build artifacts are rotting in repos you forgot.",
            format!("{} GB of dead build artifacts", dec1(f.dead_gb)),
        ));
    }

    if f.stashes >= 10 {
        let comparison = if f.oldest_stash_days > 0 {
            format!(
                "The oldest one is {} old.",
                plural(f.oldest_stash_days as u64, "day", "days")
            )
        } else {
            "Each one a promise to come back later.".to_string()
        };
        c.push(cand(
            "stashes",
            "act3",
            "Git stashes you will never pop:".to_string(),
            group(f.stashes),
            f.stashes as f64,
            "stashes, aging like wine nobody will drink.".to_string(),
            comparison,
            25.0 + 30.0 * mag(f.stashes as f64, 10.0, 100.0),
            false,
            &format!(
                "You have {} git stashes you will never pop.",
                group(f.stashes)
            ),
            format!("{} forgotten git stashes", group(f.stashes)),
        ));
    }

    // ---------------- Act IV: hardware & calendar ----------------
    if f.hardware_on && f.uptime_days >= 2.0 {
        let hours = f.uptime_days * 24.0;
        c.push(cand(
            "uptime",
            "act4",
            "Your longest stretch without a reboot:".to_string(),
            format!("{} days", dec1(f.uptime_days)),
            (f.uptime_days * 10.0).round() / 10.0,
            "of continuous uptime. Your laptop has slept less than you have.".to_string(),
            format!(
                "{} hours straight ≈ {} nonstop New York→Tokyo flights (~14 h each).",
                group(round_u(hours)),
                dec1(hours / NYC_TOKYO_HOURS)
            ),
            35.0 + 40.0 * mag(f.uptime_days, 2.0, 30.0),
            false,
            "Your laptop went {uptime_days} days without a reboot.",
            format!("a {}-day uptime streak", dec1(f.uptime_days)),
        ));
    }

    if f.hardware_on && f.crashes >= 3 {
        c.push(cand(
            "crashes",
            "act4",
            "Unexpected shutdowns and crashes survived:".to_string(),
            group(f.crashes),
            f.crashes as f64,
            "crashes. You rebooted and kept going every time.".to_string(),
            cadence(f, f.crashes, "crashes"),
            30.0 + 30.0 * mag(f.crashes as f64, 3.0, 50.0),
            false,
            "{crashes} crashes. You rebooted and kept going every time.",
            format!("{} crashes survived", group(f.crashes)),
        ));
    }

    if f.meeting_hours >= 20.0 {
        c.push(cand(
            "meetings",
            "act4",
            "Time served in meetings:".to_string(),
            format!("{} hrs", group(round_u(f.meeting_hours))),
            round_u(f.meeting_hours) as f64,
            format!("across {}.", plural(f.meetings, "meeting", "meetings")),
            format!(
                "≈ {} full 40-hour work weeks.",
                dec1(f.meeting_hours / 40.0)
            ),
            45.0 + 40.0 * mag(f.meeting_hours, 20.0, 500.0),
            true,
            "You survived {meeting_hours} hours of meetings in {year}.",
            format!("{} hours of meetings", group(round_u(f.meeting_hours))),
        ));
    }

    if f.amnesia_top >= 5 {
        c.push(cand(
            "search_amnesia",
            "act4",
            "Times you searched for the exact same thing:".to_string(),
            format!("{}×", group(f.amnesia_top)),
            f.amnesia_top as f64,
            "Same query. Same answer. Zero retention.".to_string(),
            "Your browser remembers it better than you do.".to_string(),
            30.0 + 30.0 * mag(f.amnesia_top as f64, 5.0, 40.0),
            true,
            &format!("You googled the same thing {} times.", group(f.amnesia_top)),
            String::new(),
        ));
    }

    // ---------------- Act I: browsing (all sensitive) ----------------
    if f.laptop_on && f.job >= 20 {
        c.push(cand(
            "job_hunting",
            "act1",
            "Job-board visits during work hours:".to_string(),
            group(f.job),
            f.job as f64,
            "visits, Monday to Friday, 9 to 6. Your green Slack dot stayed on.".to_string(),
            cadence(f, f.job, "of them"),
            50.0 + 40.0 * mag(f.job as f64, 20.0, 500.0),
            true,
            &format!("{} job-board visits during work hours.", group(f.job)),
            String::new(),
        ));
    }

    if f.laptop_on && f.shop >= 20 {
        c.push(cand(
            "shopping",
            "act1",
            "Shopping and delivery visits during work hours:".to_string(),
            group(f.shop),
            f.shop as f64,
            "visits. Procurement would like a word.".to_string(),
            cadence(f, f.shop, "of them"),
            40.0 + 35.0 * mag(f.shop as f64, 20.0, 1_000.0),
            true,
            &format!("{} shopping visits during work hours.", group(f.shop)),
            String::new(),
        ));
    }

    if f.laptop_on && f.late_visits >= 200 && f.total_visits > 0 {
        c.push(cand(
            "late_night_browsing",
            "act1",
            "Pages you loaded after dark:".to_string(),
            group(f.late_visits),
            f.late_visits as f64,
            "late-night page loads. Your browser saw more of 2 AM than your pillow did."
                .to_string(),
            format!(
                "≈ {} a night, every night.",
                group(round_u(f.late_visits as f64 / f.days).max(1))
            ),
            30.0 + 30.0 * mag(f.late_visits as f64, 200.0, 20_000.0),
            true,
            &format!("You loaded {} pages after dark.", group(f.late_visits)),
            String::new(),
        ));
    }

    c.sort_by(|a, b| {
        b.hook
            .score
            .total_cmp(&a.hook.score)
            .then_with(|| a.hook.id.cmp(&b.hook.id))
    });
    c.truncate(MAX_HOOKS);
    c
}

// ============================================================================
// PROGRAMMABLE HOOK
// ============================================================================

/// Every variable available to hook templates (`{name}`), in documentation order.
/// Values are numbers or fixed words only: never names, paths, queries or titles.
///
/// | var | example | meaning |
/// |---|---|---|
/// | `year` | 2026 | wrapped year |
/// | `year_suffix` | " in 2026" | " in <year>" (empty if unknown) |
/// | `archetype` / `archetype_emoji` | The Serial Weekend Founder / 🪦 | your archetype |
/// | `chaos` / `caffeine` | 88 / 94 | 0..100 scores |
/// | `prompts`, `prompts_per_day`, `sessions` | 7,676 / 21 / 386 | agent prompts |
/// | `rage_prompts`, `rage_pct`, `caps_prompts` | 2,188 / 29 / 164 | angry prompts |
/// | `polite_prompts`, `polite_pct`, `polite_start_pct`, `polite_end_pct` | 1,764 / 37 / 81 / 9 | manners |
/// | `sycophancy` | 1,428 | agent apologies / "you're absolutely right"s |
/// | `spend_usd` | $8,360 | estimated token spend (includes `$`) |
/// | `tokens`, `war_and_peace` | 18.5B / 23,718 | tokens and War-and-Peace equivalents (~780k tokens each) |
/// | `commits`, `agent_commits`, `agent_commit_pct` | 46,338 / 517 / 31 | commits, agent-co-signed share |
/// | `late_night_commits`, `late_night_pct` | 13,330 / 29 | commits between midnight and 5 AM |
/// | `abandoned`, `dead_gb`, `stashes`, `force_pushes`, `rm_rf` | 23 / 10.8 / 37 / 41 / 186 | graveyard |
/// | `uptime_days`, `uptime_hours`, `crashes` | 7.9 / 190 / 11 | hardware |
/// | `meeting_hours` | 412 | meeting hours (sensitive-ish: you choose to use it) |
///
/// Job-hunting counts are deliberately NOT exposed: the rendered hook goes into `share`.
/// | `rage_tier`, `politeness_tier`, `spend_tier`, `night_tier`, `graveyard_tier`, `uptime_tier` | Unhinged | named tiers ("Unranked" if no data) |
pub const HOOK_VARS: &[&str] = &[
    "year",
    "year_suffix",
    "archetype",
    "archetype_emoji",
    "chaos",
    "caffeine",
    "prompts",
    "prompts_per_day",
    "sessions",
    "rage_prompts",
    "rage_pct",
    "caps_prompts",
    "polite_prompts",
    "polite_pct",
    "polite_start_pct",
    "polite_end_pct",
    "sycophancy",
    "spend_usd",
    "tokens",
    "war_and_peace",
    "commits",
    "agent_commits",
    "agent_commit_pct",
    "late_night_commits",
    "late_night_pct",
    "abandoned",
    "dead_gb",
    "stashes",
    "force_pushes",
    "rm_rf",
    "uptime_days",
    "uptime_hours",
    "crashes",
    "meeting_hours",
    "rage_tier",
    "politeness_tier",
    "spend_tier",
    "night_tier",
    "graveyard_tier",
    "uptime_tier",
];

/// Names of every `{placeholder}` a hook template may use (see [`HOOK_VARS`] docs).
pub fn hook_var_names() -> &'static [&'static str] {
    HOOK_VARS
}

fn build_hook_vars(
    f: &Facts,
    arch: Arch,
    chaos: u8,
    caffeine: u8,
    tiers: &[TierLabel],
) -> BTreeMap<String, String> {
    let tier_of = |metric: &str| {
        tiers
            .iter()
            .find(|t| t.metric == metric)
            .map(|t| t.tier.clone())
            .unwrap_or_else(|| "Unranked".to_string())
    };
    let pairs: Vec<(&str, String)> = vec![
        ("year", f.year.to_string()),
        (
            "year_suffix",
            if f.year > 0 {
                format!(" in {}", f.year)
            } else {
                String::new()
            },
        ),
        ("archetype", arch.title().to_string()),
        ("archetype_emoji", arch.emoji().to_string()),
        ("chaos", chaos.to_string()),
        ("caffeine", caffeine.to_string()),
        ("prompts", group(f.prompts)),
        ("prompts_per_day", group(round_u(f.prompts as f64 / f.days))),
        ("sessions", group(f.sessions)),
        ("rage_prompts", group(f.rage)),
        ("rage_pct", pct_str(f.rage_pct)),
        ("caps_prompts", group(f.caps)),
        ("polite_prompts", group(f.polite)),
        ("polite_pct", pct_str(f.polite_pct)),
        (
            "polite_start_pct",
            pct_str(f.polite_start.unwrap_or(f.polite_pct)),
        ),
        (
            "polite_end_pct",
            pct_str(f.polite_end.unwrap_or(f.polite_pct)),
        ),
        ("sycophancy", group(f.syco)),
        ("spend_usd", usd(f.spend)),
        ("tokens", compact(f.tokens)),
        ("war_and_peace", war_and_peace(f.tokens)),
        ("commits", group(f.commits)),
        ("agent_commits", group(f.agent_commits)),
        ("agent_commit_pct", pct_str(f.agent_pct)),
        ("late_night_commits", group(f.late_commits)),
        ("late_night_pct", pct_str(f.late_pct)),
        ("abandoned", group(f.abandoned)),
        ("dead_gb", dec1(f.dead_gb)),
        ("stashes", group(f.stashes)),
        ("force_pushes", group(f.force)),
        ("rm_rf", group(f.rmrf)),
        ("uptime_days", dec1(f.uptime_days)),
        ("uptime_hours", group(round_u(f.uptime_days * 24.0))),
        ("crashes", group(f.crashes)),
        ("meeting_hours", group(round_u(f.meeting_hours))),
        ("rage_tier", tier_of("Rage")),
        ("politeness_tier", tier_of("Politeness")),
        ("spend_tier", tier_of("Spend")),
        ("night_tier", tier_of("Night Owl")),
        ("graveyard_tier", tier_of("Graveyard")),
        ("uptime_tier", tier_of("Uptime")),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// Render a hook template: `{name}` is replaced by `vars[name]`; unknown placeholders
/// stay literal; `{{` and `}}` produce literal braces.
pub fn render_hook(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '{' {
            if chars.get(i + 1) == Some(&'{') {
                out.push('{');
                i += 2;
                continue;
            }
            // Find the closing brace of a simple identifier.
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '}' && j > i + 1 {
                let name: String = chars[i + 1..j].iter().collect();
                match vars.get(&name) {
                    Some(v) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(&name);
                        out.push('}');
                    }
                }
                i = j + 1;
                continue;
            }
            out.push('{');
            i += 1;
        } else if ch == '}' {
            out.push('}');
            i += if chars.get(i + 1) == Some(&'}') { 2 } else { 1 };
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

// ============================================================================
// SHARE PAYLOAD + CAPTION (PII-free by construction)
// ============================================================================

fn canonical_agent(name: &str) -> Option<&'static str> {
    let n = name.trim();
    KNOWN_AGENTS
        .iter()
        .copied()
        .find(|k| k.eq_ignore_ascii_case(n))
}

fn metric(key: &str, label: &str, value: f64, display: String) -> ShareMetric {
    debug_assert!(SHARE_METRIC_KEYS.contains(&key));
    ShareMetric {
        key: key.to_string(),
        label: label.to_string(),
        value,
        display,
    }
}

fn build_share_metrics(f: &Facts) -> Vec<ShareMetric> {
    let mut m = Vec::new();
    if f.agents_on && f.prompts > 0 {
        m.push(metric(
            "prompts",
            "Prompts sent",
            f.prompts as f64,
            plural(f.prompts, "prompt", "prompts"),
        ));
        m.push(metric(
            "rage_prompts",
            "Rage prompts",
            f.rage as f64,
            plural(f.rage, "prompt", "prompts"),
        ));
        m.push(metric(
            "polite_prompts",
            "Polite prompts",
            f.polite as f64,
            plural(f.polite, "prompt", "prompts"),
        ));
        m.push(metric(
            "sycophancy",
            "Agent apologies",
            f.syco as f64,
            plural(f.syco, "apology", "apologies"),
        ));
    }
    if f.spend > 0.0 {
        m.push(metric(
            "spend_usd",
            "Est. token spend",
            (f.spend * 100.0).round() / 100.0,
            usd(f.spend),
        ));
    }
    if f.tokens > 0 {
        m.push(metric(
            "tokens",
            "Tokens",
            f.tokens as f64,
            format!("{} tokens", compact(f.tokens)),
        ));
    }
    if f.commits > 0 {
        m.push(metric(
            "commits",
            "Commits",
            f.commits as f64,
            plural(f.commits, "commit", "commits"),
        ));
        m.push(metric(
            "agent_commit_pct",
            "Agent co-written commits",
            (f.agent_pct * 10.0).round() / 10.0,
            format!("{}%", pct_str(f.agent_pct)),
        ));
        m.push(metric(
            "late_night_commits",
            "Commits after midnight",
            f.late_commits as f64,
            plural(f.late_commits, "commit", "commits"),
        ));
    }
    if f.graveyard_on && f.repos > 0 {
        m.push(metric(
            "abandoned_startups",
            "Abandoned side projects",
            f.abandoned as f64,
            plural(f.abandoned, "project", "projects"),
        ));
    }
    if f.dead_bytes > 0 {
        m.push(metric(
            "dead_artifact_gb",
            "Dead build artifacts",
            (f.dead_gb * 10.0).round() / 10.0,
            format!("{} GB", dec1(f.dead_gb)),
        ));
    }
    if f.graveyard_on && f.repos > 0 {
        m.push(metric(
            "stashes",
            "Git stashes",
            f.stashes as f64,
            plural(f.stashes, "stash", "stashes"),
        ));
    }
    if f.hardware_on && f.uptime_days > 0.0 {
        m.push(metric(
            "uptime_days",
            "Longest uptime",
            (f.uptime_days * 10.0).round() / 10.0,
            format!("{} days", dec1(f.uptime_days)),
        ));
    }
    if f.hardware_on {
        m.push(metric(
            "crashes",
            "Crashes survived",
            f.crashes as f64,
            plural(f.crashes, "crash", "crashes"),
        ));
    }
    if f.laptop_on && f.total_visits > 0 {
        m.push(metric(
            "late_night_visits",
            "Late-night page loads",
            f.late_visits as f64,
            plural(f.late_visits, "visit", "visits"),
        ));
    }
    // Defense in depth: only contract keys, never job hunting / calendar data.
    m.retain(|x| {
        SHARE_METRIC_KEYS.contains(&x.key.as_str())
            && !x.key.contains("job")
            && !x.key.contains("meeting")
    });
    // Keep the contract order.
    m.sort_by_key(|x| {
        SHARE_METRIC_KEYS
            .iter()
            .position(|k| *k == x.key)
            .unwrap_or(usize::MAX)
    });
    m
}

/// `hook` must be the rendering of a BUILT-IN template (see [`finalize_report`]).
fn build_share(
    report: &WrappedReport,
    arch: Arch,
    scores: &[(Arch, f64); 6],
    tiers: &[TierLabel],
    hook: String,
) -> SharePayload {
    let f = Facts::from_report(report);
    let mut agents: Vec<String> = Vec::new();
    for a in &report.act2_agents.agents_detected {
        if let Some(k) = canonical_agent(a) {
            if !agents.iter().any(|x| x == k) {
                agents.push(k.to_string());
            }
        }
    }
    let badges: Vec<String> = report
        .finale
        .badges
        .iter()
        .filter_map(|b| BADGE_TITLES.iter().find(|t| **t == b.title))
        .map(|t| t.to_string())
        .collect();

    SharePayload {
        schema: 1,
        year: report.year,
        archetype_title: arch.title().to_string(),
        archetype_emoji: arch.emoji().to_string(),
        archetype_mix: archetype_mix(scores, arch),
        chaos_score: report.finale.chaos_score.min(100),
        caffeine_index: report.finale.caffeine_index.min(100),
        hook,
        metrics: build_share_metrics(&f),
        tiers: tiers
            .iter()
            .filter(|t| {
                TIER_NAMES
                    .iter()
                    .any(|(m, n, e)| *m == t.metric && *n == t.tier && *e == t.emoji)
            })
            .cloned()
            .collect(),
        badges,
        agents,
    }
}

fn build_caption(report: &WrappedReport, arch: Arch, cands: &[HookCand]) -> String {
    let links = &report.links;
    let link = if !links.repo_url.is_empty() {
        links.repo_url.clone()
    } else {
        links.install_cmd.clone()
    };
    let frags: Vec<&str> = cands
        .iter()
        .filter(|c| !c.hook.sensitive && !c.caption.is_empty())
        .map(|c| c.caption.as_str())
        .take(2)
        .collect();
    let year = report.year;
    let tail = if link.is_empty() {
        "Get your #WorkWrapped".to_string()
    } else {
        format!("Get your #WorkWrapped: {link}")
    };
    let head = format!("I'm {} {}", arch.title(), arch.emoji());

    let attempts = [
        match frags.len() {
            0 => None,
            1 => Some(format!("{head} — {} in {year}. {tail}", frags[0])),
            _ => Some(format!(
                "{head} — {} and {} in {year}. {tail}",
                frags[0], frags[1]
            )),
        },
        frags
            .first()
            .map(|f0| format!("{head} — {f0} in {year}. {tail}")),
        Some(format!("{head} of {year}. {tail}")),
    ];
    for a in attempts.into_iter().flatten() {
        if a.chars().count() <= CAPTION_MAX_CHARS {
            return a;
        }
    }
    let s = format!("{head} of {year}. #WorkWrapped");
    s.chars().take(CAPTION_MAX_CHARS).collect()
}

// ============================================================================
// REDACTION
// ============================================================================

/// Anonymizes sensitive filenames, repository names, commit messages, search queries, and meeting titles in place.
pub fn apply_redaction(report: &mut WrappedReport) {
    report.redacted = true;
    let original_host = std::mem::replace(&mut report.host_name, "redacted-laptop".to_string());

    let mut replacements: Vec<(String, String)> = Vec::new();
    record_replacement(&mut replacements, &original_host, "redacted-laptop");

    // Act I: bookmark graveyard & final_v2_shame_files
    for (i, bm) in report
        .act1_laptop
        .bookmark_graveyard_samples
        .iter_mut()
        .enumerate()
    {
        let label = format!("bookmark-{:02}", i + 1);
        record_replacement(&mut replacements, bm, &label);
        *bm = label;
    }
    for (i, sf) in report
        .act1_laptop
        .final_v2_shame_files
        .iter_mut()
        .enumerate()
    {
        let ext = extract_extension(&sf.name);
        let label = format!("document-{:02}{ext}", i + 1);
        record_replacement(&mut replacements, &sf.name, &label);
        sf.name = label;
    }

    // Act II: most_fought_over_files & longest_retry_loop.session_label
    for (i, f) in report
        .act2_agents
        .most_fought_over_files
        .iter_mut()
        .enumerate()
    {
        let ext = extract_extension(&f.name);
        let label = format!("file-{:02}{ext}", i + 1);
        record_replacement(&mut replacements, &f.name, &label);
        f.name = label;
    }
    if let Some(ref mut rl) = report.act2_agents.longest_retry_loop {
        let label = "session-01".to_string();
        record_replacement(&mut replacements, &rl.session_label, &label);
        rl.session_label = label;
    }

    // Act III: repos (consistent deterministic map across abandoned, oldest_stash, heaviest_dead_repos),
    // stash message, commit_madness_samples
    let mut repo_map: HashMap<String, String> = HashMap::new();
    let mut next_repo_idx: usize = 1;
    let mut anon_repo = |orig: &str, replacements: &mut Vec<(String, String)>| -> String {
        if let Some(existing) = repo_map.get(orig) {
            return existing.clone();
        }
        let label = format!("project-{:02}", next_repo_idx);
        next_repo_idx += 1;
        repo_map.insert(orig.to_string(), label.clone());
        record_replacement(replacements, orig, &label);
        label
    };

    for repo in &mut report.act3_graveyard.abandoned_repo_names {
        let label = anon_repo(repo, &mut replacements);
        *repo = label;
    }
    if let Some(ref mut stash) = report.act3_graveyard.oldest_stash {
        let repo_label = anon_repo(&stash.repo_name, &mut replacements);
        stash.repo_name = repo_label;
        let msg_label = "redacted stash message".to_string();
        record_replacement(&mut replacements, &stash.message, &msg_label);
        stash.message = msg_label;
    }
    for (i, msg) in report
        .act3_graveyard
        .commit_madness_samples
        .iter_mut()
        .enumerate()
    {
        let label = format!("redacted commit #{:02}", i + 1);
        record_replacement(&mut replacements, msg, &label);
        *msg = label;
    }
    for dead in &mut report.act3_graveyard.heaviest_dead_repos {
        let label = anon_repo(&dead.repo_name, &mut replacements);
        dead.repo_name = label;
    }
    // Commit "signers" should be agents; anything that isn't a known agent product
    // (e.g. a human co-author) gets anonymized.
    for (i, s) in report
        .act3_graveyard
        .agent_commit_signers
        .iter_mut()
        .enumerate()
    {
        let known = KNOWN_AGENTS
            .iter()
            .chain(
                [
                    "Claude",
                    "Gemini",
                    "Devin AI",
                    "Sweep",
                    "Dependabot",
                    "Renovate",
                ]
                .iter(),
            )
            .any(|k| k.eq_ignore_ascii_case(s.name.trim()));
        if !known {
            let label = format!("co-author-{:02}", i + 1);
            record_replacement(&mut replacements, &s.name, &label);
            s.name = label;
        }
    }

    // Act IV: repeated_search_amnesia & top_meeting_title
    for (i, q) in report
        .act4_torture
        .repeated_search_amnesia
        .iter_mut()
        .enumerate()
    {
        let label = format!("query-{:02}", i + 1);
        record_replacement(&mut replacements, &q.name, &label);
        q.name = label;
    }
    if let Some(ref mut title) = report.act4_torture.top_meeting_title {
        let label = "meeting-01".to_string();
        record_replacement(&mut replacements, title, &label);
        *title = label;
    }

    // Scrub any leaked sensitive strings from narrative/roast fields (longest originals first)
    replacements.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
    scrub_text(&mut report.act1_laptop.roast_line, &replacements);
    scrub_text(&mut report.act2_agents.roast_line, &replacements);
    scrub_text(&mut report.act3_graveyard.roast_line, &replacements);
    scrub_text(&mut report.act4_torture.roast_line, &replacements);
    let fin = &mut report.finale;
    scrub_text(&mut fin.executive_roast, &replacements);
    scrub_text(&mut fin.executive_roast_safe, &replacements);
    scrub_text(&mut fin.archetype_tagline, &replacements);
    scrub_text(&mut fin.compliment, &replacements);
    scrub_text(&mut fin.hook_template, &replacements);
    scrub_text(&mut fin.hook, &replacements);
    scrub_text(&mut fin.share_caption, &replacements);
    for badge in &mut fin.badges {
        scrub_text(&mut badge.detail, &replacements);
    }
    for stat in &mut fin.headline_stats {
        scrub_text(&mut stat.value, &replacements);
    }
    for h in &mut fin.hooks {
        scrub_text(&mut h.setup, &replacements);
        scrub_text(&mut h.value, &replacements);
        scrub_text(&mut h.punchline, &replacements);
        scrub_text(&mut h.comparison, &replacements);
    }
    scrub_text(&mut report.share.hook, &replacements);
}

fn extract_extension(name: &str) -> String {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() && ext.len() <= 10 => format!(".{ext}"),
        _ => String::new(),
    }
}

fn record_replacement(list: &mut Vec<(String, String)>, orig: &str, replacement: &str) {
    let trimmed = orig.trim();
    if trimmed.len() >= 3 && trimmed != replacement {
        list.push((trimmed.to_string(), replacement.to_string()));
    }
}

fn scrub_text(text: &mut String, replacements: &[(String, String)]) {
    for (orig, repl) in replacements {
        if text.contains(orig.as_str()) {
            *text = text.replace(orig.as_str(), repl.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ActTimingsMs, DeadRepoDisk, MonthPoliteness, NamedCount, RabbitHoleRecord, RetryLoopRecord,
        ShameFile, StashFossil, ZombieMcpItem,
    };
    use chrono::Utc;

    fn assemble(
        act1: LaptopAct,
        act2: AgentTherapyAct,
        act3: DevGraveyardAct,
        act4: TortureAndCalendarAct,
        host: &str,
    ) -> WrappedReport {
        let finale = synthesize_finale(&act1, &act2, &act3, &act4);
        WrappedReport {
            version: "0.1.0".to_string(),
            year: 2026,
            generated_at: Utc::now(),
            host_os: "Windows 11".to_string(),
            host_name: host.to_string(),
            scan_duration_ms: 420,
            act_timings_ms: ActTimingsMs::default(),
            act1_laptop: act1,
            act2_agents: act2,
            act3_graveyard: act3,
            act4_torture: act4,
            finale,
            ..Default::default()
        }
    }

    fn sample_report() -> WrappedReport {
        let act1 = LaptopAct {
            available: true,
            total_visits: 20_000,
            work_hour_job_hunting_visits: 90,
            work_hour_shopping_visits: 120,
            bookmarks_never_opened: 150,
            bookmark_graveyard_samples: vec!["Secret Internal RFC".to_string()],
            final_v2_shame_files: vec![ShameFile {
                name: "Resume_FINAL_v3 (2).pdf".to_string(),
                copies_or_version: 5,
                size_bytes: 500_000,
            }],
            peak_hour: 23,
            late_night_visits: 4500,
            friday_afternoon_ratio: 0.4,
            roast_line: "Still editing Resume_FINAL_v3 (2).pdf".to_string(),
            ..Default::default()
        };
        let act2 = AgentTherapyAct {
            available: true,
            agents_detected: vec!["Claude Code".to_string()],
            sessions_scanned: 120,
            total_user_prompts: 2500,
            rage_prompts: 320,
            all_caps_prompts: 40,
            sycophancy_count: 600,
            top_apology_phrase: "You're absolutely right!".to_string(),
            month_politeness_died: Some("June 2026".to_string()),
            most_fought_over_files: vec![NamedCount {
                name: "src/secret_billing.rs".to_string(),
                count: 55,
            }],
            longest_retry_loop: Some(RetryLoopRecord {
                agent: "Claude Code".to_string(),
                command_or_tool: "cargo test".to_string(),
                streak: 9,
                session_label: "secret-prod-outage.jsonl".to_string(),
            }),
            ..Default::default()
        };
        let act3 = DevGraveyardAct {
            available: true,
            repos_scanned: 25,
            total_commits_in_year: 900,
            weekend_startups_abandoned: 6,
            abandoned_repo_names: vec!["stealth-unicorn".to_string()],
            total_stashes: 12,
            oldest_stash: Some(StashFossil {
                repo_name: "stealth-unicorn".to_string(),
                message: "hacky stripe keys".to_string(),
                age_days: 200,
                date_str: "2026-03-01".to_string(),
            }),
            commit_madness_samples: vec!["please work".to_string()],
            dead_artifact_bytes: 10 * 1024 * 1024 * 1024,
            heaviest_dead_repos: vec![DeadRepoDisk {
                repo_name: "stealth-unicorn".to_string(),
                artifact_kind: "target".to_string(),
                bytes: 8 * 1024 * 1024 * 1024,
                days_untouched: 90,
            }],
            force_push_count: 15,
            rm_rf_count: 42,
            kill_9_count: 20,
            late_night_commits: 180,
            ..Default::default()
        };
        let act4 = TortureAndCalendarAct {
            available: true,
            longest_uptime_streak_days: 19.5,
            total_sleep_wake_cycles: 220,
            unexpected_reboots_or_crashes: 5,
            repeated_search_amnesia: vec![NamedCount {
                name: "git undo last commit".to_string(),
                count: 14,
            }],
            total_meetings: 320,
            total_meeting_hours: 240.0,
            friday_after_4pm_ambushes: 9,
            back_to_back_marathons: 18,
            top_meeting_title: Some("Confidential Board Prep".to_string()),
            roast_line: "Googled git undo last commit 14 times before Confidential Board Prep."
                .to_string(),
            ..Default::default()
        };
        assemble(act1, act2, act3, act4, "alice-work-mbp")
    }

    /// Shaped like the author's real 2026 scan.
    fn real_like_report() -> WrappedReport {
        let act2 = AgentTherapyAct {
            available: true,
            agents_detected: vec!["Claude Code".into(), "Codex CLI".into()],
            sessions_scanned: 1_900,
            total_user_prompts: 7_676,
            rage_prompts: 2_188,
            polite_prompts: 410,
            total_tokens_reported: 18_500_000_000,
            estimated_spend_usd: 8_360.0,
            sycophancy_count: 1_204,
            ..Default::default()
        };
        let act3 = DevGraveyardAct {
            available: true,
            repos_scanned: 140,
            total_commits_in_year: 46_338,
            late_night_commits: 13_330,
            weekend_startups_abandoned: 23,
            dead_artifact_bytes: (10.8 * GIB) as u64,
            agent_authored_commits: 9_000,
            force_push_count: 0,
            rm_rf_count: 4,
            kill_9_count: 0,
            ..Default::default()
        };
        let act4 = TortureAndCalendarAct {
            available: true,
            longest_uptime_streak_days: 7.9,
            ..Default::default()
        };
        assemble(LaptopAct::default(), act2, act3, act4, "real-host")
    }

    fn all_text(r: &WrappedReport) -> String {
        let f = &r.finale;
        let mut s = vec![
            f.archetype_tagline.clone(),
            f.executive_roast.clone(),
            f.compliment.clone(),
            f.hook.clone(),
            f.share_caption.clone(),
        ];
        for b in &f.badges {
            s.push(b.detail.clone());
        }
        for st in &f.headline_stats {
            s.push(st.value.clone());
        }
        for h in &f.hooks {
            s.extend([h.setup.clone(), h.punchline.clone(), h.comparison.clone()]);
        }
        s.join("\n")
    }

    #[test]
    fn synthesizes_deterministic_finale_with_all_acts() {
        let r1 = sample_report();
        let r2 = sample_report();
        assert_eq!(r1.finale.archetype_title, r2.finale.archetype_title);
        assert_eq!(r1.finale.executive_roast, r2.finale.executive_roast);
        assert_eq!(r1.finale.chaos_score, r2.finale.chaos_score);
        assert!(r1.finale.chaos_score <= 100);
        assert!(r1.finale.caffeine_index <= 100);
        assert!((5..=6).contains(&r1.finale.badges.len()));
        assert!((6..=8).contains(&r1.finale.headline_stats.len()));
        for act in ["Act I", "Act II", "Act III", "Act IV"] {
            assert!(
                r1.finale.headline_stats.iter().any(|s| s.act == act),
                "missing headline stat for {act}"
            );
        }
        assert!(!r1.finale.executive_roast.is_empty());
        assert!(!r1.finale.compliment.is_empty());
        assert!(!r1.finale.archetype_emoji.is_empty());
    }

    #[test]
    fn archetype_mix_covers_all_six_and_sums_to_100() {
        let r = sample_report();
        let mix = &r.finale.archetype_mix;
        assert_eq!(mix.len(), 6);
        assert_eq!(mix[0].title, r.finale.archetype_title);
        let sum: f64 = mix.iter().map(|m| m.pct).sum();
        assert!((sum - 100.0).abs() < 0.05, "sum {sum}");
        for w in mix[1..].windows(2) {
            assert!(w[0].pct >= w[1].pct);
        }
        assert!(mix[0].pct >= mix[1].pct);
        // zero-data report still yields a valid mix
        let empty = synthesize_finale(
            &LaptopAct::default(),
            &AgentTherapyAct::default(),
            &DevGraveyardAct::default(),
            &TortureAndCalendarAct::default(),
        );
        assert_eq!(empty.archetype_mix.len(), 6);
        assert_eq!(empty.archetype_mix[0].pct, 100.0);
    }

    #[test]
    fn badges_never_fire_on_zeros_and_details_skip_zero_parts() {
        let r = real_like_report();
        // 0 force-pushes, 4 rm -rf, 0 kill -9: not dangerous enough
        assert!(!r
            .finale
            .badges
            .iter()
            .any(|b| b.title == "Live Dangerously"));
        for b in &r.finale.badges {
            assert!(!b.detail.starts_with("0 "), "zero part in {:?}", b.detail);
            assert!(!b.detail.contains(" 0 "), "zero part in {:?}", b.detail);
            assert!(!b.detail.contains("(0"), "zero part in {:?}", b.detail);
        }

        let act3 = DevGraveyardAct {
            available: true,
            rm_rf_count: 12,
            ..Default::default()
        };
        let fin = synthesize_finale(
            &LaptopAct::default(),
            &AgentTherapyAct::default(),
            &act3,
            &TortureAndCalendarAct::default(),
        );
        let danger = fin
            .badges
            .iter()
            .find(|b| b.title == "Live Dangerously")
            .expect("12 rm -rf is meaningful");
        assert_eq!(danger.detail, "12 rm -rf invocations");

        // Nothing meaningful at all -> a single fallback badge, never zero-filled ones
        let fin = synthesize_finale(
            &LaptopAct::default(),
            &AgentTherapyAct::default(),
            &DevGraveyardAct::default(),
            &TortureAndCalendarAct::default(),
        );
        assert_eq!(fin.badges.len(), 1);
        assert_eq!(fin.badges[0].title, "Local Legend");
    }

    #[test]
    fn no_pluralization_placeholders_anywhere() {
        for mut r in [
            sample_report(),
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
        ] {
            finalize_report(&mut r, None);
            let text = all_text(&r);
            assert!(!text.contains("(s)"), "{text}");
            assert!(!text.contains("1 Friday 4pm ambushes"));
            assert!(!text.contains(" 1 times"));
        }
        let act4 = TortureAndCalendarAct {
            available: true,
            total_meetings: 30,
            total_meeting_hours: 50.0,
            friday_after_4pm_ambushes: 1,
            ..Default::default()
        };
        let fin = synthesize_finale(
            &LaptopAct::default(),
            &AgentTherapyAct::default(),
            &DevGraveyardAct::default(),
            &act4,
        );
        let cal = fin
            .badges
            .iter()
            .find(|b| b.title == "Calendar Gladiator")
            .unwrap();
        assert!(cal.detail.contains("1 Friday 4pm ambush"));
        assert!(!cal.detail.contains("ambushes"));
    }

    #[test]
    fn tagline_uses_real_numbers() {
        let r = real_like_report();
        assert_eq!(r.finale.archetype_title, "The Serial Weekend Founder");
        assert!(
            r.finale.archetype_tagline.contains("10.8 GB"),
            "{}",
            r.finale.archetype_tagline
        );
        assert!(!r.finale.archetype_tagline.contains("4 GB"));
    }

    #[test]
    fn roast_variants_follow_the_data() {
        let base = |abandoned: u64, dead_gb: f64, stashes: u64| {
            let act3 = DevGraveyardAct {
                available: true,
                repos_scanned: 10,
                weekend_startups_abandoned: abandoned,
                dead_artifact_bytes: (dead_gb * GIB) as u64,
                total_stashes: stashes,
                ..Default::default()
            };
            synthesize_finale(
                &LaptopAct::default(),
                &AgentTherapyAct::default(),
                &act3,
                &TortureAndCalendarAct::default(),
            )
            .executive_roast
        };
        let a = base(12, 0.0, 0);
        let b = base(2, 8.0, 0);
        let c = base(0, 0.0, 30);
        assert!(a.contains("12 side projects"), "{a}");
        assert!(b.contains("8.0 GB"), "{b}");
        assert!(c.contains("30 git stashes"), "{c}");
        assert_ne!(a, b);
        assert_ne!(b, c);
        // deterministic
        assert_eq!(a, base(12, 0.0, 0));
    }

    #[test]
    fn tiers_match_real_scale_data() {
        let r = real_like_report();
        let t = |m: &str| {
            r.finale
                .tiers
                .iter()
                .find(|t| t.metric == m)
                .map(|t| t.tier.clone())
                .unwrap_or_default()
        };
        assert_eq!(t("Rage"), "Unhinged"); // 28.5%
        assert_eq!(t("Spend"), "Kraken"); // $8,360
        assert_eq!(t("Graveyard"), "Graveyard Keeper"); // 23
        assert_eq!(t("Uptime"), "Iron Laptop"); // 7.9 days
        assert_eq!(t("Night Owl"), "Vampire"); // 28.8%
        assert_eq!(t("Politeness"), "Straight Shooter"); // 5.3%
        assert!(r.finale.tiers.iter().all(|t| !t.emoji.is_empty()));

        // no data -> no tiers
        let empty = synthesize_finale(
            &LaptopAct::default(),
            &AgentTherapyAct::default(),
            &DevGraveyardAct::default(),
            &TortureAndCalendarAct::default(),
        );
        assert!(empty.tiers.is_empty());
    }

    #[test]
    fn hooks_are_ranked_relatable_and_arithmetically_correct() {
        let mut r = real_like_report();
        finalize_report(&mut r, None);
        let hooks = &r.finale.hooks;
        assert!((8..=14).contains(&hooks.len()), "{} hooks", hooks.len());
        for w in hooks.windows(2) {
            assert!(w[0].score >= w[1].score);
        }
        let get = |id: &str| {
            hooks
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing {id}"))
        };

        let p = get("prompts");
        assert_eq!(p.value, "7,676");
        assert!(p.punchline.contains("2,188"));
        assert!(p.comparison.contains("≈ 21 a day"), "{}", p.comparison); // 7676/365

        let s = get("spend");
        assert_eq!(s.value, "$8,360");
        assert!(s.comparison.contains("34.8 years"), "{}", s.comparison); // 8360/240

        let t = get("tokens");
        assert_eq!(t.value, "18.5B");
        assert!(t.comparison.contains("23,718"), "{}", t.comparison); // 18.5e9/780k

        let d = get("dead_artifacts");
        assert_eq!(d.value, "10.8 GB");
        assert!(d.comparison.contains("7,864"), "{}", d.comparison); // 10.8 GiB / 1,474,560

        let u = get("uptime");
        assert!(u.comparison.contains("190 hours"), "{}", u.comparison);
        assert!(u.comparison.contains("13.5"), "{}", u.comparison); // 189.6/14

        let a = get("agent_commits");
        assert!(a.punchline.contains("19%"), "{}", a.punchline); // 9000/46338
        get("abandoned");
        get("late_night_commits");
        get("rage");

        // spend and tokens are featured (top half)
        let pos = |id: &str| hooks.iter().position(|h| h.id == id).unwrap();
        assert!(pos("spend") < 5);
        assert!(pos("tokens") < 7);
    }

    #[test]
    fn sensitive_hooks_are_flagged_and_never_drive_template_or_caption() {
        let mut r = sample_report();
        r.act1_laptop.work_hour_job_hunting_visits = 50_000;
        r.act4_torture.total_meeting_hours = 5_000.0;
        finalize_report(&mut r, None);
        let hooks = &r.finale.hooks;
        for id in [
            "job_hunting",
            "shopping",
            "meetings",
            "search_amnesia",
            "late_night_browsing",
        ] {
            if let Some(h) = hooks.iter().find(|h| h.id == id) {
                assert!(h.sensitive, "{id} must be sensitive");
            }
        }
        assert!(hooks.iter().any(|h| h.id == "job_hunting"));
        let top_safe = hooks.iter().find(|h| !h.sensitive).unwrap();
        assert!(!r.finale.hook.to_lowercase().contains("job"));
        assert!(!r.finale.hook.to_lowercase().contains("meeting"));
        assert!(!r.finale.share_caption.to_lowercase().contains("job"));
        assert!(!r.finale.share_caption.to_lowercase().contains("meeting"));
        assert!(!top_safe.id.is_empty());
    }

    #[test]
    fn render_hook_handles_vars_unknowns_and_escapes() {
        let mut vars = BTreeMap::new();
        vars.insert("prompts".to_string(), "7,676".to_string());
        vars.insert("rage_prompts".to_string(), "2,188".to_string());
        assert_eq!(
            render_hook(
                "You sent {prompts} prompts. {rage_prompts} of them were angry.",
                &vars
            ),
            "You sent 7,676 prompts. 2,188 of them were angry."
        );
        assert_eq!(render_hook("{nope} stays", &vars), "{nope} stays");
        assert_eq!(
            render_hook("{{prompts}} = {prompts}", &vars),
            "{prompts} = 7,676"
        );
        assert_eq!(
            render_hook("open { brace and }", &vars),
            "open { brace and }"
        );
        assert_eq!(render_hook("{prompts", &vars), "{prompts");
        assert_eq!(render_hook("{}", &vars), "{}");
        assert_eq!(render_hook("ünïcödé {prompts}✨", &vars), "ünïcödé 7,676✨");
    }

    #[test]
    fn hook_vars_match_documented_names_and_user_template_wins() {
        let mut r = real_like_report();
        finalize_report(&mut r, None);
        let keys: Vec<&str> = r.finale.hook_vars.keys().map(|k| k.as_str()).collect();
        let mut names: Vec<&str> = hook_var_names().to_vec();
        names.sort();
        assert_eq!(keys, names);
        assert_eq!(r.finale.hook_vars["prompts"], "7,676");
        assert_eq!(r.finale.hook_vars["spend_usd"], "$8,360");
        assert_eq!(r.finale.hook_vars["rage_tier"], "Unhinged");
        assert!(!r.finale.hook_template.is_empty());
        assert!(!r.finale.hook.contains('{'), "{}", r.finale.hook);

        finalize_report(
            &mut r,
            Some("You sent {prompts} prompts. {rage_prompts} of them were angry. {mystery}"),
        );
        assert_eq!(
            r.finale.hook,
            "You sent 7,676 prompts. 2,188 of them were angry. {mystery}"
        );
        // The user's template is local-only: share.hook stays the built-in auto hook.
        assert_ne!(r.share.hook, r.finale.hook);
        assert!(!r.share.hook.contains("mystery"));
        // blank template -> auto
        finalize_report(&mut r, Some("   "));
        assert!(!r.finale.hook.contains("mystery"));
    }

    #[test]
    fn caption_is_short_safe_and_links_out() {
        for mut r in [
            sample_report(),
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
        ] {
            finalize_report(&mut r, None);
            let c = &r.finale.share_caption;
            assert!(c.chars().count() <= 280, "{} chars: {c}", c.chars().count());
            assert!(c.starts_with("I'm The "), "{c}");
            assert!(c.contains("#WorkWrapped"));
            assert!(c.contains(&r.links.repo_url) || c.contains(&r.links.install_cmd));
            assert!(!c.contains("(s)"));
        }
        let mut r = real_like_report();
        finalize_report(&mut r, None);
        assert!(r
            .finale
            .share_caption
            .contains("The Serial Weekend Founder 🪦"));
    }

    #[test]
    fn share_payload_is_pii_free_by_construction() {
        let secrets = [
            "alice-secret-hostname",
            "stealth-unicorn-repo",
            "C:\\Users\\alice",
            "/home/alice/dev",
            "how to quit my job quietly",
            "Confidential Board Prep",
            "Secret Internal RFC",
            "Resume_FINAL_alice.pdf",
            "src/secret_billing.rs",
            "prod-outage-session",
            "hacky stripe keys",
            "please work alice",
            "secret-mcp-server",
            "Alice Smith",
            "alice-custom-agent",
            "linkedin.com/in/alice",
            "Intel Alice Special CPU",
        ];
        let act1 = LaptopAct {
            available: true,
            total_visits: 9_000,
            work_hour_job_hunting_visits: 400,
            work_hour_shopping_visits: 300,
            late_night_visits: 2_000,
            top_domains: vec![NamedCount {
                name: secrets[15].into(),
                count: 50,
            }],
            top_job_sites: vec![NamedCount {
                name: secrets[15].into(),
                count: 50,
            }],
            bookmark_graveyard_samples: vec![secrets[6].into()],
            final_v2_shame_files: vec![ShameFile {
                name: secrets[7].into(),
                copies_or_version: 3,
                size_bytes: 1,
            }],
            roast_line: format!("{} {}", secrets[7], secrets[2]),
            notes: vec![secrets[3].into()],
            ..Default::default()
        };
        let act2 = AgentTherapyAct {
            available: true,
            agents_detected: vec!["Claude Code".into(), secrets[14].into()],
            sessions_scanned: 300,
            total_user_prompts: 3_000,
            rage_prompts: 700,
            polite_prompts: 400,
            total_tokens_reported: 90_000_000,
            estimated_spend_usd: 600.0,
            sycophancy_count: 500,
            top_apology_phrase: secrets[13].into(),
            month_politeness_died: Some("July 2026".into()),
            most_fought_over_files: vec![NamedCount {
                name: secrets[8].into(),
                count: 9,
            }],
            longest_retry_loop: Some(RetryLoopRecord {
                agent: secrets[14].into(),
                command_or_tool: secrets[3].into(),
                streak: 12,
                session_label: secrets[9].into(),
            }),
            zombie_mcp_servers: vec![ZombieMcpItem {
                server_name: secrets[12].into(),
                config_source: secrets[2].into(),
                estimated_tokens: 1,
                estimated_usd: 30.0,
            }],
            zombie_mcp_estimated_usd: 30.0,
            politeness_by_month: (0..12)
                .map(|i| MonthPoliteness {
                    month: format!("M{i}"),
                    prompts: 250,
                    polite_rate_pct: 60.0 - i as f64 * 5.0,
                    rage_rate_pct: i as f64 * 3.0,
                })
                .collect(),
            roast_line: secrets[4].into(),
            ..Default::default()
        };
        let act3 = DevGraveyardAct {
            available: true,
            repos_scanned: 20,
            total_commits_in_year: 2_000,
            late_night_commits: 300,
            agent_authored_commits: 500,
            agent_commit_signers: vec![NamedCount {
                name: secrets[13].into(),
                count: 3,
            }],
            weekend_startups_abandoned: 7,
            abandoned_repo_names: vec![secrets[1].into()],
            oldest_stash: Some(StashFossil {
                repo_name: secrets[1].into(),
                message: secrets[10].into(),
                age_days: 100,
                date_str: "2026-01-01".into(),
            }),
            total_stashes: 20,
            commit_madness_samples: vec![secrets[11].into()],
            dead_artifact_bytes: 5 * 1024 * 1024 * 1024,
            heaviest_dead_repos: vec![DeadRepoDisk {
                repo_name: secrets[1].into(),
                artifact_kind: "target".into(),
                bytes: 1,
                days_untouched: 99,
            }],
            shell_histories_scanned: vec![secrets[3].into()],
            typo_hall_of_fame: vec![NamedCount {
                name: secrets[0].into(),
                count: 9,
            }],
            roast_line: secrets[1].into(),
            ..Default::default()
        };
        let act4 = TortureAndCalendarAct {
            available: true,
            cpu_brand: secrets[16].into(),
            longest_uptime_streak_days: 9.0,
            unexpected_reboots_or_crashes: 6,
            repeated_search_amnesia: vec![NamedCount {
                name: secrets[4].into(),
                count: 22,
            }],
            longest_rabbit_hole: Some(RabbitHoleRecord {
                domain: secrets[15].into(),
                consecutive_pages: 40,
                date_label: "x".into(),
            }),
            total_meetings: 200,
            total_meeting_hours: 300.0,
            top_meeting_title: Some(secrets[5].into()),
            busiest_meeting_day: Some(secrets[5].into()),
            roast_line: secrets[5].into(),
            ..Default::default()
        };
        let mut r = assemble(act1, act2, act3, act4, secrets[0]);
        finalize_report(&mut r, None);

        let json = serde_json::to_string(&r.share).unwrap();
        for s in secrets {
            assert!(!json.contains(s), "share leaked {s:?}: {json}");
            assert!(!r.finale.share_caption.contains(s), "caption leaked {s:?}");
            assert!(!r.finale.hook.contains(s), "hook leaked {s:?}");
            for v in r.finale.hook_vars.values() {
                assert!(!v.contains(s), "hook var leaked {s:?}");
            }
        }
        // JSON escapes backslashes; check the escaped form too
        assert!(!json.contains("Users\\\\alice"));
        assert_eq!(r.share.schema, 1);
        assert_eq!(r.share.agents, vec!["Claude Code".to_string()]);
        assert!(!r.share.metrics.is_empty());
        for m in &r.share.metrics {
            assert!(
                SHARE_METRIC_KEYS.contains(&m.key.as_str()),
                "bad key {}",
                m.key
            );
        }
        assert!(!r.share.badges.is_empty());
        assert!(
            !json.contains("job"),
            "job hunting must never reach share: {json}"
        );
        for m in &r.share.metrics {
            assert!(
                m.display
                    .chars()
                    .any(|c| c.is_alphabetic() || c == '$' || c == '%'),
                "display without unit: {:?}",
                m.display
            );
        }
        assert!(!hook_var_names().iter().any(|v| v.contains("job")));
        assert_eq!(r.share.archetype_mix.len(), 6);
        assert!(!r.share.hook.is_empty());
    }

    #[test]
    fn user_hook_free_text_never_reaches_share_or_caption() {
        let evil = "my boss Jane Doe at ACME is {archetype}, see /home/jagri/acme-payroll";
        let needles = [
            "boss",
            "Jane",
            "Doe",
            "ACME",
            "acme",
            "payroll",
            "/home/jagri",
            "see /",
        ];
        for base in [
            sample_report(),
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
            WrappedReport {
                year: 2026,
                ..Default::default()
            },
        ] {
            let mut auto = base.clone();
            finalize_report(&mut auto, None);
            let mut r = base;
            finalize_report(&mut r, Some(evil));
            // Local display honours the user's template...
            assert_eq!(r.finale.hook_template, evil);
            assert!(r.finale.hook.contains("Jane Doe"));
            // ...but nothing the user typed leaves the machine.
            let json = serde_json::to_string(&r.share).unwrap();
            for n in needles {
                assert!(!json.contains(n), "share leaked {n:?}: {json}");
                assert!(
                    !r.finale.share_caption.contains(n),
                    "caption leaked {n:?}: {}",
                    r.finale.share_caption
                );
            }
            assert_eq!(r.share, auto.share, "user hook changed the share payload");
            assert_eq!(r.finale.share_caption, auto.finale.share_caption);
            assert_eq!(r.share.hook, auto.finale.hook);
        }
        // Same through the env-style path with redaction on top.
        let mut r = sample_report();
        finalize_report(&mut r, Some(evil));
        apply_redaction(&mut r);
        let json = serde_json::to_string(&r.share).unwrap();
        for n in needles {
            assert!(!json.contains(n), "share leaked {n:?} after redaction");
        }
    }

    #[test]
    fn executive_roast_safe_never_mentions_sensitive_specifics() {
        let banned = [
            "job",
            "shop",
            "meeting",
            "visit",
            "brows",
            "procurement",
            " tab",
            "slack",
            "levels.fyi",
            "page load",
            "calendar",
        ];
        let mut reports = vec![
            sample_report(),
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
        ];
        // Force every archetype's sensitive branches to fire.
        let mut heavy = sample_report();
        heavy.act1_laptop.available = true;
        heavy.act1_laptop.total_visits = 90_000;
        heavy.act1_laptop.work_hour_job_hunting_visits = 50_000;
        heavy.act1_laptop.work_hour_shopping_visits = 40_000;
        heavy.act1_laptop.late_night_visits = 30_000;
        heavy.act4_torture.total_meetings = 900;
        heavy.act4_torture.total_meeting_hours = 5_000.0;
        heavy.act4_torture.friday_after_4pm_ambushes = 50;
        heavy.act4_torture.back_to_back_marathons = 80;
        reports.push(heavy);
        for base in reports {
            for arch in Arch::ALL {
                let mut r = base.clone();
                r.finale = synthesize_finale(
                    &r.act1_laptop,
                    &r.act2_agents,
                    &r.act3_graveyard,
                    &r.act4_torture,
                );
                r.finale.archetype_title = arch.title().to_string();
                r.finale.executive_roast_safe.clear();
                finalize_report(&mut r, None);
                let safe = r.finale.executive_roast_safe.to_lowercase();
                assert!(!safe.is_empty(), "{arch:?}");
                for b in banned {
                    assert!(
                        !safe.contains(b),
                        "{arch:?} safe roast mentions {b:?}: {safe}"
                    );
                }
                let f = Facts::from_report(&r);
                assert_eq!(
                    r.finale.executive_roast_safe,
                    build_executive_roast(arch, &f.share_safe())
                );
            }
        }
        // The plain roast for a phantom does mention job boards (local only).
        let mut heavy = sample_report();
        heavy.act1_laptop.work_hour_job_hunting_visits = 50_000;
        let f = Facts::from_report(&heavy);
        assert!(build_executive_roast(Arch::CorporatePhantom, &f).contains("job-board"));
        assert!(!build_executive_roast(Arch::CorporatePhantom, &f.share_safe()).contains("job"));
    }

    #[test]
    fn headline_stats_never_derive_from_sensitive_sources() {
        let banned = [
            "job", "shop", "meeting", "stealth", "search", "docs", "rabbit", "calendar",
        ];
        let mut heavy = sample_report();
        heavy.act1_laptop.available = true;
        heavy.act1_laptop.work_hour_job_hunting_visits = 50_000;
        heavy.act1_laptop.work_hour_shopping_visits = 40_000;
        heavy.act4_torture.total_meetings = 900;
        heavy.act4_torture.total_meeting_hours = 5_000.0;
        heavy.act4_torture.wikipedia_or_docs_spirals = 40;
        heavy.act4_torture.repeated_search_amnesia = vec![NamedCount {
            name: "how to quit".into(),
            count: 30,
        }];
        let mut no_hw = heavy.clone();
        no_hw.act4_torture.unexpected_reboots_or_crashes = 0;
        no_hw.act4_torture.total_sleep_wake_cycles = 0;
        for r in [
            heavy,
            no_hw,
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
        ] {
            let stats = build_headline_stats(
                &r.act1_laptop,
                &r.act2_agents,
                &r.act3_graveyard,
                &r.act4_torture,
                &Facts::from_report(&r),
            );
            assert!(!stats.is_empty());
            for st in &stats {
                let text = format!("{} {}", st.label, st.value).to_lowercase();
                for b in banned {
                    assert!(!text.contains(b), "headline stat {text:?} mentions {b:?}");
                }
            }
            // The same must hold for what the demo/synth path actually stored.
            for st in &r.finale.headline_stats {
                let text = format!("{} {}", st.label, st.value).to_lowercase();
                assert!(
                    !text.contains("stealth") && !text.contains("meeting"),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn share_vocabulary_is_closed() {
        assert!(!SHARE_METRIC_KEYS.contains(&"meeting_hours"));
        assert!(!SHARE_METRIC_KEYS
            .iter()
            .any(|k| k.contains("job") || k.contains("meeting") || k.contains("shop")));
        // Share badges are the awardable badges minus job/shopping/calendar ones.
        for t in BADGE_TITLES {
            assert!(ALL_BADGE_TITLES.contains(t), "{t} is not awardable");
        }
        let withheld: Vec<&str> = ALL_BADGE_TITLES
            .iter()
            .copied()
            .filter(|t| !BADGE_TITLES.contains(t))
            .collect();
        assert_eq!(withheld, ["Calendar Gladiator", "On-The-Clock Strategist"]);
        for (i, a) in Arch::ALL.into_iter().enumerate() {
            assert_eq!(ARCHETYPES[i], (a.title(), a.emoji()));
        }
        assert_eq!(ARCHETYPES.len(), Arch::ALL.len());

        let mut heavy = sample_report();
        heavy.act1_laptop.work_hour_job_hunting_visits = 50_000;
        heavy.act1_laptop.work_hour_shopping_visits = 40_000;
        heavy.act4_torture.total_meetings = 900;
        heavy.act4_torture.total_meeting_hours = 5_000.0;
        heavy.act2_agents.agents_detected = vec![
            "claude code".into(),
            "Codex CLI".into(),
            "my-secret-internal-agent".into(),
            "/home/jagri/bin/agent".into(),
        ];
        heavy.finale = synthesize_finale(
            &heavy.act1_laptop,
            &heavy.act2_agents,
            &heavy.act3_graveyard,
            &heavy.act4_torture,
        );
        // Sanity: the withheld badges really were awarded locally.
        let local: Vec<&str> = heavy
            .finale
            .badges
            .iter()
            .map(|b| b.title.as_str())
            .collect();
        assert!(local.contains(&"Calendar Gladiator"), "{local:?}");
        assert!(local.contains(&"On-The-Clock Strategist"), "{local:?}");
        for mut r in [
            heavy,
            sample_report(),
            real_like_report(),
            crate::demo::build_demo_report(2026, false),
        ] {
            finalize_report(&mut r, None);
            let s = &r.share;
            assert!(!s.metrics.iter().any(|m| m.key == "meeting_hours"));
            for b in &s.badges {
                assert!(
                    BADGE_TITLES.contains(&b.as_str()),
                    "badge {b} not whitelisted"
                );
            }
            for a in &s.agents {
                assert!(
                    KNOWN_AGENTS.contains(&a.as_str()),
                    "agent {a} not whitelisted"
                );
            }
            for t in &s.tiers {
                assert!(
                    TIER_NAMES.contains(&(t.metric.as_str(), t.tier.as_str(), t.emoji.as_str())),
                    "tier {t:?} not whitelisted"
                );
            }
            assert!(ARCHETYPES.contains(&(s.archetype_title.as_str(), s.archetype_emoji.as_str())));
            for m in &s.archetype_mix {
                assert!(ARCHETYPES.contains(&(m.title.as_str(), m.emoji.as_str())));
            }
            let json = serde_json::to_string(s).unwrap().to_lowercase();
            for bad in [
                "job",
                "shopping",
                "meeting hours",
                "gladiator",
                "strategist",
                "secret",
            ] {
                assert!(!json.contains(bad), "share contains {bad:?}: {json}");
            }
        }
    }

    #[test]
    fn finalize_on_empty_report_is_graceful() {
        let mut r = WrappedReport {
            year: 2026,
            ..Default::default()
        };
        finalize_report(&mut r, None);
        assert!(r.finale.hooks.is_empty());
        assert!(!r.finale.archetype_title.is_empty());
        assert!(!r.finale.hook.is_empty());
        assert!(!r.finale.hook.contains('{'));
        assert!(r.share.metrics.is_empty());
        assert!(r.finale.share_caption.chars().count() <= 280);
        assert!(!r.links.repo_url.is_empty());
    }

    #[test]
    fn redacts_all_sensitive_identifiers_preserving_extensions() {
        let mut report = sample_report();
        finalize_report(&mut report, None);
        apply_redaction(&mut report);

        assert!(report.redacted);
        assert_eq!(report.host_name, "redacted-laptop");
        assert_eq!(
            report.act1_laptop.bookmark_graveyard_samples[0],
            "bookmark-01"
        );
        assert_eq!(
            report.act1_laptop.final_v2_shame_files[0].name,
            "document-01.pdf"
        );
        assert_eq!(
            report.act1_laptop.final_v2_shame_files[0].copies_or_version,
            5
        );
        assert_eq!(
            report.act2_agents.most_fought_over_files[0].name,
            "file-01.rs"
        );
        assert_eq!(
            report
                .act2_agents
                .longest_retry_loop
                .as_ref()
                .unwrap()
                .session_label,
            "session-01"
        );
        assert_eq!(report.act3_graveyard.abandoned_repo_names[0], "project-01");
        assert_eq!(
            report
                .act3_graveyard
                .oldest_stash
                .as_ref()
                .unwrap()
                .repo_name,
            "project-01"
        );
        assert_eq!(
            report.act3_graveyard.oldest_stash.as_ref().unwrap().message,
            "redacted stash message"
        );
        assert_eq!(
            report.act3_graveyard.heaviest_dead_repos[0].repo_name,
            "project-01"
        );
        assert_eq!(
            report.act3_graveyard.commit_madness_samples[0],
            "redacted commit #01"
        );
        assert_eq!(
            report.act4_torture.repeated_search_amnesia[0].name,
            "query-01"
        );
        assert_eq!(
            report.act4_torture.top_meeting_title.as_deref(),
            Some("meeting-01")
        );
        assert!(!report
            .act4_torture
            .roast_line
            .contains("Confidential Board Prep"));
        assert!(!report
            .act4_torture
            .roast_line
            .contains("git undo last commit"));
        let json = serde_json::to_string(&report).unwrap();
        for s in [
            "git undo last commit",
            "Confidential Board Prep",
            "stealth-unicorn",
            "alice-work-mbp",
        ] {
            assert!(!json.contains(s), "redacted report leaked {s}");
        }
    }

    #[test]
    fn redaction_anonymizes_human_co_authors_but_keeps_agents() {
        let mut r = sample_report();
        r.act3_graveyard.agent_commit_signers = vec![
            NamedCount {
                name: "Claude".into(),
                count: 5,
            },
            NamedCount {
                name: "Bob Jones".into(),
                count: 2,
            },
        ];
        apply_redaction(&mut r);
        assert_eq!(r.act3_graveyard.agent_commit_signers[0].name, "Claude");
        assert_eq!(
            r.act3_graveyard.agent_commit_signers[1].name,
            "co-author-02"
        );
    }
}
