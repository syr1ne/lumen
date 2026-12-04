# ADR 0023: Usernames and known devices

- Status: accepted
- Date: 2026-12-02
- Supersedes: the "email and password" and "brute force" parts of [ADR 0009](0009-accounts.md)

## Context

Lumen never sends mail (there is no SMTP), so an email address was only ever
a sign-in name that nobody could verify or use for recovery. Separately, the
sign-in limiter locked an account for 15 minutes after 30 failed guesses from
anywhere, also for its owner with the right password (lu-0pu): anyone who knew
a sign-in name could keep its owner out.

## Decision

Asked on 2026-12-02, the owner chose:

- **Usernames instead of emails.** Sign-in is a username and a password,
  nothing else. A username is 3 to 32 of `a-z`, `0-9`, `.`, `_` and `-`,
  unique and compared case-insensitively, shown as typed. The database checks
  the rule too (`users_username_format`).
- **Existing accounts** get the part of their email before `@`, with other
  characters left out ("ab" becomes "ab_user", nothing left becomes "user").
  When two would collide, the newer account gets the lowest free number:
  `ana`, `ana2`, `ana3` (migration 0019).
- **Known devices.** A browser or app that signs in to an account gets a
  random key (an `HttpOnly`, `SameSite=Strict` cookie per account, path
  `/api/v1` (sign-in and password changes read it), kept 400 days; apps get `device_key` in the sign-in answer
  and send it back with later sign-ins; the desktop shell keeps it in the
  keychain, out of the page's reach). Only its SHA-256 is stored
  (`known_devices`, at most 20 per account, forgotten after 400 days unused).

## Limits

- Per address: 20 failed attempts in 15 minutes.
- Per username + address (strangers), per username + known device, per
  username + session (password confirmations): 5.
- Per username, for strangers only: 30, from any number of addresses. Known
  devices don't count against it and aren't stopped by it, so guessing from
  a botnet can't lock the owner out of the browsers and apps they already
  use. A success takes back only its own count; the owner signing in doesn't
  give strangers a fresh round.
- The hidden-feeds password has its own counters (per account, and per
  account + address), so signing in with the account password can't reset
  them (lu-1wg).
- Changing the password forgets every known device but the browser that
  changed it; an admin's password reset forgets them all.

## Consequences

- `POST /api/v1/auth/signup`, `/auth/login`: `username` replaces `email`;
  `POST /api/v1/account/email` is now `/account/username`; `User.email` is
  `User.username`; conflict errors are `username_taken`. Clients built for the
  old API must be updated with the server (the web client and desktop shell
  ship together; the mobile apps don't exist yet).
- A new browser (or one whose cookies were cleared) during an attack waits out
  the lock like a stranger; the owner's usual devices don't.
