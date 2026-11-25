-- Timeline order indexes (M7 benchmark, docs/PERFORMANCE.md).
--
-- Timelines sort by COALESCE(published_at, inserted_at), id. No index matched
-- that expression, so opening the All timeline or a folder read every one of
-- the user's entries and sorted them (about 65 ms on 100k entries). With these,
-- SQLite walks the index in timeline order and stops after one page.
-- The expressions must stay identical to the ones in entries.rs for the
-- planner to use them.
CREATE INDEX idx_entries_user_sort ON entries(user_id, COALESCE(published_at, inserted_at) DESC, id DESC);
-- Without a per-feed equivalent the planner would walk the user index for a
-- single feed too, which is slow for quiet feeds.
CREATE INDEX idx_entries_feed_sort ON entries(feed_id, COALESCE(published_at, inserted_at) DESC, id DESC);
