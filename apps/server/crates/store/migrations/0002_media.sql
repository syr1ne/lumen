-- Phase 4: what the media views need per entry, and full text.
--   * author_url / author_avatar / language: the Social view shows who
--     posted, with their picture.
--   * extra_links: alternate links a feed gives (comments, enclosures that
--     aren't media), as parsed by lumen-core.
--   * content_full: the article body extracted from the original page
--     ("full text"), sanitised; shared like the rest of the entry, so one
--     extraction serves every reader.
ALTER TABLE entries
    ADD COLUMN author_url      TEXT,
    ADD COLUMN author_avatar   TEXT,
    ADD COLUMN language        TEXT,
    ADD COLUMN extra_links     JSONB NOT NULL DEFAULT '[]',
    ADD COLUMN content_full    TEXT,
    ADD COLUMN content_full_at TIMESTAMPTZ;
