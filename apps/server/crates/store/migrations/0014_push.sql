-- Web Push and per-feed notification muting (Phase 6).
--
--   * `vapid_keys` holds the server's one VAPID key pair (RFC 8292), made on
--     first start. NOTE: the private key is stored as plain base64url text:
--     Lumen has no key-encryption mechanism yet (docs/ARCHITECTURE.md,
--     "Still to come"). It is never returned by the API. Operators who don't
--     want it in the database set `VAPID_PRIVATE_KEY`, which wins over this
--     row (and is then never written here).
--   * `push_subscriptions`: one row per browser that turned push on. The
--     endpoint is the browser's address at its push service; `p256dh` and
--     `auth` are its keys (RFC 8291). Each row belongs to the session that
--     created it, so signing out, revoking the session or its expiry stops
--     pushes to that browser. An endpoint is unique: subscribing it again
--     (another account on a shared browser) moves it.
--   * `subscriptions.mute_notifications`: rules' "notify me" stays silent
--     for that feed (no live notification, no push).

CREATE TABLE vapid_keys (
    id          SMALLINT    PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    private_key TEXT        NOT NULL,
    public_key  TEXT        NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE push_subscriptions (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    session_id   BIGINT      NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    endpoint     TEXT        NOT NULL UNIQUE CHECK (char_length(endpoint) <= 1024),
    p256dh       TEXT        NOT NULL CHECK (char_length(p256dh) <= 200),
    auth         TEXT        NOT NULL CHECK (char_length(auth) <= 100),
    -- "Chrome on macOS": shown in the device list.
    name         TEXT        NOT NULL DEFAULT '' CHECK (char_length(name) <= 100),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_sent_at TIMESTAMPTZ,
    -- The last delivery failure, cleared by the next success.
    last_error   TEXT,
    failures     INTEGER     NOT NULL DEFAULT 0
);
CREATE INDEX push_subscriptions_user ON push_subscriptions (user_id);
CREATE INDEX push_subscriptions_session ON push_subscriptions (session_id);

ALTER TABLE subscriptions
    ADD COLUMN mute_notifications BOOLEAN NOT NULL DEFAULT false;
