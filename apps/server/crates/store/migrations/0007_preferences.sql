-- Account-synced UI preferences: one JSON document per user.
--
--   * `prefs` is a flat object of preference name → JSON value. The API
--     bounds it (key names, key count, size); the store only moves JSON.
--   * `version` starts at 1 on the first save and goes up by one on each
--     save that changes something. Clients send the version they loaded and
--     the save fails as stale if another device saved in between, so two
--     devices never overwrite each other silently.
--   * Preferences that belong to one device (theme override, phone layout
--     side, custom CSS, pane sizes) never reach this table.

CREATE TABLE user_preferences (
    user_id    BIGINT      PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    prefs      JSONB       NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(prefs) = 'object'),
    version    BIGINT      NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
