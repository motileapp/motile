-- Each Claude Code process now counts what it spent from the totals its session was restored
-- with, so the last totals of each thread's sessions are no longer kept.
DROP TABLE usage_totals;
ALTER TABLE threads DROP COLUMN usage_known;
