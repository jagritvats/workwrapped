-- Anonymous public listing + global counters.
--
-- A card is on the board one of two ways (never both):
--   listed = 1       claimed with GitHub (shown as @login with a ✓ verified badge)
--   listed_anon = 1  listed with the deck's delete token, no identity (shown as "Anonymous")
-- Claiming an anonymously listed card upgrades it (listed_anon -> 0, listed -> 1).

ALTER TABLE cards ADD COLUMN listed_anon INTEGER NOT NULL DEFAULT 0;
ALTER TABLE cards ADD COLUMN listed_at INTEGER; -- unix seconds of the last listing (anon or GitHub)

CREATE INDEX cards_anon_year ON cards (year, listed_anon);

-- Per-year counters that outlive cards (expiry never decrements them).
--   cards_total            cards created, minus cards their owner DELETEd
--   archetype:<title>      same, per archetype
--   listed_github          cards on the board via GitHub right now
--   listed_anon            cards on the board anonymously right now
CREATE TABLE counters (
  year  INTEGER NOT NULL,
  key   TEXT NOT NULL,
  n     INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (year, key)
);

-- Backfill from the cards that exist now.
INSERT INTO counters (year, key, n)
  SELECT year, 'cards_total', COUNT(*) FROM cards GROUP BY year;
INSERT INTO counters (year, key, n)
  SELECT year, 'archetype:' || archetype_title, COUNT(*) FROM cards GROUP BY year, archetype_title;
INSERT INTO counters (year, key, n)
  SELECT year, 'listed_github', COUNT(*) FROM cards WHERE listed = 1 GROUP BY year;
INSERT INTO counters (year, key, n)
  SELECT year, 'listed_anon', COUNT(*) FROM cards WHERE listed_anon = 1 AND listed = 0 GROUP BY year;
