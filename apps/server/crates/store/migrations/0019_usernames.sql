-- Accounts sign in with a username instead of an email (the server never
-- sends mail). A username is 3 to 32 of a-z, 0-9, '.', '_' and '-',
-- compared case-insensitively and shown as typed.
--
-- Existing accounts get the part of their email before '@', with anything
-- outside that alphabet left out, cut to 32 characters ("ab" becomes
-- "ab_user", nothing left becomes "user"). When two would collide, the newer account
-- gets the lowest free number appended: ana, ana2, ana3...
--
-- Known devices: a browser or app that has signed in to an account before
-- holds a random key (cookie or app keychain); only its SHA-256 is kept
-- here. A sign-in that shows one isn't stopped by the per-account lock that
-- failed guesses from elsewhere set, so strangers can't lock the owner out.

DROP INDEX users_email_key;
ALTER TABLE users RENAME COLUMN email TO username;

DO $$
DECLARE
    r       RECORD;
    base    TEXT;
    pick    TEXT;
    n       INT;
BEGIN
    CREATE TEMP TABLE taken (name TEXT PRIMARY KEY) ON COMMIT DROP;
    FOR r IN SELECT id, username FROM users ORDER BY id LOOP
        base := regexp_replace(split_part(r.username, '@', 1), '[^A-Za-z0-9._-]', '', 'g');
        IF base = '' THEN
            base := 'user';
        ELSIF length(base) < 3 THEN
            base := base || '_user';
        END IF;
        base := left(base, 32);
        pick := base;
        n := 1;
        WHILE EXISTS (SELECT 1 FROM taken WHERE name = lower(pick)) LOOP
            n := n + 1;
            pick := left(base, 32 - length(n::TEXT)) || n::TEXT;
        END LOOP;
        INSERT INTO taken VALUES (lower(pick));
        UPDATE users SET username = pick WHERE id = r.id;
    END LOOP;
END $$;

ALTER TABLE users
    ADD CONSTRAINT users_username_format CHECK (username ~ '^[A-Za-z0-9._-]{3,32}$');
CREATE UNIQUE INDEX users_username_key ON users (lower(username));

CREATE TABLE known_devices (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key_hash     BYTEA       NOT NULL UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX known_devices_user ON known_devices (user_id, last_used_at);
