-- When the current run of refresh failures started ("failing since …").
ALTER TABLE feeds ADD COLUMN error_since INTEGER;
UPDATE feeds SET error_since = last_checked_at WHERE error_count > 0;
