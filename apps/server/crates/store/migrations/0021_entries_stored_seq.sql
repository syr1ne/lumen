-- "Mark all as read" must cover what the list showed, not what arrived
-- since (lu-82n). The time an entry was stored can't tell: `inserted_at` is
-- when its refresh transaction began, and a refresh that commits after a
-- list loaded may have begun before. Entry ids can't either: they are
-- taken as rows are inserted, not in the order transactions commit.
--
-- So a refresh that stores entries takes the next number from `entry_seq`
-- as its last step and stamps them with it (`stored_seq`). The row lock
-- that takes is held until commit, so the numbers follow commit order: a
-- list that reads `entry_seq.last` in the same snapshot as its entries
-- shows exactly the entries stamped up to that number. Entries stored
-- before this migration have none (NULL) and count as stored before any
-- list.
ALTER TABLE entries ADD COLUMN stored_seq BIGINT;

CREATE TABLE entry_seq (
    id   SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    last BIGINT   NOT NULL
);
INSERT INTO entry_seq (id, last) VALUES (1, 0);
