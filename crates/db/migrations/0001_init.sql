-- Lumen initial schema.
-- Conventions:
--   * timestamps are INTEGER unix milliseconds (UTC)
--   * *_json columns hold JSON validated by serde structs in lumen-db::models
--   * view_type: 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications

-- ── Folders (unlimited nesting via parent_id) ───────────────────────────────
CREATE TABLE folders (
    id            INTEGER PRIMARY KEY,
    parent_id     INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    name          TEXT    NOT NULL,
    icon          TEXT,
    color         TEXT,
    sort_order    REAL    NOT NULL DEFAULT 0,
    collapsed     INTEGER NOT NULL DEFAULT 0,
    default_view  INTEGER,
    settings_json TEXT    NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL,
    CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX idx_folders_parent ON folders(parent_id, sort_order);

-- ── Feeds ───────────────────────────────────────────────────────────────────
CREATE TABLE feeds (
    id                        INTEGER PRIMARY KEY,
    url                       TEXT    NOT NULL UNIQUE,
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
    ttl                       INTEGER,            -- minutes, from the feed itself
    refresh_interval_override INTEGER,            -- seconds, user override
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
    created_at                INTEGER NOT NULL
);
CREATE INDEX idx_feeds_folder ON feeds(folder_id, sort_order);
CREATE INDEX idx_feeds_next_check ON feeds(paused, next_check_at);

-- ── Inboxes (webhook / email sources) ───────────────────────────────────────
CREATE TABLE inboxes (
    id             INTEGER PRIMARY KEY,
    handle         TEXT    NOT NULL UNIQUE,
    title          TEXT    NOT NULL,
    webhook_secret TEXT    NOT NULL,
    email_address  TEXT,
    folder_id      INTEGER REFERENCES folders(id) ON DELETE SET NULL,
    view_type      INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL
);

-- ── Entries ─────────────────────────────────────────────────────────────────
-- An entry belongs to exactly one source: a feed or an inbox.
CREATE TABLE entries (
    id                INTEGER PRIMARY KEY,
    feed_id           INTEGER REFERENCES feeds(id) ON DELETE CASCADE,
    inbox_id          INTEGER REFERENCES inboxes(id) ON DELETE CASCADE,
    guid              TEXT    NOT NULL,
    dedupe_hash       TEXT    NOT NULL,           -- sha256(url + title), fallback dedupe
    url               TEXT,
    title             TEXT,
    author            TEXT,
    description       TEXT,                       -- plain-text summary
    content_html      TEXT,                       -- sanitised
    content_readable  TEXT,                       -- sanitised readability extraction
    published_at      INTEGER,
    inserted_at       INTEGER NOT NULL,
    media_json        TEXT    NOT NULL DEFAULT '[]',
    attachments_json  TEXT    NOT NULL DEFAULT '[]',
    categories_json   TEXT    NOT NULL DEFAULT '[]',
    read_at           INTEGER,
    starred_at        INTEGER,
    read_later_at     INTEGER,
    hidden            INTEGER NOT NULL DEFAULT 0,
    ai_summary        TEXT,
    translations_json TEXT    NOT NULL DEFAULT '{}',
    extracted_at      INTEGER,
    CHECK ((feed_id IS NULL) <> (inbox_id IS NULL))
);
CREATE UNIQUE INDEX idx_entries_feed_guid  ON entries(feed_id, guid)  WHERE feed_id IS NOT NULL;
CREATE UNIQUE INDEX idx_entries_inbox_guid ON entries(inbox_id, guid) WHERE inbox_id IS NOT NULL;
CREATE INDEX idx_entries_feed_hash  ON entries(feed_id, dedupe_hash);
CREATE INDEX idx_entries_timeline   ON entries(published_at DESC, id DESC);
CREATE INDEX idx_entries_feed_time  ON entries(feed_id, published_at DESC, id DESC);
CREATE INDEX idx_entries_unread     ON entries(feed_id) WHERE read_at IS NULL AND hidden = 0;
CREATE INDEX idx_entries_starred    ON entries(starred_at DESC) WHERE starred_at IS NOT NULL;
CREATE INDEX idx_entries_readlater  ON entries(read_later_at DESC) WHERE read_later_at IS NOT NULL;
CREATE INDEX idx_entries_history    ON entries(read_at DESC) WHERE read_at IS NOT NULL;

-- Full-text search. External-content FTS5 reading from a view (so the indexed
-- "content" column can prefer the readability text), kept in sync by triggers.
CREATE VIEW entries_fts_src AS
    SELECT id, title, author, description,
           COALESCE(content_readable, content_html) AS content, ai_summary
    FROM entries;
CREATE VIRTUAL TABLE entries_fts USING fts5(
    title, author, description, content, ai_summary,
    content = 'entries_fts_src', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER entries_ai AFTER INSERT ON entries BEGIN
    INSERT INTO entries_fts(rowid, title, author, description, content, ai_summary)
    VALUES (new.id, new.title, new.author, new.description,
            COALESCE(new.content_readable, new.content_html), new.ai_summary);
END;
CREATE TRIGGER entries_ad AFTER DELETE ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, title, author, description, content, ai_summary)
    VALUES ('delete', old.id, old.title, old.author, old.description,
            COALESCE(old.content_readable, old.content_html), old.ai_summary);
END;
CREATE TRIGGER entries_au AFTER UPDATE OF title, author, description, content_html, content_readable, ai_summary ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, title, author, description, content, ai_summary)
    VALUES ('delete', old.id, old.title, old.author, old.description,
            COALESCE(old.content_readable, old.content_html), old.ai_summary);
    INSERT INTO entries_fts(rowid, title, author, description, content, ai_summary)
    VALUES (new.id, new.title, new.author, new.description,
            COALESCE(new.content_readable, new.content_html), new.ai_summary);
