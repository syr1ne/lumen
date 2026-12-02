-- Retention tombstones. Retention keeps each feed's newest 200 entries, but
-- a feed can list more (a podcast with every episode, an archive): an older
-- read entry it deletes would come back as new on the next full fetch,
-- unread, firing notification rules and inflating counts. Retention now
-- leaves a tombstone for each entry it deletes, and storing a feed's items
-- skips a guid or dedupe hash that has one (lumen-store::retention).
--
-- A tombstone stays while the feed still lists its item: `seen_at` is when a
-- full fetch last listed it (refreshed at most daily), and one goes once the
-- feed's full fetches haven't listed it for 30 days. A feed that is paused,
-- failing or answering 304 keeps its tombstones; deleting the feed deletes
-- them.
--
-- Nothing to move: entries deleted before this have no tombstone.
CREATE TABLE entry_tombstones (
    feed_id     BIGINT      NOT NULL REFERENCES feeds (id) ON DELETE CASCADE,
    guid        TEXT        NOT NULL,
    dedupe_hash TEXT        NOT NULL,
    retired_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    seen_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (feed_id, guid)
);
CREATE INDEX entry_tombstones_hash ON entry_tombstones (feed_id, dedupe_hash);
CREATE INDEX entry_tombstones_seen ON entry_tombstones (feed_id, seen_at);
