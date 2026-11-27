-- Library settings: how each subscription is refreshed and shown, and what a
-- folder passes down to everything inside it.
--
--   * Subscription settings are the user's; the feed row stays shared. The
--     refresh scheduler combines every subscriber's wishes (see
--     `feed_refresh_override` in lumen-store): a feed is fetched while at
--     least one subscription to it is not paused, and as often as the most
--     eager of them asks.
--   * NULL means "as the folder says" for the inheritable settings
--     (interval, full text, hide from All); folders inherit from their
--     parents the same way, through `folder_inherited`.

ALTER TABLE subscriptions
    -- Seconds between checks; NULL: the folder's, else automatic.
    ADD COLUMN refresh_interval_secs INTEGER
        CHECK (refresh_interval_secs BETWEEN 60 AND 604800),
    ADD COLUMN paused        BOOLEAN NOT NULL DEFAULT false,
    -- Fetch the article from the website for new entries.
    ADD COLUMN full_text     BOOLEAN,
    -- Leave this feed out of the All timelines (it still shows when opened).
    ADD COLUMN hide_from_all BOOLEAN;

ALTER TABLE folders
    ADD COLUMN icon TEXT CHECK (char_length(icon) BETWEEN 1 AND 16),
    ADD COLUMN color TEXT
        CHECK (color IN ('red', 'orange', 'yellow', 'green', 'teal', 'blue', 'purple', 'grey')),
    -- The view new subscriptions in this folder get (sub-folders inherit).
    ADD COLUMN default_view SMALLINT CHECK (default_view BETWEEN 0 AND 5),
    ADD COLUMN refresh_interval_secs INTEGER
        CHECK (refresh_interval_secs BETWEEN 60 AND 604800),
    ADD COLUMN full_text     BOOLEAN,
    ADD COLUMN hide_from_all BOOLEAN;

-- The settings a folder hands down: for each one, the value of the nearest
-- folder (itself first, then its parents) that sets it. One row, all NULL
-- for a NULL or unknown folder. Nesting is capped at 64 levels by the store.
CREATE FUNCTION folder_inherited(fid BIGINT)
RETURNS TABLE (
    refresh_interval_secs INTEGER,
    full_text             BOOLEAN,
    hide_from_all         BOOLEAN,
    default_view          SMALLINT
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
         WHERE f.full_text IS NOT NULL ORDER BY up.depth LIMIT 1),
        (SELECT f.hide_from_all FROM up JOIN folders f ON f.id = up.id
         WHERE f.hide_from_all IS NOT NULL ORDER BY up.depth LIMIT 1),
        (SELECT f.default_view FROM up JOIN folders f ON f.id = up.id
         WHERE f.default_view IS NOT NULL ORDER BY up.depth LIMIT 1)
$$;
