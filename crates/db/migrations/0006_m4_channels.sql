-- Where rule notifications are delivered (besides the app).
CREATE TABLE notification_channels (
    id           INTEGER PRIMARY KEY,
    kind         TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1,
    config_json  TEXT    NOT NULL DEFAULT '{}',
    secret_enc   BLOB,
    last_sent_at INTEGER,
    last_error   TEXT,
    created_at   INTEGER NOT NULL
);

-- Server-wide encrypted secrets (e.g. the VAPID key pair for Web Push).
CREATE TABLE secrets (
    key        TEXT PRIMARY KEY,
    value_enc  BLOB    NOT NULL,
    updated_at INTEGER NOT NULL
) WITHOUT ROWID;
