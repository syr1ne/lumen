-- Milestone 5: highlights and MCP OAuth.

-- A highlighted passage of an entry, with an optional note. `prefix` and
-- `suffix` (a few characters around the passage) find it again when the
-- same words appear more than once.
CREATE TABLE highlights (
    id         INTEGER PRIMARY KEY,
    entry_id   INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    text       TEXT    NOT NULL,
    prefix     TEXT    NOT NULL DEFAULT '',
    suffix     TEXT    NOT NULL DEFAULT '',
    note       TEXT    NOT NULL DEFAULT '',
    color      TEXT    NOT NULL DEFAULT 'yellow',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX highlights_entry ON highlights(entry_id, id);

-- MCP servers that sign in with OAuth: the authorization server's endpoints
-- and the registered client id (plain), and the tokens (encrypted).
ALTER TABLE mcp_servers ADD COLUMN oauth_json TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_token_enc BLOB;
