-- Finishing milestone 1.

-- Unsubscribing keeps the feed row (hidden) while starred / read-later entries
-- still reference it, so saved items survive with their source title.
ALTER TABLE feeds ADD COLUMN unsubscribed_at INTEGER;
-- Set when a permanent redirect (301/308) moved the feed to a new URL.
ALTER TABLE feeds ADD COLUMN previous_url TEXT;
DROP INDEX idx_feeds_next_check;
CREATE INDEX idx_feeds_next_check ON feeds(paused, next_check_at) WHERE unsubscribed_at IS NULL;

-- Richer entry model (author link/avatar, language, Folo-style extra links).
ALTER TABLE entries ADD COLUMN author_url TEXT;
ALTER TABLE entries ADD COLUMN author_avatar TEXT;
ALTER TABLE entries ADD COLUMN language TEXT;
ALTER TABLE entries ADD COLUMN extra_links_json TEXT NOT NULL DEFAULT '[]';
-- When image dimensions / blurhash were computed for this entry's media.
ALTER TABLE entries ADD COLUMN media_probed_at INTEGER;

-- Job queue: at most one queued/running job per (kind, dedupe_key).
ALTER TABLE jobs ADD COLUMN dedupe_key TEXT;
CREATE UNIQUE INDEX idx_jobs_dedupe ON jobs(kind, dedupe_key)
    WHERE dedupe_key IS NOT NULL AND status IN ('queued', 'running');
