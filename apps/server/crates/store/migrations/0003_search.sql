-- Full-text search over entries.
--
-- Two mechanisms, because no single one serves every language well:
--
--   * `search_vector`: a stored tsvector with the `simple` configuration (no
--     stemming, no stop words, so it behaves the same for every language).
--     Weights: title A, author and summary B, the text of `content_html` C.
--     The weights don't order results (search keeps timeline order so the
--     keyset cursor works); they are there for a ranked mode later.
--     Tags and entities are stripped from the HTML, and every part is capped
--     so a huge post can't bloat the index or exceed tsvector's 1 MB limit
--     (which would make the INSERT fail and the feed stop updating).
--
--   * Trigram indexes (`pg_trgm`) on title and summary. Chinese and Japanese
--     don't separate words with spaces, so the `simple` parser sees a whole
--     run of CJK text as one token and a word inside it can't be found. For
--     queries containing CJK the store also matches `ILIKE '%term%'` on title
--     and summary, which these indexes serve.
--
-- Trade-offs:
--   * The substring fallback covers title and summary only, not the body:
--     a trigram index over whole articles would be several times the size of
--     the text. CJK words in the body are found only when punctuation or
--     spaces happen to separate them.
--   * pg_trgm needs three characters to form a trigram; most Chinese words
--     are two characters, so such a search can't narrow by the index and
--     rechecks every title and summary (correct, just slower on very large
--     libraries). A CJK-aware parser (zhparser, pgroonga) would fix both,
--     but isn't in the stock PostgreSQL image.
--   * No prefix matching: user input goes through `websearch_to_tsquery`,
--     which has no prefix operator, so "rus" doesn't find "rust".

CREATE EXTENSION IF NOT EXISTS pg_trgm;

ALTER TABLE entries ADD COLUMN search_vector tsvector GENERATED ALWAYS AS (
    setweight(to_tsvector('simple', left(coalesce(title, ''), 1000)), 'A')
    || setweight(to_tsvector('simple', left(coalesce(author, ''), 500)), 'B')
    || setweight(to_tsvector('simple', left(coalesce(summary, ''), 20000)), 'B')
    || setweight(to_tsvector('simple', left(
        regexp_replace(
            regexp_replace(left(coalesce(content_html, ''), 200000), '<[^>]*>', ' ', 'g'),
            '&#?[A-Za-z0-9]+;', ' ', 'g'),
        100000)), 'C')
) STORED;

CREATE INDEX entries_search ON entries USING gin (search_vector);
CREATE INDEX entries_title_trgm ON entries USING gin (title gin_trgm_ops);
CREATE INDEX entries_summary_trgm ON entries USING gin (summary gin_trgm_ops);
