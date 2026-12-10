-- WorkWrapped leaderboard schema.
-- Cards are anonymous until claimed via GitHub; only claimed + listed cards appear on the board.

CREATE TABLE cards (
  id                  TEXT PRIMARY KEY,           -- short unguessable slug
  year                INTEGER NOT NULL,
  archetype_title     TEXT NOT NULL,
  payload             TEXT NOT NULL,              -- sanitized SharePayload JSON (re-validated on write)
  created_at          INTEGER NOT NULL,           -- unix seconds
  claim_hash          TEXT NOT NULL,              -- SHA-256 of claim token (raw token never stored)
  delete_hash         TEXT NOT NULL,              -- SHA-256 of delete token
  has_image           INTEGER NOT NULL DEFAULT 0,

  -- Denormalized leaderboard columns (NULL = metric absent on the card)
  chaos_score         REAL,
  rage_prompts        REAL,
  spend_usd           REAL,
  abandoned_startups  REAL,
  uptime_days         REAL,
  agent_commit_pct    REAL,
  late_night_commits  REAL,

  -- GitHub claim (NULL until claimed)
  gh_id               INTEGER,
  gh_login            TEXT,
  gh_avatar           TEXT,
  claimed_at          INTEGER,
  listed              INTEGER NOT NULL DEFAULT 0
);

-- One listed card per GitHub user per year (claim flow unlists the previous one first).
CREATE UNIQUE INDEX cards_one_listed_per_user_year ON cards (gh_id, year) WHERE listed = 1;
CREATE INDEX cards_listed_year ON cards (year, listed);

-- Client-rendered 1200x630 social preview, validated + stripped of metadata chunks.
CREATE TABLE card_images (
  card_id  TEXT PRIMARY KEY REFERENCES cards (id) ON DELETE CASCADE,
  png      BLOB NOT NULL
);

-- Fixed-window rate limit counters keyed by HMAC(secret, scope|ip|window). No raw IPs.
CREATE TABLE rate_limits (
  key         TEXT PRIMARY KEY,
  count       INTEGER NOT NULL,
  expires_at  INTEGER NOT NULL
);
CREATE INDEX rate_limits_expiry ON rate_limits (expires_at);
