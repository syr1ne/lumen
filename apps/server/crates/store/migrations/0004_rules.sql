-- Phase 4: rules (automatic actions), hidden entries and smart folders.
--
--   * A rule belongs to one user and looks at that user's subscriptions: all
--     of them, one folder subtree, or one feed. Conditions and actions are
--     JSON typed by lumen-core::rules; the API validates them on save.
--   * State actions (read, star, read later, hide) write that user's
--     entry_states. Rewrites never touch the shared entry: the API applies
--     them when it serves the entry to the rule's owner.
--   * `updated_at` doubles as the version for optimistic concurrency.

CREATE TABLE rules (
    id              BIGINT           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id         BIGINT           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name            TEXT             NOT NULL,
    enabled         BOOLEAN          NOT NULL DEFAULT true,
    sort_order      DOUBLE PRECISION NOT NULL DEFAULT 0,
    trigger         TEXT             NOT NULL DEFAULT 'new_entry'
                                     CHECK (trigger IN ('new_entry')),
    -- Scope: both NULL means all subscriptions. No foreign keys on purpose:
    -- when the folder or feed goes away the rule matches nothing, rather than
    -- being deleted silently or widened to every subscription.
    scope_folder_id BIGINT,
    scope_feed_id   BIGINT,
    conditions      JSONB            NOT NULL DEFAULT '{"any": []}',
    actions         JSONB            NOT NULL DEFAULT '[]',
    created_at      TIMESTAMPTZ      NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ      NOT NULL DEFAULT now(),
    CHECK (scope_folder_id IS NULL OR scope_feed_id IS NULL)
);
CREATE INDEX rules_user ON rules (user_id, sort_order, id);

-- Hidden by a rule (or by the user): left out of that user's lists and unread
-- counts, still readable by id.
ALTER TABLE entry_states ADD COLUMN hidden_at TIMESTAMPTZ;

-- Saved queries: SQL narrows by the simple parts of `query`, the rules engine
-- checks its conditions. `parent_folder_id` only places it in the sidebar.
CREATE TABLE smart_folders (
    id               BIGINT           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id          BIGINT           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name             TEXT             NOT NULL,
    parent_folder_id BIGINT           REFERENCES folders (id) ON DELETE SET NULL,
    query            JSONB            NOT NULL DEFAULT '{}',
    sort_order       DOUBLE PRECISION NOT NULL DEFAULT 0,
    created_at       TIMESTAMPTZ      NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ      NOT NULL DEFAULT now()
);
CREATE INDEX smart_folders_user ON smart_folders (user_id, sort_order, id);
