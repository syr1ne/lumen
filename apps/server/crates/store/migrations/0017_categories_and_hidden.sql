-- Categories, per-category folders and hidden feeds (ADR 0018, owner
-- decision 2026-11-27).
--
--   * Every folder belongs to exactly one category (the six views:
--     0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications)
--     and holds only feeds of that category. Subfolders have their parent's
--     category. `folders.category` replaces `folders.default_view`.
--   * Existing folders: a whole top-level folder tree gets the category most
--     of the feeds anywhere inside it have (a tie: Articles); an empty tree
--     takes its default view, else Articles. A feed of another category moves to a copy of its
--     folder (same name, same place, same settings) in its own category,
--     made once per category and reused.
--   * "Hide from All" is replaced by hidden feeds and folders: `hidden`
--     (true where `hide_from_all` was true). A hidden folder hides its
--     subfolders and every feed inside. The server leaves hidden feeds out
--     of every answer unless the session unlocked them
--     (`sessions.hidden_until`, a sliding ten-minute idle window), with the
--     account password or a separate one (`users.hidden_password_hash`).

ALTER TABLE folders
    ADD COLUMN category SMALLINT,
    ADD COLUMN hidden BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE subscriptions
    ADD COLUMN hidden BOOLEAN NOT NULL DEFAULT false;

UPDATE folders SET hidden = true WHERE hide_from_all;
UPDATE subscriptions SET hidden = true WHERE hide_from_all;

-- One category per top-level folder tree: the one most of its feeds have;
-- a tie goes to Articles; no feeds: the folder's default view, else
-- Articles.
DO $$
DECLARE
    root RECORD;
    c RECORD;
    best SMALLINT;
    best_n BIGINT;
    tied BOOLEAN;
BEGIN
    FOR root IN SELECT id, default_view FROM folders WHERE parent_id IS NULL LOOP
        best := NULL;
        best_n := 0;
        tied := false;
        FOR c IN
            WITH RECURSIVE tree (id) AS (
                SELECT root.id
                UNION ALL
                SELECT f.id FROM folders f JOIN tree ON f.parent_id = tree.id)
            SELECT s.view_type AS v, count(*) AS n
            FROM subscriptions s WHERE s.folder_id IN (SELECT id FROM tree)
            GROUP BY s.view_type
        LOOP
            IF c.n > best_n THEN
                best := c.v;
                best_n := c.n;
                tied := false;
            ELSIF c.n = best_n THEN
                tied := true;
            END IF;
        END LOOP;
        IF best IS NULL THEN
            best := COALESCE(root.default_view, 0);
        ELSIF tied THEN
            best := 0;
        END IF;
        WITH RECURSIVE tree (id) AS (
            SELECT root.id
            UNION ALL
            SELECT f.id FROM folders f JOIN tree ON f.parent_id = tree.id)
        UPDATE folders SET category = best WHERE id IN (SELECT id FROM tree);
    END LOOP;
END $$;

-- The copy of folder `fid` in category `cat`: the folder itself when it
-- has that category, else a folder with the same name and settings in the
-- copy of its parent (made when missing).
CREATE FUNCTION lumen_folder_in_category(fid BIGINT, cat SMALLINT) RETURNS BIGINT
LANGUAGE plpgsql AS $$
DECLARE
    src folders%ROWTYPE;
    parent BIGINT;
    found BIGINT;
BEGIN
    SELECT * INTO src FROM folders WHERE id = fid;
    IF src.category = cat THEN
        RETURN fid;
    END IF;
    IF src.parent_id IS NOT NULL THEN
        parent := lumen_folder_in_category(src.parent_id, cat);
    END IF;
    SELECT id INTO found FROM folders
    WHERE user_id = src.user_id AND parent_id IS NOT DISTINCT FROM parent
      AND name = src.name AND category = cat
    ORDER BY id LIMIT 1;
    IF found IS NOT NULL THEN
        RETURN found;
    END IF;
    INSERT INTO folders (user_id, parent_id, name, sort_order, created_at, icon, color,
                         refresh_interval_secs, full_text, entry_order, pictures_layout,
                         hidden, category)
    VALUES (src.user_id, parent, src.name, src.sort_order, src.created_at, src.icon, src.color,
            src.refresh_interval_secs, src.full_text, src.entry_order, src.pictures_layout,
            src.hidden, cat)
    RETURNING id INTO found;
    RETURN found;
END $$;

-- Split mixed folders: each feed whose category differs from its folder's
-- moves to the folder's copy in its own category.
DO $$
DECLARE
    sub RECORD;
