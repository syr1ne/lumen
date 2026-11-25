# ADR 0003: Soft unsubscribe, background jobs, and following feed moves

- Status: accepted
- Date: 2026-11-25

## Soft unsubscribe

Folo keeps starred entries when you unsubscribe. A plain `DELETE` with `ON DELETE CASCADE` would lose them. So:

- Unsubscribing deletes the feed's entries that are not starred or saved for later.
- If any saved entries remain, the feed row stays with `unsubscribed_at` set, so those entries still show their source title. Otherwise the row is deleted.
- Unsubscribed feeds are excluded from the tree, unread counts, the "All"/"Unread" timelines and the scheduler. Starred, read-later and history views still show their entries.
- Subscribing to the same URL again revives the row, with its saved entries intact.
- An hourly cleanup removes entries of unsubscribed feeds that are no longer saved, then feeds with nothing left.

"Delete folder and its feeds" uses the same path.

## Persistent job queue

The brief asks for a persistent job table, and later milestones need one (AI summaries, actions, digests). Its shape:

- Jobs live in `jobs`.
- A worker claims due jobs atomically (`UPDATE … RETURNING`) and runs up to 8 at once.
- Finished jobs are deleted.
- Failures retry with exponential backoff (30 s × 4ⁿ) and are marked `failed` after 5 attempts.
- A partial unique index on `(kind, dedupe_key)` prevents duplicates while a job is queued or running.
- Jobs left `running` by a crash are re-queued on startup.

The first job kind is `probe_media`:

- It reads image headers for width/height, and decodes the first image of each entry (downscaled to 32 px) for a 4×3 blurhash.
- Results are memoised per URL, and parallel jobs for the same URL single-flight on a per-URL lock. Podcasts and blogs reuse one image across many entries, so this matters.
- Failures are memoised too, so broken images aren't retried in a loop.

## Feed moves and Retry-After

- Feed fetches follow redirects manually (up to 8 hops). When every hop is 301 or 308, the feed's stored URL is updated and the old one kept in `previous_url`. A temporary redirect (302/303/307) is followed but not stored. RSSHub feeds are never rewritten.
- `Retry-After` (seconds or an HTTP date) on an error response sets the next check to at least that delay, capped at the maximum interval.
