-- Milestone 5: AI.

-- Placeholders from the first schema, never written by any release; replaced
-- by the tables below.
DROP TABLE IF EXISTS ai_cache;
DROP TABLE IF EXISTS ai_messages;
DROP TABLE IF EXISTS ai_chats;
DROP TABLE IF EXISTS ai_tasks;
DROP TABLE IF EXISTS ai_shortcuts;
DROP TABLE IF EXISTS ai_providers;

-- Model providers. Keys are encrypted (see lumen_core::secrets).
CREATE TABLE ai_providers (
    id           INTEGER PRIMARY KEY,
    kind         TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    base_url     TEXT,
    headers_json TEXT    NOT NULL DEFAULT '[]',
    key_enc      BLOB,
    last_error   TEXT,
    created_at   INTEGER NOT NULL
);

-- Cached summaries and translations, per language. `content_hash` ties a
-- cached result to the text it was made from, so edited entries are redone.
CREATE TABLE ai_summaries (
    entry_id     INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    language     TEXT    NOT NULL,
    content_hash TEXT    NOT NULL,
    html         TEXT    NOT NULL,
    model        TEXT    NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (entry_id, language)
) WITHOUT ROWID;

CREATE TABLE ai_translations (
    entry_id     INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    language     TEXT    NOT NULL,
    fields       TEXT    NOT NULL,
    content_hash TEXT    NOT NULL,
    title        TEXT,
    description  TEXT,
    content      TEXT,
    bilingual    TEXT,
    same_language INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (entry_id, language, fields)
) WITHOUT ROWID;

CREATE TABLE chat_sessions (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL DEFAULT '',
    kind       TEXT    NOT NULL DEFAULT 'chat',
    task_id    INTEGER,
    unread     INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX chat_sessions_updated ON chat_sessions(updated_at DESC);

CREATE TABLE chat_messages (
    id           INTEGER PRIMARY KEY,
    session_id   INTEGER NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
    role         TEXT    NOT NULL,
    parts_json   TEXT    NOT NULL DEFAULT '[]',
    context_json TEXT    NOT NULL DEFAULT '{}',
    status       TEXT    NOT NULL DEFAULT 'done',
    error        TEXT,
    model        TEXT,
    provider     TEXT,
    usage_json   TEXT,
    duration_ms  INTEGER,
    -- Provider-native content blocks (Anthropic thinking blocks etc.), replayed
    -- unchanged when the same model continues the conversation.
    raw_json     TEXT,
    created_at   INTEGER NOT NULL
);
CREATE INDEX chat_messages_session ON chat_messages(session_id, id);

-- Files attached to chat messages.
CREATE TABLE chat_files (
    id         TEXT PRIMARY KEY,
    name       TEXT    NOT NULL,
    mime       TEXT    NOT NULL,
    size       INTEGER NOT NULL,
    data       BLOB    NOT NULL,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;

-- Remote MCP servers whose tools chat can use. Header values are encrypted.
CREATE TABLE mcp_servers (
    id             INTEGER PRIMARY KEY,
    name           TEXT    NOT NULL,
    transport      TEXT    NOT NULL DEFAULT 'streamable-http',
    url            TEXT    NOT NULL,
    enabled        INTEGER NOT NULL DEFAULT 1,
    header_names   TEXT    NOT NULL DEFAULT '[]',
    headers_enc    BLOB,
    tools_json     TEXT    NOT NULL DEFAULT '[]',
    resource_count INTEGER NOT NULL DEFAULT 0,
    prompt_count   INTEGER NOT NULL DEFAULT 0,
    last_error     TEXT,
    last_used_at   INTEGER,
    connected_at   INTEGER,
    created_at     INTEGER NOT NULL
);

-- Scheduled AI tasks; their reports go to a chat session.
CREATE TABLE ai_tasks (
    id               INTEGER PRIMARY KEY,
    name             TEXT    NOT NULL,
    prompt           TEXT    NOT NULL,
    schedule_json    TEXT    NOT NULL,
    tz_offset_min    INTEGER NOT NULL DEFAULT 0,
    status           TEXT    NOT NULL DEFAULT 'scheduled',
    channel_ids_json TEXT    NOT NULL DEFAULT '[]',
    next_run_at      INTEGER,
    last_run_at      INTEGER,
    last_error       TEXT,
    session_id       INTEGER REFERENCES chat_sessions(id) ON DELETE SET NULL,
    created_at       INTEGER NOT NULL
);

-- Entry embeddings for semantic search (little-endian f32 vectors).
CREATE TABLE entry_embeddings (
    entry_id   INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    model      TEXT    NOT NULL,
    dim        INTEGER NOT NULL,
    vector     BLOB    NOT NULL,
    created_at INTEGER NOT NULL
);

-- Token use per request, for the usage view.
CREATE TABLE ai_usage (
    id            INTEGER PRIMARY KEY,
    at            INTEGER NOT NULL,
    provider      TEXT    NOT NULL,
    model         TEXT    NOT NULL,
    task          TEXT    NOT NULL,
    input_tokens  INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX ai_usage_at ON ai_usage(at);
