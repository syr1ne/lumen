-- Inboxes can poll a mailbox over IMAP.
ALTER TABLE inboxes ADD COLUMN imap_json TEXT;
ALTER TABLE inboxes ADD COLUMN imap_secret BLOB;
ALTER TABLE inboxes ADD COLUMN imap_uid_validity INTEGER;
ALTER TABLE inboxes ADD COLUMN imap_last_uid INTEGER;
ALTER TABLE inboxes ADD COLUMN imap_checked_at INTEGER;
ALTER TABLE inboxes ADD COLUMN imap_error TEXT;
