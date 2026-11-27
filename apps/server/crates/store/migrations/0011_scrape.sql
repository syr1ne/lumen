-- Page to feed (ADR 0016): a web page without a feed, turned into entries
-- with CSS selectors. Its feed row is shared like any other; the URL is
-- `scrape://<hash of the page address and the selectors>`, so people who
-- scrape the same page the same way share one feed, and different selectors
-- make different feeds. The configuration never changes for a feed row.
CREATE TABLE feed_scrapes (
    feed_id    BIGINT      PRIMARY KEY REFERENCES feeds (id) ON DELETE CASCADE,
    page_url   TEXT        NOT NULL,   -- http(s); fetched through the SSRF guard
    config     JSONB       NOT NULL,   -- lumen_core::scrape::ScrapeConfig
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
