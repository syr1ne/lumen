# ADR 0002: No authentication; network-level protection

- Status: superseded by [ADR 0009](0009-accounts.md) (accounts, sign-in always required). The other protections here (localhost by default, sanitising, CSP, per-inbox webhook secrets) still apply; [ADR 0014](0014-rebuild-architecture.md) (rebuild architecture) supersedes the rest.
- Date: 2026-11-25

## Decision

Lumen has no accounts, login, sessions or API tokens. One instance is one reader. Protection comes from where the server listens:

- `lumen-server` binds to `127.0.0.1` by default, and logs a warning when bound to a non-loopback address.
- In Docker the process listens on `0.0.0.0` inside the container, but `docker-compose.yml` publishes the port on `127.0.0.1` only.
- The README documents three safe ways to expose it: a trusted LAN, a VPN, or a reverse proxy with its own auth.
- Inbox webhooks (M4) are the only authenticated endpoints. Each inbox has its own secret, because they're meant to be reachable by external senders.

## Defence in depth (already implemented)

- All feed HTML is sanitised with an `ammonia` allow-list:
  - relative URLs are rewritten to absolute ones;
  - `rel="noopener noreferrer nofollow"` is added to links;
  - `<iframe>` is allowed only for known video and audio hosts;
  - `class` is limited to `language-*` hints.
- The CSP on every response is strict: `script-src 'self' 'wasm-unsafe-eval'` plus the hash of the one inline WASM loader, `object-src 'none'`, `base-uri 'none'`, `frame-ancestors 'self'`.
- `frame-src` allows `https:` so the reader can embed the original article ("View website"). Those frames are cross-origin and sandboxed, so they can't reach Lumen's DOM, storage or API. Embeds inside feed HTML are still limited to known video/audio hosts by the sanitiser.
- Inline `style` attributes from feeds pass through a property allowlist. `url()`, positioning, `var()` and expressions are removed, so feed CSS can't overlay the UI or load trackers.
- FTS queries are built from user text by stripping punctuation and quoting every term, so FTS5 operators can't be injected.
- Fetched bodies are capped at 25 MB. Only `http(s)` URLs are accepted for subscriptions and discovery.

## Open question for later

Feed fetching lets the server request any URL a user enters, including private-network addresses. That is SSRF by design for a self-hosted reader (people subscribe to intranet feeds). Revisit if public list pages (M4) or inbox webhooks ever trigger fetches of URLs supplied by outsiders.