BEGIN
    FOR sub IN SELECT s.id, s.folder_id, s.view_type
               FROM subscriptions s JOIN folders f ON f.id = s.folder_id
               WHERE f.category <> s.view_type ORDER BY s.id LOOP
        UPDATE subscriptions SET folder_id = lumen_folder_in_category(sub.folder_id, sub.view_type)
        WHERE id = sub.id;
    END LOOP;
END $$;

DROP FUNCTION lumen_folder_in_category(BIGINT, SMALLINT);

ALTER TABLE folders
    ALTER COLUMN category SET NOT NULL,
    ALTER COLUMN category SET DEFAULT 0,
    ADD CONSTRAINT folders_category_check CHECK (category BETWEEN 0 AND 5);

-- `folder_inherited` hands down only the refresh interval and full text now.
DROP FUNCTION folder_inherited(BIGINT);
ALTER TABLE folders DROP COLUMN default_view, DROP COLUMN hide_from_all;
ALTER TABLE subscriptions DROP COLUMN hide_from_all;

CREATE FUNCTION folder_inherited(fid BIGINT)
RETURNS TABLE (
    refresh_interval_secs INTEGER,
    full_text             BOOLEAN
)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH RECURSIVE up (id, parent_id, depth) AS (
        SELECT id, parent_id, 0 FROM folders WHERE id = fid
        UNION ALL
        SELECT f.id, f.parent_id, up.depth + 1
        FROM folders f JOIN up ON f.id = up.parent_id
        WHERE up.depth < 65)
    SELECT
        (SELECT f.refresh_interval_secs FROM up JOIN folders f ON f.id = up.id
         WHERE f.refresh_interval_secs IS NOT NULL ORDER BY up.depth LIMIT 1),
        (SELECT f.full_text FROM up JOIN folders f ON f.id = up.id
         WHERE f.full_text IS NOT NULL ORDER BY up.depth LIMIT 1)
$$;

CREATE INDEX folders_hidden ON folders (user_id) WHERE hidden;
CREATE INDEX subscriptions_hidden ON subscriptions (user_id) WHERE hidden;

-- A user's hidden folders: those marked hidden and everything inside them.
CREATE FUNCTION hidden_folders(uid BIGINT)
RETURNS TABLE (id BIGINT)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH RECURSIVE h (id) AS (
        SELECT f.id FROM folders f WHERE f.user_id = uid AND f.hidden
        UNION
        SELECT c.id FROM folders c JOIN h ON c.parent_id = h.id)
    SELECT id FROM h
$$;

-- The feeds a user hid: subscriptions marked hidden or inside a hidden
-- folder.
CREATE FUNCTION hidden_feeds(uid BIGINT)
RETURNS TABLE (feed_id BIGINT)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT s.feed_id FROM subscriptions s
    WHERE s.user_id = uid
      AND (s.hidden OR s.folder_id IN (SELECT id FROM hidden_folders(uid)))
$$;

-- The category invariant, checked when the transaction commits (so a
-- folder's category and its feeds can change together). The rows are read
-- again: a row changed twice in one transaction is checked as it ends up.
CREATE FUNCTION check_subscription_category() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM subscriptions s JOIN folders f ON f.id = s.folder_id
               WHERE s.id = NEW.id AND f.category <> s.view_type) THEN
        RAISE EXCEPTION 'a folder holds only feeds of its own category'
            USING ERRCODE = 'LU001';
    END IF;
    RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER subscriptions_category
    AFTER INSERT OR UPDATE OF folder_id, view_type ON subscriptions
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_subscription_category();

CREATE FUNCTION check_folder_category() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM folders c JOIN folders p ON p.id = c.parent_id
               WHERE (c.id = NEW.id OR c.parent_id = NEW.id) AND c.category <> p.category) THEN
        RAISE EXCEPTION 'a subfolder has the category of the folder it is in'
            USING ERRCODE = 'LU001';
    END IF;
    IF EXISTS (SELECT 1 FROM subscriptions s JOIN folders f ON f.id = s.folder_id
               WHERE f.id = NEW.id AND f.category <> s.view_type) THEN
        RAISE EXCEPTION 'a folder holds only feeds of its own category'
            USING ERRCODE = 'LU001';
    END IF;
    RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER folders_category
    AFTER INSERT OR UPDATE OF parent_id, category ON folders
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_folder_category();

-- Unlocked hidden feeds: until when, per session (NULL or past: locked).
ALTER TABLE sessions ADD COLUMN hidden_until TIMESTAMPTZ;

-- A separate password for hidden feeds (Argon2id, like the account's);
-- NULL: the account password unlocks them.
ALTER TABLE users ADD COLUMN hidden_password_hash TEXT;
