-- Accounts and server administration.
--
--   * API tokens: a third kind of session, made in Settings → Devices for
--     scripts and other readers. Like a device token it is a bearer secret
--     kept only as its SHA-256 and lasts until revoked; it is listed apart
--     from the desktop and mobile apps.
--   * Retention (deleting old read entries) needs no schema: it walks one
--     feed at a time along `entries_feed_time`.
--   * The server's fetch, RSSHub, retention and image-cache settings live in
--     `server_settings` under the key `fetch` (JSON, no table change); the
--     environment gives the defaults.

ALTER TABLE sessions DROP CONSTRAINT sessions_kind_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_kind_check
    CHECK (kind IN ('browser', 'device', 'token'));
