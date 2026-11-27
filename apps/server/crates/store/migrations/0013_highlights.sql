-- Highlights: passages a user marked in an entry, each with a colour and an
-- optional note.
--
--   * Anchoring: `quote` is the passage, `prefix` / `suffix` up to 64
--     characters of text around it, and `start_offset` / `end_offset` where it
--     sits in the article's text (whitespace collapsed, UTF-16 units, as the
--     web client counts). `body` says which text it was made on: the feed's
--     (`feed`) or the full text fetched from the website (`full`). Clients
--     find the passage again from these when the text changes slightly.
--   * Entries are shared per feed: the foreign key to `entries` keeps a
--     highlighted entry out of retention (any reference protects a row), and
--     a highlight keeps its entry visible to its owner after unsubscribing,
--     as starring does.

CREATE TABLE highlights (
    id           BIGINT      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    entry_id     BIGINT      NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    body         TEXT        NOT NULL DEFAULT 'feed' CHECK (body IN ('feed', 'full')),
    quote        TEXT        NOT NULL CHECK (char_length(quote) BETWEEN 1 AND 5000),
    prefix       TEXT        NOT NULL DEFAULT '' CHECK (char_length(prefix) <= 64),
    suffix       TEXT        NOT NULL DEFAULT '' CHECK (char_length(suffix) <= 64),
    start_offset INTEGER     NOT NULL CHECK (start_offset >= 0),
    end_offset   INTEGER     NOT NULL CHECK (end_offset > start_offset),
    color        TEXT        NOT NULL DEFAULT 'yellow'
                             CHECK (color IN ('yellow', 'green', 'blue', 'pink', 'purple')),
    note         TEXT        NOT NULL DEFAULT '' CHECK (char_length(note) <= 10000),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
-- One entry's highlights, in reading order.
CREATE INDEX highlights_user_entry ON highlights (user_id, entry_id, start_offset);
-- Everything a user highlighted, newest first (the Highlights view pages by id).
CREATE INDEX highlights_user_recent ON highlights (user_id, id DESC);
-- Retention and feed clean-up ask whether an entry has any.
CREATE INDEX highlights_entry ON highlights (entry_id);
