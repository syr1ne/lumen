# ADR 0009: Accounts (required sign-in, multiple users)

- Status: accepted
- Date: 2026-11-25
- Supersedes: the "single user, no authentication" principle of ADR 0001 and ADR 0002

## Decision

Asked at the start of M6 (the desktop app's remote mode needs a way to sign in), the owner chose:

- **Sign-in is always required**, also on localhost. A fresh install opens a setup screen that creates the first account.
- **Multiple users**, each with their own library (feeds, folders, entries and their read state, rules, lists, inboxes, smart folders, settings, notifications, integrations, AI providers and chats, highlights).
- **Email and password** only (no social login, 2FA or passkeys for now).

Everything stays free; there are no plans or limits.

## Accounts

- `users`: email (unique, case-insensitive), display name, Argon2id password hash, `admin` flag, `disabled` flag. Passwords need at least 8 characters.
- The **first account is the admin**. Admins add users (with a starting password), reset passwords, disable or delete users and make other admins. Open sign-up is an admin setting, **off by default**.
- When the first account is created on an existing install, the library that was there (from the no-account versions) becomes that account's.

## Sessions and tokens

- **Browser:** signing in sets an `HttpOnly`, `SameSite=Lax` cookie (`Secure` when the request came over HTTPS, directly or via `X-Forwarded-Proto`) holding a random 256-bit token. Only its SHA-256 is stored (`sessions`). Sessions last 30 days and are extended while used; users can see and end their sessions.
- **Scripts and other clients:** personal API tokens, sent as `Authorization: Bearer`, created in account settings or with `POST /api/auth/token` (email and password); they can be listed and revoked there. (The desktop app's remote mode ended up using the server's own sign-in page and cookie instead of a stored token; see ADR 0010.)
- **Cross-site requests:** cookie-authenticated requests that change something must come from Lumen's own origin, on top of `SameSite=Lax`: `Sec-Fetch-Site` must be `same-origin` (or `none`) where the browser sends it, otherwise `Origin`/`Referer` must match `Host` (or `X-Forwarded-Host`). The sign-in endpoints get the same check, so another site can't sign a visitor into its own account. Bearer-token requests aren't affected. For browsers to send a real `Origin` on same-origin requests, the `Referrer-Policy` changed from `no-referrer` to `same-origin` (other sites still get no referrer).
- **Brute force:** after 5 failed sign-ins for an email or from an address within 15 minutes, further attempts are refused until the window passes. Unknown emails take as long to check as wrong passwords.
- **Cookie lifetime:** the cookie itself is kept for 400 days (the browser maximum); the server-side expiry (30 days without use) is what ends a session.

## What stays public

`/api/health`, the sign-in, setup and sign-up endpoints, inbox webhooks (their per-inbox secret is the authentication), public list pages (opt-in per list), and the MCP OAuth callback (its one-time state is the authentication). Everything else answers 401 without a session or token.

## Ownership in the database

- Owned tables get a `user_id` column: folders, feeds, inboxes, lists, smart folders, rules, notifications and channels, integrations, AI providers, chats and chat files, MCP servers, AI tasks, token use, highlights, and **entries** (copied from the feed or inbox, so lists, search and counts filter on one indexed column).
- **Feeds are per user.** Two users following the same URL each have their own feed row and entries, fetched separately. That keeps read state, rewrites, rules and full-text extraction simple and isolated; the cost (duplicate fetches of popular feeds) is small for a self-hosted group. Feed URLs are unique per user.
- **Settings** are per user (`ui`, `ai`) or server-wide (`fetch`, `media`, sign-up), stored with `user_id = 0` for server-wide groups. Only admins change server-wide settings.
- Every query that lists or reads an owned object filters by the signed-in user; a row owned by someone else answers 404, the same as a missing one.
- Background work (refresh, jobs, rules, AI, IMAP, tasks) runs for all users and acts with the owner of the feed, inbox or task involved.
- Live events are delivered only to the owner's open clients.

## Server-side requests

With several people on one server, URLs that one user enters (feeds, images, webhooks, integrations, AI providers, MCP servers, mailboxes) must not reach places only the server can see. All outbound clients resolve names through a guarded resolver and check redirect targets and IP literals (including IPv4 embedded in IPv6): link-local and cloud metadata addresses are always refused. Loopback and private ranges are refused automatically once there is more than one account (a single-account install keeps reaching its RSSHub sidecar, local Ollama or LAN feeds); `BLOCK_PRIVATE_NETWORKS` forces either behaviour, and `ALLOWED_PRIVATE_HOSTS` plus the admin's RSSHub instances stay reachable. Answers from user-chosen services are read with a size cap. Which program runs for on-device speech (Piper) is server configuration (`PIPER_PATH`), never a user setting. OAuth sign-ins to MCP servers finish only in the session that started them.

## Consequences

- The README's "no authentication" guidance is replaced: Lumen can be exposed directly behind TLS, though a reverse proxy remains recommended.
- Tests sign in first; the end-to-end suite creates its account in a setup step.
- Recovery when nobody can sign in: `lumen-server reset-password <email>` on the server.
- PARITY.md rows that were "intentionally replaced" because Lumen had no accounts (sign-in, profile, sessions) are revisited.
