use crate::model::WrappedReport;

const STORY_TEMPLATE: &str = include_str!("assets/story_template.html");
const JSON_PLACEHOLDER: &str = "__WORKWRAPPED_JSON__";

/// Escape JSON text so it can be embedded safely inside a `<script type="application/json">` tag
/// without ever breaking out of the script element or tripping JS line-separator parsers.
fn escape_json_for_script(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + 16);
    for ch in json.chars() {
        match ch {
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out.replace("</", "<\\/").replace("<!--", "\\u003c!--")
}

/// Render the 100% self-contained single-file HTML5 Story web app for a `WrappedReport`.
pub fn render_html(report: &WrappedReport) -> String {
    let raw_json = serde_json::to_string(report).unwrap_or_else(|_| "{}".to_string());
    let safe_json = escape_json_for_script(&raw_json);
    STORY_TEMPLATE.replacen(JSON_PLACEHOLDER, &safe_json, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ActTimingsMs, AgentTherapyAct, DevGraveyardAct, FinaleSummary, LaptopAct,
        TortureAndCalendarAct,
    };
    use chrono::Utc;

    fn sample_report_with_hazards() -> WrappedReport {
        WrappedReport {
            version: "0.1.0".to_string(),
            year: 2026,
            generated_at: Utc::now(),
            is_demo: true,
            redacted: false,
            host_os: "windows".to_string(),
            host_name: "evil</script><script>alert(1)</script>host".to_string(),
            scan_duration_ms: 83,
            act_timings_ms: ActTimingsMs {
                laptop_ms: 12,
                agents_ms: 18,
                graveyard_ms: 44,
                torture_ms: 9,
            },
            act1_laptop: LaptopAct {
                available: true,
                roast_line: "Line sep \u{2028} and para sep \u{2029} <!-- comment -->".to_string(),
                ..LaptopAct::default()
            },
            act2_agents: AgentTherapyAct::default(),
            act3_graveyard: DevGraveyardAct::default(),
            act4_torture: TortureAndCalendarAct::default(),
            finale: FinaleSummary {
                archetype_title: "The Script Escaper".to_string(),
                ..FinaleSummary::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn renders_template_and_replaces_placeholder() {
        let report = sample_report_with_hazards();
        let html = render_html(&report);

        assert!(html.contains("<!DOCTYPE html>"));
        assert!(!html.contains(JSON_PLACEHOLDER));
        assert!(html.contains(r#"<script id="wrapped-data" type="application/json">"#));
        assert!(html.contains("The Script Escaper"));
    }

    #[test]
    fn template_loads_no_external_resources() {
        // The deck must work 100% offline: no remote scripts, images, fonts or stylesheets.
        let tpl = STORY_TEMPLATE.to_ascii_lowercase();
        for needle in [
            "src=\"http",
            "src='http",
            "src=\"//",
            "src='//",
            "@import url(http",
            "@import url(\"http",
            "@import url('http",
            "@import \"http",
            "@import 'http",
            "url(http",
            "url(\"http",
            "url('http",
            "url(//",
        ] {
            assert!(
                !tpl.contains(needle),
                "template contains external load: {needle}"
            );
        }
        for (i, _) in tpl.match_indices("<link") {
            let tag_end = tpl[i..].find('>').map(|e| i + e).unwrap_or(tpl.len());
            let tag = &tpl[i..tag_end];
            assert!(
                !(tag.contains("href=\"http")
                    || tag.contains("href='http")
                    || tag.contains("href=\"//")),
                "template links an external resource: {tag}"
            );
        }
        assert!(
            !tpl.contains("<iframe"),
            "template must not embed remote frames"
        );
    }

    /// Body of `function <name>(` in the template, up to the next top-level `\n  }\n`.
    fn js_fn_body(name: &str) -> &'static str {
        let start = STORY_TEMPLATE
            .find(&format!("function {name}("))
            .unwrap_or_else(|| panic!("template lost function {name}"));
        let end = STORY_TEMPLATE[start..]
            .find("\n  }\n")
            .map(|e| start + e)
            .expect("function end");
        &STORY_TEMPLATE[start..end]
    }

    #[test]
    fn shared_text_never_uses_the_custom_or_cli_hook() {
        // Posts, captions and share-safe canvases must only carry the safe (built-in template)
        // hook: never the localStorage custom hook or finale.hook / hook_template.
        for f in ["sharePayload", "shareCaption", "socialCaption", "safeHook"] {
            let body = js_fn_body(f);
            for bad in [
                "customTemplate",
                "currentHook",
                "fin().hook",
                "hook_template",
                "hookVars()",
            ] {
                assert!(!body.contains(bad), "{f} must not use {bad}");
            }
        }
        assert!(js_fn_body("renderHook").contains("state.privacy ? safeHook()"));
        for f in ["cvCover", "renderLinkCard", "coverHTML"] {
            let body = js_fn_body(f);
            assert!(
                !body.contains("currentHook"),
                "{f} must go through renderHook"
            );
        }
        // ?leaderboard= is only honored for demo decks or a localhost-served deck.
        assert!(STORY_TEMPLATE.contains("(DATA.is_demo || devHost)) lb = q.trim();"));
    }

    #[test]
    fn share_targets_share_in_one_tap_without_a_confirm_modal() {
        // The post-confirmation modal is gone: share targets post silently and share right away.
        for gone in [
            "function openPost(",
            "openPost(",
            "postScrim",
            "postSheet",
            "postSend",
            "postSkip",
        ] {
            assert!(!STORY_TEMPLATE.contains(gone), "template still has {gone}");
        }
        for f in ["shareTo", "shareNative", "shareInstagram"] {
            let body = js_fn_body(f);
            assert!(!body.contains("openScrim"), "{f} must not open a modal");
            assert!(
                body.contains("raceTimeout(ensurePost(POST_TIMEOUT_MS), SHARE_WAIT_MS)"),
                "{f} must cap the wait for the card link"
            );
        }
        let share_to = js_fn_body("shareTo");
        assert!(
            share_to.contains("openBlankPopup()"),
            "desktop popup opened on the tap"
        );
        assert!(
            share_to.contains(": LINKS.repo"),
            "falls back to the repo link"
        );
        assert!(
            share_to.contains("offerUndo(rec"),
            "offers Undo after a silent post"
        );
        assert!(STORY_TEMPLATE.contains("const SHARE_WAIT_MS = 4000;"));
        // What is posted is always the share-safe payload and image, whatever the toggle says.
        let post = js_fn_body("postCard");
        assert!(post.contains("const card = sharePayload();"));
        assert!(post.contains("linkCardDataUrl()"));
        assert!(!post.contains("exportSafe") && !post.contains("state.privacy"));
        assert!(js_fn_body("linkCardDataUrl").contains("withPrivacy(true"));
        // The JSON preview and the GitHub claim stay reachable in the sheet.
        assert!(js_fn_body("socNote").contains("what's sent?"));
        let panel = js_fn_body("postPanel");
        assert!(panel.contains("Post publicly with GitHub"));
        assert!(panel.contains("Keep unlisted"));
    }

    #[test]
    fn post_panel_offers_github_anonymous_and_unlisted() {
        // After a post (explicit or one-tap): GitHub (primary), anonymous (secondary), keep
        // unlisted (tertiary text link); once anonymous: undo + the GitHub upgrade.
        let panel = js_fn_body("postPanel");
        let gh = panel
            .find("\"btn go\", \"Post publicly with GitHub &rarr;\"")
            .expect("primary GitHub button");
        let anon = panel
            .find(">${busy ? \"Posting&hellip;\" : \"Post anonymously\"}</button>")
            .expect("secondary anonymous button");
        let keep = panel
            .find("<button type=\"button\" class=\"quiet-link post-keep\" data-act=\"keep\">Keep unlisted</button>")
            .expect("tertiary keep-unlisted text link");
        assert!(
            gh < anon && anon < keep,
            "order: GitHub, anonymous, keep unlisted"
        );
        assert!(panel.contains("data-act=\"listanon\""));
        assert!(panel.contains("On the board anonymously"));
        assert!(panel.contains("data-act=\"unlistanon\""));
        assert!(panel.contains(">${busy ? \"undoing&hellip;\" : \"undo\"}</button>"));
        assert!(
            panel.contains(r#"ghLink("btn go post-attach", "Attach your GitHub account"#),
            "attaching GitHub stays on offer as a real button once anonymous"
        );

        // The anonymous listing only sends the stored delete token, to /list or /unlist.
        let list = js_fn_body("setAnonListing");
        assert!(list.contains("(on ? \"/list\" : \"/unlist\")"));
        assert!(list.contains("body: JSON.stringify({ delete_token: String(rec.delete_token) })"));
        assert!(list.contains("credentials: \"omit\""));
        assert!(!list.contains("sharePayload") && !list.contains("exportSafe"));
        // Older leaderboards (no /list route) get a friendly toast.
        assert!(list.contains("Anonymous posting isn't available on this leaderboard"));
        assert!(list.contains("msg !== \"not found or bad token\""));
    }

    #[test]
    fn post_panel_shows_a_rank_preview_and_failures_render_nothing() {
        // The panel asks /rank for the card (cached per card) and puts one line above the
        // choices; the primary button text stays the same.
        let panel = js_fn_body("postPanel");
        assert!(panel.contains("ensureRank(prev);"));
        let line = panel.find("${rankLine(prev.id)}").expect("rank line hook");
        let choices = panel.find("${choices}").expect("choices");
        assert!(line < choices, "rank line sits above the choices");
        assert!(panel.contains("\"btn go\", \"Post publicly with GitHub &rarr;\""));

        // GET only, no credentials, 3 s cap; any failure (network, timeout, non-2xx such as an
        // older server's 404) resolves to null instead of throwing.
        assert!(STORY_TEMPLATE.contains("const RANK_TIMEOUT_MS = 3000;"));
        let get = js_fn_body("getJsonQuiet");
        assert!(get.contains("credentials: \"omit\""));
        assert!(get.contains("raceTimeout(go, RANK_TIMEOUT_MS)"));
        assert!(get.contains("r.ok ? r.json() : null"));
        assert!(get.contains("} catch (_) {\n      return null;"));
        for bad in [
            "method",
            "body:",
            "sharePayload",
            "delete_token",
            "exportSafe",
        ] {
            assert!(!get.contains(bad), "rank fetch must not send {bad}");
        }
        let load = js_fn_body("loadRank");
        assert!(load.contains("\"/rank\""));
        assert!(load.contains("if (!d) return { state: \"none\""));
        assert!(js_fn_body("cleanRank").contains("return null;"));
        // Cached per card: one request until the cache entry goes stale.
        assert!(js_fn_body("ensureRank").contains("if (c && (c.loading || !c.stale)) return;"));

        // Not loaded / failed / malformed -> no markup at all.
        let render = js_fn_body("rankLine");
        assert!(render.contains("if (!c || c.state !== \"ok\" || !c.data) return \"\";"));
        assert!(render.contains("class=\"post-rank"));
        for copy in [
            "&#127942; ",
            "\" &middot; top \"",
            "\" for \" + bestLabel",
            "\"Join <b>\"",
        ] {
            assert!(render.contains(copy), "rank copy lost {copy}");
        }
        // Server-provided label and year are escaped.
        assert!(render.contains("esc(best.label"));
        assert!(render.contains("esc(d.year)"));
    }

    #[test]
    fn every_slide_carries_an_in_frame_stamp_with_fixed_link_text_only() {
        // A row of its own inside the stage frame, after the slide viewport (so it never sits over
        // slide content and an OS screenshot of the card includes it).
        let viewport = STORY_TEMPLATE
            .find(r#"<div id="slideViewport" class="slide-viewport">"#)
            .expect("viewport");
        let stamp = STORY_TEMPLATE
            .find(r#"<div id="stageStamp" class="stage-stamp" hidden></div>"#)
            .expect("stamp element");
        let stage_end = STORY_TEMPLATE.find("</section>").expect("stage end");
        assert!(
            viewport < stamp && stamp < stage_end,
            "stamp is in the frame, under the slide"
        );
        let css_at = STORY_TEMPLATE.find("  .stage-stamp {").expect("stamp css");
        let css = &STORY_TEMPLATE[css_at..css_at + STORY_TEMPLATE[css_at..].find('}').unwrap()];
        assert!(css.contains("flex: none;") && !css.contains("position: absolute"));
        assert!(css.contains("pointer-events: none;"), "taps still navigate");
        assert!(STORY_TEMPLATE.contains("$(\"stageStamp\").innerHTML = stampHTML();"));

        // Install command + public site from LINKS; nothing from the report.
        let st = js_fn_body("stampHTML");
        assert!(st.contains("esc(LINKS.install)") && st.contains("esc(LINKS.siteShort)"));
        for bad in ["DATA", "fin()", "host", "state."] {
            assert!(!st.contains(bad), "stamp must not use {bad}");
        }
        // The site is the configured leaderboard origin (demo decks included), else the repo.
        assert!(STORY_TEMPLATE.contains("const board = okUrl(l.leaderboard_url) ? String(l.leaderboard_url).trim().replace(/\\/+$/, \"\") : \"\";"));
        assert!(STORY_TEMPLATE.contains("const site = board || repo;"));

        // The receipt QR (slide and PNG export) points at the same site.
        let receipt = js_fn_body("receiptHTML");
        assert!(receipt.contains("QR.dataUrl(LINKS.site, 4)"));
        assert!(receipt.contains("<b>SCAN TO WRAP YOURS</b>${esc(LINKS.siteShort)"));
        let paper = js_fn_body("cvReceiptPaper");
        assert!(paper.contains("QR.draw(ctx, LINKS.site, "));
        assert!(paper.contains("drawWrapped(ctx, LINKS.siteShort, "));
    }

    #[test]
    fn receipt_ends_with_a_board_cta_wired_to_the_existing_post_flow() {
        let receipt = js_fn_body("receiptHTML");
        let cta = receipt
            .find("${boardCtaOn() ? `<div class=\"board-cta\">")
            .expect("board CTA on the receipt");
        let btn = receipt
            .find("data-action=\"board\">&#127942; Put me on the ${esc(YEAR)} board</button>")
            .expect("primary board button");
        let export = receipt
            .find("data-action=\"export\">or export the receipt</button>")
            .expect("secondary export link");
        assert!(cta < btn && btn < export);
        // Leaderboard disabled: the old export hint instead.
        let hint = receipt
            .find("Hit Share to export this receipt")
            .expect("export hint fallback");
        assert!(export < hint);
        // A smaller one on the archetype slide.
        assert!(js_fn_body("archetypeHTML").contains(
            "${boardCtaOn() ? `<button type=\"button\" class=\"board-btn mini\" data-action=\"board\">&#127942; Put me on the board</button>` : \"\"}"
        ));
        // Shown when this deck can post, or in demo decks that know the board; hidden when the
        // leaderboard URL is empty (LINKS.leaderboard and LINKS.board both "").
        assert!(STORY_TEMPLATE.contains(
            "function boardCtaOn() { return canPost() || (!!DATA.is_demo && !!LINKS.board); }"
        ));

        assert!(STORY_TEMPLATE.contains("else if (a === \"board\") boardCta();"));
        assert!(STORY_TEMPLATE.contains("else if (a === \"export\") openShare();"));
        let tap = js_fn_body("boardCta");
        // Demo decks explain instead of posting (and return before any post).
        let demo = tap.find("if (!canPost()) {").expect("demo branch");
        assert!(tap.contains(
            "Demo decks don't post. Run \" + LINKS.install + \" to put yours on the board"
        ));
        let ret = tap.find("return;").expect("demo returns");
        // The tap is the consent: the same post as the sheet's "Post to leaderboard" row.
        let post = tap
            .find("if (!existingPost()) postFromSheet();")
            .expect("posts via the sheet flow");
        assert!(demo < ret && ret < post);
        assert!(tap.contains("openShare();"));
        let flow = js_fn_body("postFromSheet");
        assert!(flow.contains("try { await ensurePost(POST_TIMEOUT_MS); } catch (err) { shareUi.postErr = postErrMsg(err); }"));
        assert!(!flow.contains("fetch(") && !flow.contains("sharePayload"));
        assert!(STORY_TEMPLATE
            .contains("} else if (act === \"post\") {\n        await postFromSheet();"));
        assert_eq!(
            STORY_TEMPLATE
                .matches("await ensurePost(POST_TIMEOUT_MS)")
                .count(),
            1,
            "one copy of the explicit-post code"
        );

        // Nothing is fetched before the tap: rendering the slides/stamp never touches the network,
        // and boardCta() only runs from the click handler.
        for f in ["receiptHTML", "archetypeHTML", "stampHTML"] {
            let body = js_fn_body(f);
            for bad in [
                "fetch(",
                "ensurePost",
                "postCard",
                "ensureRank",
                "postFromSheet",
                "boardCta()",
            ] {
                assert!(!body.contains(bad), "{f} must not call {bad}");
            }
        }
        assert_eq!(STORY_TEMPLATE.matches("boardCta();").count(), 1);
        assert_eq!(STORY_TEMPLATE.matches("postFromSheet();").count(), 2);
    }

    #[test]
    fn receipt_rows_never_clip_the_value() {
        // label (shrinks, ellipsizes) · leader (flexes) · value (never shrinks).
        assert!(STORY_TEMPLATE.contains(".receipt-line-v { font-weight: 900; color: #111827; flex: none; white-space: nowrap; }"));
        assert!(STORY_TEMPLATE.contains(".receipt-line-dots { flex: 1 1 0;"));
        assert!(js_fn_body("fitSlide").contains("fitReceipt(slideRootEl)"));
        // Every Rust headline_stats label has a short form for narrow rows.
        for label in [
            "screenshots hoarded",
            "late-night page loads",
            "bookmark graveyard",
            "pages visited",
            "agent prompts sent",
            "est. token spend",
            "zombie mcp tax",
            "dead artifact tax",
            "abandoned startups",
            "longest uptime streak",
            "crashes survived",
            "sleep/wake cycles",
        ] {
            assert!(
                STORY_TEMPLATE.contains(&format!("\"{label}\": \"")),
                "no short label for {label}"
            );
        }
        // The canvas never truncates a value (only the label, after all shorter forms).
        let cv = js_fn_body("cvReceiptPaper");
        assert!(!cv.contains("truncateText(ctx, st.value"));
        assert!(cv.contains("fm.compact"));
    }

    #[test]
    fn controls_guide_lives_in_an_info_popover_and_short_screens_get_a_side_rail() {
        // The always-visible shortcut line is gone: the guide is an (i) popover in the control bar.
        assert!(!STORY_TEMPLATE.contains("class=\"kbd-hint\""));
        for needle in [
            r#"id="btnInfo""#,
            r#"aria-controls="infoPop""#,
            r#"aria-haspopup="dialog""#,
            r#"id="infoPop" class="popover info-pop" role="dialog" aria-labelledby="infoTitle" tabindex="-1""#,
            "<kbd>Space</kbd>",
            "<kbd>M</kbd>",
            r#"id="infoRepo""#,
        ] {
            assert!(
                STORY_TEMPLATE.contains(needle),
                "info popover lost {needle}"
            );
        }
        let set_info = js_fn_body("setInfo");
        assert!(set_info.contains("btnInfo.setAttribute(\"aria-expanded\""));
        assert!(set_info.contains("infoPop.focus("));
        assert!(set_info.contains("btnInfo.focus("));
        // Esc closes it and hands focus back to the (i) button.
        assert!(STORY_TEMPLATE.contains(
            r#"if (e.key === "Escape") { setPopover(false); setInfo(false, true); return; }"#
        ));
        // Short-but-wide viewports (13" laptop browser windows) put the controls in a side rail
        // so the card gets the height; a tighter tier for very short windows.
        assert!(STORY_TEMPLATE.contains("@media (min-width: 700px) and (max-height: 900px) {"));
        assert!(STORY_TEMPLATE.contains("@media (min-width: 700px) and (max-height: 680px) {"));
        assert!(STORY_TEMPLATE.contains("width: min(430px, calc((100dvh - 24px) * 0.5625));"));
    }

    #[test]
    fn escapes_closing_script_tags_and_line_separators() {
        let report = sample_report_with_hazards();
        let html = render_html(&report);

        assert!(!html.contains("</script><script>alert(1)</script>"));
        assert!(html.contains("<\\/script><script>alert(1)<\\/script>"));
        assert!(!html.contains('\u{2028}'));
        assert!(!html.contains('\u{2029}'));
        assert!(html.contains("\\u2028"));
        assert!(html.contains("\\u2029"));

        // Verify the embedded payload between the wrapped-data script tags is still valid JSON.
        let marker = r#"<script id="wrapped-data" type="application/json">"#;
        let start = html.find(marker).expect("wrapped-data tag missing") + marker.len();
        let end = html[start..]
            .find("</script>")
            .expect("closing script tag missing")
            + start;
        let embedded_json = &html[start..end];
        let parsed: serde_json::Value =
            serde_json::from_str(embedded_json).expect("embedded JSON must parse cleanly");
        assert_eq!(parsed["year"], 2026);
        assert_eq!(
            parsed["host_name"],
            "evil</script><script>alert(1)</script>host"
        );
    }
}
