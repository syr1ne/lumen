-- no-transaction
-- Milestone 6: accounts (ADR 0009). Owned rows get a `user_id`; rows from
-- installs that had no accounts keep NULL until the first account claims them.
--
-- `feeds`, `integrations` and `settings` need a different uniqueness (per
-- user), which SQLite can only change by rebuilding the table. The rebuild
-- follows SQLite's documented procedure: foreign keys off, copy, drop,
-- rename, all inside one transaction.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    email         TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    name          TEXT    NOT NULL DEFAULT '',
    password_hash TEXT    NOT NULL,
    admin         INTEGER NOT NULL DEFAULT 0,
    disabled      INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    last_login_at INTEGER
);

-- Browser sessions and API tokens; only the SHA-256 of the token is stored.
CREATE TABLE sessions (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash   TEXT    NOT NULL UNIQUE,
    kind         TEXT    NOT NULL DEFAULT 'browser',   -- browser | token
    name         TEXT    NOT NULL DEFAULT '',
    user_agent   TEXT,
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    expires_at   INTEGER
);
CREATE INDEX sessions_user ON sessions(user_id);

-- ── feeds: URL unique per user ──────────────────────────────────────────────
CREATE TABLE feeds_new (
    id                        INTEGER PRIMARY KEY,
    user_id                   INTEGER REFERENCES users(id) ON DELETE CASCADE,
    url                       TEXT    NOT NULL,
    site_url                  TEXT,
    title                     TEXT,
    custom_title              TEXT,
    description               TEXT,
    image                     TEXT,
    language                  TEXT,
    folder_id                 INTEGER REFERENCES folders(id) ON DELETE SET NULL,
    sort_order                REAL    NOT NULL DEFAULT 0,
    view_type                 INTEGER NOT NULL DEFAULT 0,
    etag                      TEXT,
    last_modified             TEXT,
    ttl                       INTEGER,
    refresh_interval_override INTEGER,
    next_check_at             INTEGER NOT NULL DEFAULT 0,
    error_count               INTEGER NOT NULL DEFAULT 0,
    last_error                TEXT,
    last_checked_at           INTEGER,
    last_success_at           INTEGER,
    is_rsshub                 INTEGER NOT NULL DEFAULT 0,
    rsshub_route              TEXT,
    websub_hub                TEXT,
    websub_topic              TEXT,
    websub_secret             TEXT,
    websub_lease_until        INTEGER,
    paused                    INTEGER NOT NULL DEFAULT 0,
    settings_json             TEXT    NOT NULL DEFAULT '{}',
    created_at                INTEGER NOT NULL,
    unsubscribed_at           INTEGER,
    previous_url              TEXT,
    error_since               INTEGER,
    UNIQUE (user_id, url)
);
INSERT INTO feeds_new (id, url, site_url, title, custom_title, description, image, language,
    folder_id, sort_order, view_type, etag, last_modified, ttl, refresh_interval_override,
    next_check_at, error_count, last_error, last_checked_at, last_success_at, is_rsshub,
    rsshub_route, websub_hub, websub_topic, websub_secret, websub_lease_until, paused,
    settings_json, created_at, unsubscribed_at, previous_url, error_since)
SELECT id, url, site_url, title, custom_title, description, image, language,
    folder_id, sort_order, view_type, etag, last_modified, ttl, refresh_interval_override,
    next_check_at, error_count, last_error, last_checked_at, last_success_at, is_rsshub,
    rsshub_route, websub_hub, websub_topic, websub_secret, websub_lease_until, paused,
    settings_json, created_at, unsubscribed_at, previous_url, error_since
FROM feeds;
DROP TABLE feeds;
ALTER TABLE feeds_new RENAME TO feeds;
CREATE INDEX idx_feeds_folder ON feeds(folder_id, sort_order);
CREATE INDEX idx_feeds_next_check ON feeds(paused, next_check_at) WHERE unsubscribed_at IS NULL;
CREATE INDEX idx_feeds_user ON feeds(user_id);

-- ── integrations: one row per kind per user ─────────────────────────────────
CREATE TABLE integrations_new (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER REFERENCES users(id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 0,
    config_json TEXT    NOT NULL DEFAULT '{}',
    secrets_enc BLOB,
    updated_at  INTEGER NOT NULL,
    UNIQUE (user_id, kind)
);
INSERT INTO integrations_new (id, kind, enabled, config_json, secrets_enc, updated_at)
SELECT id, kind, enabled, config_json, secrets_enc, updated_at FROM integrations;
DROP TABLE integrations;
ALTER TABLE integrations_new RENAME TO integrations;

-- ── settings: per user (user_id 0 = server-wide, -1 = not claimed yet) ──────
CREATE TABLE settings_new (
    user_id    INTEGER NOT NULL,
    key        TEXT    NOT NULL,
    value_json TEXT    NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, key)
) WITHOUT ROWID;
INSERT INTO settings_new (user_id, key, value_json, updated_at)
SELECT CASE WHEN key IN ('fetch', 'media') THEN 0 ELSE -1 END, key, value_json, updated_at
FROM settings;
DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;

-- ── Owner columns ───────────────────────────────────────────────────────────
ALTER TABLE entries ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE folders ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE inboxes ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE lists ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE smart_folders ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE actions ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE notifications ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE notification_channels ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE custom_integrations ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE ai_providers ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE chat_sessions ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE chat_files ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE mcp_servers ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE ai_tasks ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE ai_usage ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE highlights ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;

UPDATE entries SET user_id = (SELECT f.user_id FROM feeds f WHERE f.id = entries.feed_id)
    WHERE feed_id IS NOT NULL;

CREATE INDEX idx_entries_user ON entries(user_id, published_at DESC);
CREATE INDEX idx_folders_user ON folders(user_id);
CREATE INDEX idx_inboxes_user ON inboxes(user_id);
CREATE INDEX idx_lists_user ON lists(user_id);
CREATE INDEX idx_actions_user ON actions(user_id);
CREATE INDEX idx_notifications_user ON notifications(user_id);
CREATE INDEX idx_chat_sessions_user ON chat_sessions(user_id, updated_at DESC);

COMMIT;
PRAGMA foreign_keys = ON;
