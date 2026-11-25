-- Audio/video playback positions (synced across devices).
CREATE TABLE playback (
    entry_id      INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    position_secs REAL NOT NULL DEFAULT 0,
    duration_secs REAL,
    completed_at  INTEGER,
    updated_at    INTEGER NOT NULL
);

-- Parsed episode transcripts, fetched on demand.
CREATE TABLE transcripts (
    entry_id   INTEGER PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    url        TEXT NOT NULL,
    body_json  TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