END;

-- ── Tags (labels, independent of folders) ───────────────────────────────────
CREATE TABLE tags (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    color      TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE entry_tags (
    entry_id INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (entry_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX idx_entry_tags_tag ON entry_tags(tag_id);
CREATE TABLE feed_tags (
    feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (feed_id, tag_id)
) WITHOUT ROWID;

-- ── Lists (curated feed bundles) ────────────────────────────────────────────
CREATE TABLE lists (
    id          INTEGER PRIMARY KEY,
    title       TEXT    NOT NULL,
    description TEXT,
    image       TEXT,
    view_type   INTEGER NOT NULL DEFAULT 0,
    is_public   INTEGER NOT NULL DEFAULT 0,
    slug        TEXT UNIQUE,
    created_at  INTEGER NOT NULL
);
CREATE TABLE list_feeds (
    list_id    INTEGER NOT NULL REFERENCES lists(id) ON DELETE CASCADE,
    feed_id    INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    sort_order REAL    NOT NULL DEFAULT 0,
    PRIMARY KEY (list_id, feed_id)
) WITHOUT ROWID;

-- ── Smart folders (saved searches shown in the tree) ────────────────────────
CREATE TABLE smart_folders (
    id         INTEGER PRIMARY KEY,
    parent_id  INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,
    icon       TEXT,
    query      TEXT    NOT NULL,
    sort_order REAL    NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- ── Actions (automation rules) ──────────────────────────────────────────────
CREATE TABLE actions (
    id              INTEGER PRIMARY KEY,
    name            TEXT    NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 1,
    sort_order      REAL    NOT NULL DEFAULT 0,
    scope_json      TEXT    NOT NULL DEFAULT '{"kind":"all"}',
    conditions_json TEXT    NOT NULL DEFAULT '{"op":"and","items":[]}',
    operations_json TEXT    NOT NULL DEFAULT '[]',
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

-- ── AI ──────────────────────────────────────────────────────────────────────
CREATE TABLE ai_providers (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,
    kind          TEXT    NOT NULL,              -- openai_compatible | anthropic | gemini | ollama
    base_url      TEXT,
    api_key_enc   BLOB,                          -- AES-256-GCM ciphertext
    models_json   TEXT    NOT NULL DEFAULT '{}', -- per-task model choice
    enabled       INTEGER NOT NULL DEFAULT 1,
    usage_json    TEXT    NOT NULL DEFAULT '{}', -- token counters, informational only
    created_at    INTEGER NOT NULL
);
CREATE TABLE ai_shortcuts (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    icon       TEXT,
    prompt     TEXT    NOT NULL,
    target     TEXT    NOT NULL DEFAULT 'entry', -- entry | list
    enabled    INTEGER NOT NULL DEFAULT 1,
    sort_order REAL    NOT NULL DEFAULT 0,
    hotkey     TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE ai_tasks (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,
    prompt        TEXT    NOT NULL,
    schedule_json TEXT    NOT NULL,              -- once | daily | weekly | monthly + time
    scope_json    TEXT    NOT NULL DEFAULT '{"kind":"all"}',
    output        TEXT    NOT NULL DEFAULT 'entry', -- entry | notification
    enabled       INTEGER NOT NULL DEFAULT 1,
    last_run_at   INTEGER,
    next_run_at   INTEGER,
    created_at    INTEGER NOT NULL
);
CREATE TABLE ai_chats (
    id           INTEGER PRIMARY KEY,
    title        TEXT,
    context_json TEXT    NOT NULL DEFAULT '{}',
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE TABLE ai_messages (
    id          INTEGER PRIMARY KEY,
    chat_id     INTEGER NOT NULL REFERENCES ai_chats(id) ON DELETE CASCADE,
    role        TEXT    NOT NULL,                -- system | user | assistant | tool
    content     TEXT    NOT NULL,
    parts_json  TEXT    NOT NULL DEFAULT '[]',
    created_at  INTEGER NOT NULL
);
CREATE INDEX idx_ai_messages_chat ON ai_messages(chat_id, id);
CREATE TABLE ai_cache (
    entry_id   INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL,                 -- summary | translation:<field>
    language   TEXT    NOT NULL,
    content    TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (entry_id, kind, language)
) WITHOUT ROWID;

-- ── Integrations ────────────────────────────────────────────────────────────
CREATE TABLE integrations (
    id          INTEGER PRIMARY KEY,
    kind        TEXT    NOT NULL UNIQUE,         -- obsidian | readwise | instapaper | ...
    enabled     INTEGER NOT NULL DEFAULT 0,
    config_json TEXT    NOT NULL DEFAULT '{}',
    secrets_enc BLOB,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE custom_integrations (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,
    icon          TEXT,
    kind          TEXT    NOT NULL,              -- http | url_scheme
    template_json TEXT    NOT NULL,
    enabled       INTEGER NOT NULL DEFAULT 1,
    hotkey        TEXT,
    created_at    INTEGER NOT NULL
);

-- ── Settings, jobs, notifications ───────────────────────────────────────────
CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT    NOT NULL,
    updated_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE jobs (
    id           INTEGER PRIMARY KEY,
    kind         TEXT    NOT NULL,               -- refresh_feed | ai_summary | action | digest | ...
    payload_json TEXT    NOT NULL DEFAULT '{}',
    status       TEXT    NOT NULL DEFAULT 'queued', -- queued | running | done | failed
    attempts     INTEGER NOT NULL DEFAULT 0,
    run_after    INTEGER NOT NULL,
    last_error   TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX idx_jobs_queue ON jobs(status, run_after);

CREATE TABLE notifications (
    id         INTEGER PRIMARY KEY,
    entry_id   INTEGER REFERENCES entries(id) ON DELETE CASCADE,
    title      TEXT    NOT NULL,
    body       TEXT,
    channel    TEXT    NOT NULL DEFAULT 'app',
    read_at    INTEGER,
    created_at INTEGER NOT NULL
);
