-- Lumen server schema, Phase 1: accounts, sessions and device tokens, shared
-- feeds, per-user subscriptions and folders, entries, per-user entry state,
-- settings and the background job queue.
--
-- Conventions:
--   * ids are BIGINT identities; timestamps are TIMESTAMPTZ (UTC).
--   * A feed URL is stored and fetched once for every user who follows it
--     (`feeds`); what a user sees of it lives in `subscriptions`.
--   * Entries belong to a feed and are shared; read / starred / read-later
--     state is per user (`entry_states`). No row means unread, not starred.
--   * Only lumen-store contains SQL.

-- ── Accounts ────────────────────────────────────────────────────────────────
CREATE TABLE users (
    id            BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email         TEXT        NOT NULL,
    name          TEXT        NOT NULL DEFAULT '',
    password_hash TEXT        NOT NULL,
    is_admin      BOOLEAN     NOT NULL DEFAULT false,
    disabled      BOOLEAN     NOT NULL DEFAULT false,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_login_at TIMESTAMPTZ
);
-- Emails compare case-insensitively.
CREATE UNIQUE INDEX users_email_key ON users (lower(email));

-- Browser sessions (cookie) and per-device bearer tokens. Only the SHA-256 of
-- the secret is stored.
CREATE TABLE sessions (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash   BYTEA       NOT NULL UNIQUE,
    kind         TEXT        NOT NULL CHECK (kind IN ('browser', 'device')),
    name         TEXT        NOT NULL DEFAULT '',
    user_agent   TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Browser sessions end after this long unused; device tokens have none
    -- and last until revoked.
    idle_timeout_secs INTEGER,
    expires_at   TIMESTAMPTZ
);
CREATE INDEX sessions_user ON sessions (user_id);

-- Invite codes for invite-only registration. Only the SHA-256 is stored.
CREATE TABLE invites (
    id         BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    code_hash  BYTEA       NOT NULL UNIQUE,
    note       TEXT        NOT NULL DEFAULT '',
    created_by BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ,
    used_by    BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    used_at    TIMESTAMPTZ
);

-- ── Settings ────────────────────────────────────────────────────────────────
-- Server-wide settings an admin changes at runtime (registration mode, feed cap).
CREATE TABLE server_settings (
    key        TEXT        PRIMARY KEY,
    value      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE user_settings (
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key        TEXT        NOT NULL,
    value      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key)
);

-- ── Feeds (shared) ──────────────────────────────────────────────────────────
CREATE TABLE feeds (
    id              BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    url             TEXT        NOT NULL UNIQUE,  -- http(s) or rsshub://
    site_url        TEXT,
    title           TEXT,
    description     TEXT,
    image           TEXT,
    language        TEXT,
    etag            TEXT,
    last_modified   TEXT,
    ttl_minutes     INTEGER,                      -- from the feed itself
    next_check_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_checked_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    error_count     INTEGER     NOT NULL DEFAULT 0,
    error_since     TIMESTAMPTZ,
    last_error      TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX feeds_next_check ON feeds (next_check_at);

-- ── Folders (per user, unlimited nesting) ───────────────────────────────────
CREATE TABLE folders (
    id         BIGINT           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    parent_id  BIGINT           REFERENCES folders (id) ON DELETE CASCADE,
    name       TEXT             NOT NULL,
    sort_order DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ      NOT NULL DEFAULT now(),
    CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX folders_user ON folders (user_id, parent_id, sort_order);

-- ── Subscriptions (a user following a feed) ─────────────────────────────────
-- view_type: 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications
CREATE TABLE subscriptions (
    id           BIGINT           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id      BIGINT           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    feed_id      BIGINT           NOT NULL REFERENCES feeds (id) ON DELETE CASCADE,
    folder_id    BIGINT           REFERENCES folders (id) ON DELETE SET NULL,
    custom_title TEXT,
    view_type    SMALLINT         NOT NULL DEFAULT 0 CHECK (view_type BETWEEN 0 AND 5),
    sort_order   DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at   TIMESTAMPTZ      NOT NULL DEFAULT now(),
    UNIQUE (user_id, feed_id)
);
CREATE INDEX subscriptions_feed ON subscriptions (feed_id);
CREATE INDEX subscriptions_folder ON subscriptions (folder_id);

-- ── Entries (shared, one row per item in a feed) ────────────────────────────
CREATE TABLE entries (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    feed_id      BIGINT      NOT NULL REFERENCES feeds (id) ON DELETE CASCADE,
    guid         TEXT        NOT NULL,
    dedupe_hash  TEXT        NOT NULL,  -- fallback when a feed rewrites guids
    url          TEXT,
    title        TEXT,
    author       TEXT,
    summary      TEXT,                  -- plain text
    content_html TEXT,                  -- sanitised before storage
    published_at TIMESTAMPTZ,
    inserted_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Timeline order: published time, but never in the future and never
    -- missing (falls back to when it was first seen).
    sort_at      TIMESTAMPTZ NOT NULL,
    media        JSONB       NOT NULL DEFAULT '[]',
    attachments  JSONB       NOT NULL DEFAULT '[]',
    categories   TEXT[]      NOT NULL DEFAULT '{}',
    UNIQUE (feed_id, guid)
);
CREATE INDEX entries_feed_hash ON entries (feed_id, dedupe_hash);
CREATE INDEX entries_feed_time ON entries (feed_id, sort_at DESC, id DESC);

-- ── Per-user entry state ────────────────────────────────────────────────────
CREATE TABLE entry_states (
    user_id       BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    entry_id      BIGINT      NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    read_at       TIMESTAMPTZ,
    starred_at    TIMESTAMPTZ,
    read_later_at TIMESTAMPTZ,
    PRIMARY KEY (user_id, entry_id)
);
CREATE INDEX entry_states_entry ON entry_states (entry_id);
CREATE INDEX entry_states_starred ON entry_states (user_id, starred_at DESC)
    WHERE starred_at IS NOT NULL;
CREATE INDEX entry_states_read_later ON entry_states (user_id, read_later_at DESC)
    WHERE read_later_at IS NOT NULL;

-- ── Background jobs ─────────────────────────────────────────────────────────
-- Claimed with FOR UPDATE SKIP LOCKED so several server replicas can share the
-- queue. A job whose worker died is reclaimed after its lock goes stale.
CREATE TABLE jobs (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind         TEXT        NOT NULL,
    payload      JSONB       NOT NULL DEFAULT '{}',
    dedupe_key   TEXT        UNIQUE,   -- at most one pending job per key
    run_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    attempts     INTEGER     NOT NULL DEFAULT 0,
    max_attempts INTEGER     NOT NULL DEFAULT 5,
    locked_at    TIMESTAMPTZ,
    locked_by    TEXT,
    last_error   TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX jobs_due ON jobs (run_at);
