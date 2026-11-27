-- Podcast and video playback per user and entry, so an episode resumes where
-- it stopped on any device.
--
--   * `position_secs` is where playback stopped; `duration_secs` the length
--     the player reported (unknown until the file's metadata loaded).
--   * `completed_at` is set when the episode was played to (almost) the end,
--     and kept from the first time; playing it again from the start clears
--     it. Lists show it as "Played".
--   * No row means "not started": saving position 0 without completing
--     deletes the row.

CREATE TABLE entry_playback (
    user_id       BIGINT           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    entry_id      BIGINT           NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    position_secs DOUBLE PRECISION NOT NULL CHECK (position_secs >= 0),
    duration_secs DOUBLE PRECISION CHECK (duration_secs > 0),
    completed_at  TIMESTAMPTZ,
    updated_at    TIMESTAMPTZ      NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, entry_id)
);
-- The client loads the most recently played episodes.
CREATE INDEX entry_playback_recent ON entry_playback (user_id, updated_at DESC);
-- Deleting an entry (retention) finds its rows.
CREATE INDEX entry_playback_entry ON entry_playback (entry_id);
