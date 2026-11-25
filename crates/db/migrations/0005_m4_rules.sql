-- Rules can run when an entry arrives or when you star it.
ALTER TABLE actions ADD COLUMN trigger TEXT NOT NULL DEFAULT 'new_entry';

-- How a rule asked an entry to open: 'full_text' or 'website' (NULL = normal).
ALTER TABLE entries ADD COLUMN open_mode TEXT;
