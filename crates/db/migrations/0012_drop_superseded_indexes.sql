-- Indexes superseded by 0011's sort indexes (same leading columns, plus the
-- timeline's actual sort expression). Every timeline query is scoped to a
-- user or a feed, so the global one is unused. Fewer indexes: cheaper
-- inserts and a smaller database.
DROP INDEX IF EXISTS idx_entries_timeline;
DROP INDEX IF EXISTS idx_entries_feed_time;
DROP INDEX IF EXISTS idx_entries_user;
