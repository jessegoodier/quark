-- A memory proposal filed as an issue instead (state `filed`) names the
-- issue. An older quarkd reads a filed proposal as still proposed.

ALTER TABLE memory_proposals ADD COLUMN issue_id TEXT;
