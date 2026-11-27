-- History: the entries a user has read, most recently read first
-- (`GET /api/v1/entries?history=true`). The keyset cursor is
-- `(read_at, entry_id)`, so the index serves both the order and the pages.
CREATE INDEX entry_states_history ON entry_states (user_id, read_at DESC, entry_id DESC)
    WHERE read_at IS NOT NULL;
