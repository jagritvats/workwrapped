-- Rank preview (GET /api/cards/:id/rank) and board reads.
--
-- Partial covering index over the cards currently on a board (GitHub or anonymous): the rank
-- query aggregates every board metric for one year in a single index-only scan of the listed
-- rows (never the unlisted ones), and the board's ORDER BY chaos_score uses it too. Only listed
-- rows have entries, so creating/expiring unlisted cards costs nothing extra.

CREATE INDEX cards_on_board_year ON cards (
  year, chaos_score, rage_prompts, spend_usd, abandoned_startups, uptime_days, agent_commit_pct,
  late_night_commits, listed, listed_anon
) WHERE listed = 1 OR listed_anon = 1;
