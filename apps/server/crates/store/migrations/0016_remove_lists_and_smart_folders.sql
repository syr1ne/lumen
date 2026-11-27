-- Lists and smart folders are removed (ADR 0017, owner decision
-- 2026-11-27). Their tables go, with their indexes, constraints and data:
--
--   * `smart_folders` (0004_rules): saved queries. Rules stay; they never
--     referenced this table.
--   * `list_feeds` and `lists` (0005_lists, plus `custom_slug` and
--     `image_url` from 0012_collections): named collections of feeds and
--     their public pages. The orphan-feed sweep no longer looks at
--     `list_feeds`, so feeds nobody follows are deleted as usual.

DROP TABLE IF EXISTS smart_folders;
DROP TABLE IF EXISTS list_feeds;
DROP TABLE IF EXISTS lists;
